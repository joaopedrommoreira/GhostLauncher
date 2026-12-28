//! Ligar e desligar o Bluetooth, procurar, parear, desconectar e remover aparelhos.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::{
    DeviceInformation, DeviceInformationCustomPairing, DeviceInformationKind, DevicePairingKinds,
    DevicePairingRequestedEventArgs, DevicePairingResultStatus, DeviceUnpairingResultStatus, DeviceWatcher,
};
use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState};
use windows_collections::IIterable;
use windows::Foundation::TypedEventHandler;
use windows::core::HSTRING;

const SEARCH_TIME: Duration = Duration::from_secs(10);

/// Aparelhos Bluetooth clássicos e de baixa energia.
const NEARBY: &str = "System.Devices.Aep.ProtocolId:=\"{e0cbf06c-cd8b-4647-bb8a-263b43f0f974}\" \
    OR System.Devices.Aep.ProtocolId:=\"{bb7bb05e-5972-42b5-94fc-76eaa7084d49}\"";

#[derive(Debug, Serialize)]
pub struct Paired {
    pub id: String,
    pub name: String,
    pub connected: bool,
    /// Só os clássicos podem ser desconectados sem remover.
    pub classic: bool,
}

#[derive(Debug, Serialize)]
pub struct State {
    /// None = este PC não tem Bluetooth.
    pub on: Option<bool>,
    pub devices: Vec<Paired>,
}

#[derive(Debug, Serialize)]
pub struct Nearby {
    pub id: String,
    pub name: String,
}

fn fail(error: windows::core::Error) -> String {
    format!("O Windows não respondeu sobre o Bluetooth: {}", error.message())
}

fn radios() -> Result<Vec<Radio>, String> {
    let all = Radio::GetRadiosAsync().and_then(|a| a.join()).map_err(fail)?;
    Ok(all.into_iter().filter(|r| r.Kind() == Ok(RadioKind::Bluetooth)).collect())
}

fn paired(classic: bool) -> windows::core::Result<Vec<Paired>> {
    let selector = if classic {
        BluetoothDevice::GetDeviceSelectorFromPairingState(true)?
    } else {
        BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)?
    };
    let found = DeviceInformation::FindAllAsyncAqsFilter(&selector)?.join()?;
    Ok(found
        .into_iter()
        .filter_map(|info| {
            let id = info.Id().ok()?;
            let status = if classic {
                BluetoothDevice::FromIdAsync(&id).ok()?.join().ok()?.ConnectionStatus().ok()?
            } else {
                BluetoothLEDevice::FromIdAsync(&id).ok()?.join().ok()?.ConnectionStatus().ok()?
            };
            Some(Paired {
                id: id.to_string(),
                name: info.Name().ok()?.to_string(),
                connected: status == BluetoothConnectionStatus::Connected,
                classic,
            })
        })
        .collect())
}

pub fn state() -> Result<State, String> {
    let radios = radios()?;
    let on = (!radios.is_empty()).then(|| radios.iter().any(|r| r.State() == Ok(RadioState::On)));
    let mut devices = Vec::new();
    if on == Some(true) {
        devices = paired(true).map_err(fail)?;
        // O mesmo aparelho pode estar pareado dos dois jeitos: fica o clássico.
        for device in paired(false).map_err(fail)? {
            if !devices.iter().any(|d| d.name == device.name) {
                devices.push(device);
            }
        }
        devices.sort_by(|a, b| b.connected.cmp(&a.connected).then_with(|| a.name.cmp(&b.name)));
    }
    Ok(State { on, devices })
}

pub fn set_power(on: bool) -> Result<(), String> {
    let access = Radio::RequestAccessAsync().and_then(|a| a.join()).map_err(fail)?;
    if access != RadioAccessStatus::Allowed {
        return Err("O Windows não deixou mudar o Bluetooth".into());
    }
    for radio in radios()? {
        let wanted = if on { RadioState::On } else { RadioState::Off };
        let answer = radio.SetStateAsync(wanted).and_then(|a| a.join()).map_err(fail)?;
        if answer != RadioAccessStatus::Allowed {
            return Err("O Windows não deixou mudar o Bluetooth".into());
        }
    }
    Ok(())
}

fn watcher() -> windows::core::Result<DeviceWatcher> {
    DeviceInformation::CreateWatcherWithKindAqsFilterAndAdditionalProperties(
        &HSTRING::from(NEARBY),
        None::<&IIterable<HSTRING>>,
        DeviceInformationKind::AssociationEndpoint,
    )
}

