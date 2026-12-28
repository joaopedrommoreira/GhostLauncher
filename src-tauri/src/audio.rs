//! Saídas de áudio do Windows: listar as ligadas e escolher a padrão.

use std::ffi::c_void;

use serde::Serialize;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::{
    DEVICE_STATE_ACTIVE, ERole, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eCommunications,
    eConsole, eMultimedia, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, STGM_READ,
};
use windows_core::{GUID, HRESULT, HSTRING, IUnknown, IUnknown_Vtbl, PCWSTR, interface};

/// Interface que o painel de som do Windows usa para trocar o dispositivo padrão. A Microsoft não
/// a documenta; os programas de troca de áudio usam esta mesma. Só o penúltimo método interessa,
/// os anteriores estão aqui para ele ficar na posição certa.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    unsafe fn get_mix_format(&self) -> HRESULT;
    unsafe fn get_device_format(&self) -> HRESULT;
    unsafe fn reset_device_format(&self) -> HRESULT;
    unsafe fn set_device_format(&self) -> HRESULT;
    unsafe fn get_processing_period(&self) -> HRESULT;
    unsafe fn set_processing_period(&self) -> HRESULT;
    unsafe fn get_share_mode(&self) -> HRESULT;
    unsafe fn set_share_mode(&self) -> HRESULT;
    unsafe fn get_property_value(&self) -> HRESULT;
    unsafe fn set_property_value(&self) -> HRESULT;
    unsafe fn set_default_endpoint(&self, id: PCWSTR, role: ERole) -> HRESULT;
}

const POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

#[derive(Debug, Serialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub current: bool,
}

fn enumerator() -> windows_core::Result<IMMDeviceEnumerator> {
    // Pode já ter sido iniciado nesta thread; nos dois casos dá para seguir.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
    }
}

fn id_of(device: &IMMDevice) -> windows_core::Result<String> {
    unsafe {
        let raw = device.GetId()?;
        let id = raw.to_string();
        CoTaskMemFree(Some(raw.0 as *const c_void));
        Ok(id?)
    }
}

fn list() -> windows_core::Result<Vec<Device>> {
    let enumerator = enumerator()?;
    unsafe {
        // Sem nenhuma saída ligada não há padrão.
        let current = enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .and_then(|device| id_of(&device))
            .unwrap_or_default();
        let found = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        let mut devices = Vec::new();
        for index in 0..found.GetCount()? {
            let device = found.Item(index)?;
            let id = id_of(&device)?;
            let name = device
                .OpenPropertyStore(STGM_READ)?
                .GetValue(&PKEY_Device_FriendlyName)?
                .to_string();
            devices.push(Device { current: id == current, id, name });
        }
        Ok(devices)
    }
}

fn set_default(id: &str) -> windows_core::Result<()> {
    enumerator()?;
    unsafe {
        let policy: IPolicyConfig = CoCreateInstance(&POLICY_CONFIG_CLIENT, None, CLSCTX_ALL)?;
        let id = HSTRING::from(id);
        // Os três papéis: som geral, mídia e chamadas.
        for role in [eConsole, eMultimedia, eCommunications] {
            policy.set_default_endpoint(PCWSTR(id.as_ptr()), role).ok()?;
        }
    }
    Ok(())
}

pub fn devices() -> Result<Vec<Device>, String> {
    list().map_err(|error| format!("Não consegui ler as saídas de áudio: {error}"))
}

pub fn select(id: &str) -> Result<(), String> {
    set_default(id).map_err(|error| format!("O Windows não trocou a saída de áudio: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Usa o áudio real do PC; só reescolhe a saída que já é a padrão.
    #[test]
    #[ignore]
    fn lists_and_reselects_current() {
        let found = devices().unwrap();
        for device in &found {
            println!("{} {}", if device.current { "*" } else { " " }, device.name);
        }
        let current = found.iter().find(|d| d.current).expect("sem saída padrão");
        select(&current.id).unwrap();
        assert!(devices().unwrap().iter().any(|d| d.current && d.id == current.id));
    }
}
