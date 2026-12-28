//! Resolução e taxa de atualização da tela em que o launcher está.
//! Um modo novo vale por alguns segundos; sem confirmação, volta o anterior (a TV pode ficar preta).

use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;

/// Prazo para confirmar; a interface mostra a mesma contagem.
pub const CONFIRM_SECONDS: u64 = 15;

#[derive(Debug, Serialize)]
pub struct Resolution {
    pub width: u32,
    pub height: u32,
    /// Taxas aceitas nesta resolução, da maior para a menor.
    pub rates: Vec<u32>,
}

#[derive(Debug, Serialize)]
pub struct Current {
    pub width: u32,
    pub height: u32,
    pub rate: u32,
}

#[derive(Debug, Serialize)]
pub struct Modes {
    pub current: Current,
    /// Da maior para a menor.
    pub resolutions: Vec<Resolution>,
}

/// Cada troca ou confirmação muda o número; o prazo só desfaz se ele continuar o mesmo.
static CHANGE: AtomicU64 = AtomicU64::new(0);

/// Junta (largura, altura, taxa) repetidos em resoluções com suas taxas.
fn group(mut modes: Vec<(u32, u32, u32)>) -> Vec<Resolution> {
    modes.sort_unstable_by(|a, b| b.cmp(a));
    modes.dedup();
    let mut list: Vec<Resolution> = Vec::new();
    for (width, height, rate) in modes {
        match list.last_mut() {
            Some(last) if last.width == width && last.height == height => last.rates.push(rate),
            _ => list.push(Resolution { width, height, rates: vec![rate] }),
        }
    }
    list
}

#[cfg(windows)]
mod system {
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Graphics::Gdi::{
        CDS_TEST, CDS_UPDATEREGISTRY, ChangeDisplaySettingsExW, DEVMODEW, DISP_CHANGE_SUCCESSFUL,
        DM_INTERLACED, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW,
    };

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    fn read(device: &[u16], index: u32) -> Option<DEVMODEW> {
        // SAFETY: DEVMODEW é só dados; o tamanho é informado antes da chamada, e `device`
        // termina em zero.
        unsafe {
            let mut mode: DEVMODEW = std::mem::zeroed();
            mode.dmSize = size_of::<DEVMODEW>() as u16;
            (EnumDisplaySettingsW(device.as_ptr(), index, &mut mode) != 0).then_some(mode)
        }
    }

    pub fn current(device: &str) -> Option<DEVMODEW> {
        read(&wide(device), ENUM_CURRENT_SETTINGS)
    }

    /// Só modos de 32 bits e sem entrelaçamento.
    pub fn all(device: &str) -> impl Iterator<Item = DEVMODEW> {
        let device = wide(device);
        (0..)
            .map_while(move |index| read(&device, index))
            // SAFETY: nos modos de tela a união guarda dmDisplayFlags.
            .filter(|m| m.dmBitsPerPel == 32 && unsafe { m.Anonymous2.dmDisplayFlags } & DM_INTERLACED == 0)
    }

    /// `save` grava como o modo do Windows; sem isso, vale até restaurar.
    pub fn apply(device: &str, mode: &DEVMODEW, save: bool) -> bool {
        let device = wide(device);
        // SAFETY: `device` termina em zero e `mode` veio do próprio Windows.
        unsafe {
            let change = |flags| {
                ChangeDisplaySettingsExW(device.as_ptr(), mode, null_mut(), flags, null()) == DISP_CHANGE_SUCCESSFUL
            };
            change(CDS_TEST) && change(if save { CDS_UPDATEREGISTRY } else { 0 })
        }
    }

    /// Volta ao modo gravado no Windows.
    pub fn restore(device: &str) {
        let device = wide(device);
        // SAFETY: modo nulo é o pedido documentado para voltar ao gravado.
        unsafe { ChangeDisplaySettingsExW(device.as_ptr(), null(), null_mut(), 0, null()) };
    }
}

#[cfg(windows)]
pub fn modes(device: &str) -> Result<Modes, String> {
    let now = system::current(device).ok_or("Não consegui ler o modo de vídeo atual")?;
    let found = system::all(device).map(|m| (m.dmPelsWidth, m.dmPelsHeight, m.dmDisplayFrequency));
    Ok(Modes {
        current: Current { width: now.dmPelsWidth, height: now.dmPelsHeight, rate: now.dmDisplayFrequency },
        resolutions: group(found.collect()),
    })
}

/// Aplica por `CONFIRM_SECONDS`; `after_restore` avisa quando o prazo desfez a troca.
#[cfg(windows)]
pub fn try_mode(
    device: String,
    width: u32,
    height: u32,
    rate: u32,
    after_restore: impl FnOnce() + Send + 'static,
) -> Result<(), String> {
    let mode = system::all(&device)
        .find(|m| m.dmPelsWidth == width && m.dmPelsHeight == height && m.dmDisplayFrequency == rate)
        .ok_or("A tela não aceita esse modo")?;
    let mine = CHANGE.fetch_add(1, Ordering::SeqCst) + 1;
    if !system::apply(&device, &mode, false) {
        return Err("O Windows recusou esse modo de vídeo".into());
    }
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(CONFIRM_SECONDS));
        if CHANGE.compare_exchange(mine, mine + 1, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
            system::restore(&device);
            after_restore();
        }
    });
    Ok(())
}

#[cfg(windows)]
pub fn keep(device: &str) -> Result<(), String> {
    CHANGE.fetch_add(1, Ordering::SeqCst);
    let now = system::current(device).ok_or("Não consegui ler o modo de vídeo atual")?;
    if system::apply(device, &now, true) {
        Ok(())
    } else {
        Err("O Windows não gravou o modo de vídeo".into())
    }
}

#[cfg(windows)]
pub fn revert(device: &str) {
    CHANGE.fetch_add(1, Ordering::SeqCst);
    system::restore(device);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_rates_by_resolution() {
        let list = group(vec![(1280, 720, 60), (1920, 1080, 60), (1920, 1080, 120), (1920, 1080, 60)]);
        assert_eq!(list.len(), 2);
        assert_eq!((list[0].width, list[0].rates.clone()), (1920, vec![120, 60]));
        assert_eq!(list[1].height, 720);
    }

    /// Lê a tela principal deste PC, sem mudar nada: cargo test -- --ignored
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn lists_this_screen() {
        let found = modes(r"\\.\DISPLAY1").unwrap();
        println!("atual: {:?}", found.current);
        for r in &found.resolutions {
            println!("{}x{} {:?}", r.width, r.height, r.rates);
        }
        let now = &found.current;
        assert!(found.resolutions.iter().any(|r| (r.width, r.height) == (now.width, now.height)));
    }
}
