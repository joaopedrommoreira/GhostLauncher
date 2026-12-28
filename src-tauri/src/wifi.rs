//! Redes Wi-Fi ao alcance e a troca de rede, pela interface do próprio Windows.
//! A senha vai direto para o Windows, que a guarda; o launcher não grava nada.

use serde::Serialize;
use windows::Devices::WiFi::{WiFiAccessStatus, WiFiAdapter, WiFiConnectionStatus, WiFiReconnectionKind};
use windows::Networking::Connectivity::NetworkAuthenticationType;
use windows::Security::Credentials::PasswordCredential;
use windows::core::HSTRING;

#[derive(Debug, Serialize)]
pub struct Network {
    pub name: String,
    /// De 0 a 4.
    pub bars: u8,
    pub open: bool,
    pub connected: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Connected,
    /// Falta a senha, ou a guardada não serve mais.
    Password,
}

fn fail(error: windows::core::Error) -> String {
    format!("O Windows não respondeu sobre o Wi-Fi: {}", error.message())
}

fn adapter() -> Result<WiFiAdapter, String> {
    let access = WiFiAdapter::RequestAccessAsync().and_then(|a| a.join()).map_err(fail)?;
    if access != WiFiAccessStatus::Allowed {
        return Err("O Windows bloqueou a lista de redes. Ative a Localização para aplicativos da área de trabalho".into());
    }
    let adapters = WiFiAdapter::FindAllAdaptersAsync().and_then(|a| a.join()).map_err(fail)?;
    adapters.into_iter().next().ok_or_else(|| "Este PC não tem Wi-Fi ligado".into())
}

fn connected_name(adapter: &WiFiAdapter) -> Option<String> {
    let profile = adapter.NetworkAdapter().ok()?.GetConnectedProfileAsync().ok()?.join().ok()?;
    Some(profile.WlanConnectionProfileDetails().ok()?.GetConnectedSsid().ok()?.to_string())
}

/// Uma linha por nome (o mesmo roteador aparece em várias frequências): vale o sinal mais forte.
fn tidy(mut found: Vec<Network>) -> Vec<Network> {
    found.retain(|n| !n.name.is_empty());
    found.sort_by(|a, b| (b.connected, b.bars).cmp(&(a.connected, a.bars)).then(a.name.cmp(&b.name)));
    let mut seen = std::collections::HashSet::new();
    found.retain(|n| seen.insert(n.name.clone()));
    found
}

pub fn scan() -> Result<Vec<Network>, String> {
    let adapter = adapter()?;
    adapter.ScanAsync().and_then(|a| a.join()).map_err(fail)?;
    let connected = connected_name(&adapter);
    let available = adapter.NetworkReport().and_then(|r| r.AvailableNetworks()).map_err(fail)?;
    let found = available.into_iter().filter_map(|n| {
        let name = n.Ssid().ok()?.to_string();
        let security = n.SecuritySettings().and_then(|s| s.NetworkAuthenticationType()).ok()?;
        Some(Network {
            bars: n.SignalBars().unwrap_or(0),
            open: security == NetworkAuthenticationType::Open80211,
            connected: connected.as_deref() == Some(name.as_str()),
            name,
        })
    });
    Ok(tidy(found.collect()))
}

/// Sem `password`, tenta o que o Windows já tem guardado.
pub fn connect(name: &str, password: Option<&str>) -> Result<Outcome, String> {
    let adapter = adapter()?;
    let available = adapter.NetworkReport().and_then(|r| r.AvailableNetworks()).map_err(fail)?;
    let network = available
        .into_iter()
        .find(|n| n.Ssid().is_ok_and(|s| s.to_string() == name))
        .ok_or("Essa rede saiu do alcance")?;
    let kind = WiFiReconnectionKind::Automatic;
    let result = match password {
        None => adapter.ConnectAsync(&network, kind),
        Some(password) => {
            let credential = PasswordCredential::new().map_err(fail)?;
            credential.SetPassword(&HSTRING::from(password)).map_err(fail)?;
            adapter.ConnectWithPasswordCredentialAsync(&network, kind, &credential)
        }
    };
    let status = result.and_then(|a| a.join()).and_then(|r| r.ConnectionStatus()).map_err(fail)?;
    if status == WiFiConnectionStatus::Success {
        return Ok(Outcome::Connected);
    }
    let open = network
        .SecuritySettings()
        .and_then(|s| s.NetworkAuthenticationType())
        .is_ok_and(|kind| kind == NetworkAuthenticationType::Open80211);
    match password {
        None if !open => Ok(Outcome::Password),
        _ if status == WiFiConnectionStatus::InvalidCredential => Err("Senha incorreta".into()),
        _ => Err(format!("Não consegui conectar em {name}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn network(name: &str, bars: u8, connected: bool) -> Network {
        Network { name: name.into(), bars, open: false, connected }
    }

    #[test]
    fn one_line_per_name_and_current_first() {
        let list = tidy(vec![network("B", 4, false), network("A", 2, true), network("B", 1, false), network("", 4, false)]);
        let names: Vec<_> = list.iter().map(|n| (n.name.as_str(), n.bars)).collect();
        assert_eq!(names, [("A", 2), ("B", 4)]);
    }

    /// Só conta as redes deste PC, sem conectar: cargo test this_wifi -- --ignored --nocapture
    #[test]
    #[ignore]
    fn this_wifi() {
        match scan() {
            Ok(list) => println!("{} redes, conectado: {}", list.len(), list.iter().any(|n| n.connected)),
            Err(error) => println!("{error}"),
        }
    }
}
