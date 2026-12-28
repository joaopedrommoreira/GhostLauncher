//! O que o Windows diz da internet e do Bluetooth, para os ícones ao lado da hora.

use serde::Serialize;
use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::Networking::Connectivity::{ConnectionProfile, NetworkConnectivityLevel, NetworkInformation};

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Network {
    Wifi,
    Ethernet,
    Offline,
}

#[derive(Debug, Serialize)]
pub struct Connections {
    pub network: Network,
    /// Ligado ou desligado; None = este PC não tem Bluetooth.
    pub bluetooth: Option<bool>,
}

/// Números que a IANA dá aos tipos de placa.
fn network_kind(iana_type: u32) -> Option<Network> {
    match iana_type {
        71 => Some(Network::Wifi),
        6 => Some(Network::Ethernet),
        _ => None,
    }
}

/// Ligado a um roteador sem internet também conta como offline.
fn has_internet(profile: &ConnectionProfile) -> bool {
    profile.GetNetworkConnectivityLevel().is_ok_and(|level| {
        level == NetworkConnectivityLevel::InternetAccess
            || level == NetworkConnectivityLevel::ConstrainedInternetAccess
    })
}

fn kind_of(profile: &ConnectionProfile) -> Option<Network> {
    network_kind(profile.NetworkAdapter().ok()?.IanaInterfaceType().ok()?)
}

fn network() -> Network {
    // Sem nenhuma conexão, o Windows não devolve perfil.
    let Some(main) = NetworkInformation::GetInternetConnectionProfile().ok().filter(has_internet) else {
        return Network::Offline;
    };
    // Com VPN, a conexão principal é um túnel: procura a placa de verdade por baixo dela.
    kind_of(&main)
        .or_else(|| {
            let profiles = NetworkInformation::GetConnectionProfiles().ok()?;
            profiles.into_iter().filter(has_internet).find_map(|profile| kind_of(&profile))
        })
        .unwrap_or(Network::Ethernet)
}

fn bluetooth() -> Option<bool> {
    let radios = Radio::GetRadiosAsync().ok()?.join().ok()?;
    let mut found = None;
    for radio in radios {
        if radio.Kind() == Ok(RadioKind::Bluetooth) {
            // Com dois adaptadores, basta um ligado.
            found = Some(found == Some(true) || radio.State() == Ok(RadioState::On));
        }
    }
    found
}

pub fn read() -> Connections {
    Connections { network: network(), bluetooth: bluetooth() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_adapter_types() {
        assert_eq!(network_kind(71), Some(Network::Wifi));
        assert_eq!(network_kind(6), Some(Network::Ethernet));
        assert_eq!(network_kind(131), None);
        let sent = serde_json::to_string(&Connections { network: Network::Wifi, bluetooth: None }).unwrap();
        assert_eq!(sent, r#"{"network":"wifi","bluetooth":null}"#);
    }

    /// Mostra o estado deste PC: cargo test this_pc -- --ignored --nocapture
    #[test]
    #[ignore]
    fn this_pc() {
        let started = std::time::Instant::now();
        println!("{:?} em {:?}", read(), started.elapsed());
    }
}
