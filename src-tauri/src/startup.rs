//! Iniciar com o Windows. Só a versão final (release) se registra: a de desenvolvimento
//! depende do servidor do Vite e abriria uma tela em branco.

use std::fs;
use std::path::Path;

use winreg::RegKey;
use winreg::enums::HKEY_CURRENT_USER;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "GhostLauncher";
/// O nome antigo, para não abrir duas vezes em quem usava o .exe solto.
const OLD_NAME: &str = "JoaoConsolee";
/// Passado pelo Windows ao iniciar: nessa hora o launcher insiste pelo foco.
pub const ARGUMENT: &str = "--inicio";

/// Esta versão pode iniciar com o Windows?
pub const AVAILABLE: bool = !cfg!(debug_assertions);

/// Ligado enquanto ninguém desligar.
pub fn enabled(folder: &Path) -> bool {
    fs::read_to_string(folder.join("inicio.txt")).map_or(true, |text| text.trim() != "nao")
}

pub fn set(folder: &Path, on: bool) -> Result<(), String> {
    fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    fs::write(folder.join("inicio.txt"), if on { "sim" } else { "nao" }).map_err(|e| e.to_string())?;
    apply(folder)
}

/// Deixa o registro de acordo com a opção (e com o lugar atual do programa).
pub fn apply(folder: &Path) -> Result<(), String> {
    if !AVAILABLE {
        return Ok(());
    }
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN).map_err(|e| e.to_string())?;
    let _ = key.delete_value(OLD_NAME);
    if enabled(folder) {
        let program = std::env::current_exe().map_err(|e| e.to_string())?;
        key.set_value(NAME, &format!("\"{}\" {ARGUMENT}", program.display())).map_err(|e| e.to_string())
    } else {
        match key.delete_value(NAME) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }
}
