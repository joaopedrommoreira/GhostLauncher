//! Os armazenamentos ligados ao PC: pendrive, cartão, DVD, SSD externo e discos internos.

use std::path::PathBuf;

use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct Drive {
    /// "E:\"
    pub root: PathBuf,
    pub label: String,
    /// "Removível", "DVD" ou "Disco".
    pub kind: &'static str,
    /// Bytes livres; None quando não há disco no leitor.
    pub free: Option<u64>,
    /// O disco do Windows: nele o backup vai para Downloads.
    pub system: bool,
}

#[cfg(windows)]
pub fn list() -> Vec<Drive> {
    use std::ptr::null_mut;
    use windows_sys::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
    };

    // Valores de GetDriveTypeW.
    const REMOVABLE: u32 = 2;
    const FIXED: u32 = 3;
    const OPTICAL: u32 = 5;

    let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    // SAFETY: sem argumentos.
    let mask = unsafe { GetLogicalDrives() };
    (0..26)
        .filter(|bit| mask & (1 << bit) != 0)
        .filter_map(|bit| {
            let letter = char::from(b'A' + bit as u8);
            let root = format!("{letter}:\\");
            let wide: Vec<u16> = root.encode_utf16().chain([0]).collect();
            // SAFETY: `wide` termina em zero e vive durante as chamadas; os ponteiros de saída
            // apontam para variáveis locais com o tamanho informado.
            let (kind, name, free) = unsafe {
                let kind = match GetDriveTypeW(wide.as_ptr()) {
                    REMOVABLE => "Removível",
                    FIXED => "Disco",
                    OPTICAL => "DVD",
                    _ => return None,
                };
                let mut name = [0u16; 261];
                let ready = GetVolumeInformationW(
                    wide.as_ptr(),
                    name.as_mut_ptr(),
                    name.len() as u32,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    0,
                ) != 0;
                // Leitor de cartão vazio não aparece; o de DVD aparece mesmo sem disco.
                if !ready && kind != "DVD" {
                    return None;
                }
                let mut free = 0u64;
                let has_space = ready && GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, null_mut(), null_mut()) != 0;
                let end = name.iter().position(|c| *c == 0).unwrap_or(0);
                (kind, String::from_utf16_lossy(&name[..end]), has_space.then_some(free))
            };
            Some(Drive {
                system: system.starts_with(letter),
                root: root.into(),
                label: name,
                kind,
                free,
            })
        })
        .collect()
}

#[cfg(not(windows))]
pub fn list() -> Vec<Drive> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    #[test]
    fn finds_the_system_disk() {
        let drives = super::list();
        for drive in &drives {
            println!("{} {} '{}' sistema={}", drive.root.display(), drive.kind, drive.label, drive.system);
        }
        assert_eq!(drives.iter().filter(|d| d.system).count(), 1);
    }
}