/// Procura por alguns segundos os aparelhos em modo de pareamento.
pub fn search() -> Result<Vec<Nearby>, String> {
    let found: Arc<Mutex<HashMap<String, String>>> = Arc::default();
    let watcher = watcher().map_err(fail)?;
    let list = found.clone();
    watcher
        .Added(&TypedEventHandler::new(move |_, info: windows::core::Ref<DeviceInformation>| {
            let info = info.ok()?;
            let name = info.Name()?.to_string();
            if !name.is_empty() && !info.Pairing()?.IsPaired()? {
                if let Ok(mut list) = list.lock() {
                    list.insert(info.Id()?.to_string(), name);
                }
            }
            Ok(())
        }))
        .map_err(fail)?;
    watcher.Start().map_err(fail)?;
    std::thread::sleep(SEARCH_TIME);
    let _ = watcher.Stop();
    let list = found.lock().map_err(|e| e.to_string())?;
    let mut nearby: Vec<Nearby> = list.iter().map(|(id, name)| Nearby { id: id.clone(), name: name.clone() }).collect();
    nearby.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(nearby)
}

/// Só o pareamento sem código (controles, fones, caixas de som). Com código, o Windows cuida.
pub fn pair(id: &str) -> Result<(), String> {
    let info = DeviceInformation::CreateFromIdAsyncWithKindAndAdditionalProperties(
        &HSTRING::from(id),
        None::<&IIterable<HSTRING>>,
        DeviceInformationKind::AssociationEndpoint,
    )
    .and_then(|a| a.join())
    .map_err(fail)?;
    let custom = info.Pairing().and_then(|p| p.Custom()).map_err(fail)?;
    custom
        .PairingRequested(&TypedEventHandler::new(
            |_: windows::core::Ref<DeviceInformationCustomPairing>,
             request: windows::core::Ref<DevicePairingRequestedEventArgs>| {
                let request = request.ok()?;
                if request.PairingKind()? == DevicePairingKinds::ConfirmOnly {
                    request.Accept()?;
                }
                Ok(())
            },
        ))
        .map_err(fail)?;
    let status = custom
        .PairAsync(DevicePairingKinds::ConfirmOnly)
        .and_then(|a| a.join())
        .and_then(|r| r.Status())
        .map_err(fail)?;
    match status {
        DevicePairingResultStatus::Paired | DevicePairingResultStatus::AlreadyPaired => Ok(()),
        _ => Err("Não pareou. Deixe o aparelho em modo de pareamento ou use o Bluetooth do Windows".into()),
    }
}

pub fn remove(id: &str) -> Result<(), String> {
    let info = DeviceInformation::CreateFromIdAsync(&HSTRING::from(id)).and_then(|a| a.join()).map_err(fail)?;
    let status = info
        .Pairing()
        .and_then(|p| p.UnpairAsync())
        .and_then(|a| a.join())
        .and_then(|r| r.Status())
        .map_err(fail)?;
    match status {
        DeviceUnpairingResultStatus::Unpaired | DeviceUnpairingResultStatus::AlreadyUnpaired => Ok(()),
        _ => Err("O Windows não removeu o aparelho".into()),
    }
}

/// Derruba a ligação sem esquecer o aparelho; ele volta quando for ligado de novo.
pub fn disconnect(id: &str) -> Result<(), String> {
    use windows_sys::Win32::Devices::Bluetooth::{
        BLUETOOTH_FIND_RADIO_PARAMS, BluetoothFindFirstRadio, BluetoothFindRadioClose,
    };
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::IO::DeviceIoControl;

    const IOCTL_BTH_DISCONNECT_DEVICE: u32 = 0x0041_000c;

    let address = BluetoothDevice::FromIdAsync(&HSTRING::from(id))
        .and_then(|a| a.join())
        .and_then(|d| d.BluetoothAddress())
        .map_err(fail)?;
    // SAFETY: os tamanhos informados são os das variáveis passadas, e tudo que abre é fechado.
    let done = unsafe {
        let params = BLUETOOTH_FIND_RADIO_PARAMS { dwSize: size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32 };
        let mut radio = std::ptr::null_mut();
        let search = BluetoothFindFirstRadio(&params, &mut radio);
        if search.is_null() {
            return Err("Não achei o adaptador Bluetooth".into());
        }
        let mut returned = 0;
        let done = DeviceIoControl(
            radio,
            IOCTL_BTH_DISCONNECT_DEVICE,
            (&raw const address).cast(),
            size_of::<u64>() as u32,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
        ) != 0;
        CloseHandle(radio);
        BluetoothFindRadioClose(search);
        done
    };
    if done { Ok(()) } else { Err("O Windows não desconectou o aparelho".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Só lê o estado deste PC: cargo test this_bluetooth -- --ignored --nocapture
    #[test]
    #[ignore]
    fn this_bluetooth() {
        let now = state().unwrap();
        println!("ligado: {:?}", now.on);
        for d in &now.devices {
            println!("{} conectado={} classico={}", d.name, d.connected, d.classic);
        }
    }
}
