//! Quem responde ao botão Guia: tira a sobreposição da Steam e o atalho da Game Bar.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};

use crate::{processes, steam};

const GAME_BAR: &str = r"Software\Microsoft\GameBar";
const NEXUS: &str = "UseNexusForGameBarEnabled";

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// O botão Guia abre a sobreposição do launcher.
    pub enabled: bool,
    /// Manter a sobreposição da Steam desativada.
    pub steam_off: bool,
    /// Fomos nós que tiramos o atalho da Game Bar, então devolvemos ao desligar.
    pub game_bar_changed: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { enabled: true, steam_off: true, game_bar_changed: false }
    }
}

pub fn load(folder: &Path) -> Options {
    fs::read(folder.join("sobreposicao.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn save(folder: &Path, options: Options) -> Result<(), String> {
    fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let text = serde_json::to_string(&options).map_err(|e| e.to_string())?;
    fs::write(folder.join("sobreposicao.json"), text).map_err(|e| e.to_string())
}

/// Com a sobreposição ligada, o Guia não abre a Game Bar do Windows.
pub fn apply_game_bar(folder: &Path, mut options: Options) -> Result<(), String> {
    let user = RegKey::predef(HKEY_CURRENT_USER);
    let Ok(key) = user.open_subkey_with_flags(GAME_BAR, KEY_READ | KEY_SET_VALUE) else {
        return Ok(());
    };
    let uses = key.get_value::<u32, _>(NEXUS).ok();
    if options.enabled && uses != Some(0) {
        key.set_value(NEXUS, &0u32).map_err(|e| e.to_string())?;
        options.game_bar_changed = true;
    } else if !options.enabled && options.game_bar_changed {
        key.set_value(NEXUS, &1u32).map_err(|e| e.to_string())?;
        options.game_bar_changed = false;
    }
    save(folder, options)
}

/// Troca (ou cria) `"EnableGameOverlay"` no bloco `system` do localconfig.vdf.
/// None = o arquivo não tem o formato esperado.
fn with_overlay(source: &str, off: bool) -> Option<String> {
    let newline = if source.contains("\r\n") { "\r\n" } else { "\n" };
    let value = if off { "0" } else { "1" };
    let line = format!("\t\t\"EnableGameOverlay\"\t\t\"{value}\"");
    let mut lines: Vec<String> = source.lines().map(String::from).collect();

    let mut depth = 0i32;
    let mut system_next = false;
    let mut inside = false;
    let mut root_end = None;
    for i in 0..lines.len() {
        let text = lines[i].trim();
        if text == "{" {
            depth += 1;
            inside |= system_next && depth == 2;
            system_next = false;
        } else if text == "}" {
            if inside && depth == 2 {
                lines.insert(i, line);
                return Some(lines.join(newline) + newline);
            }
            depth -= 1;
            if depth == 0 {
                root_end = Some(i);
            }
        } else if inside && depth == 2 && text.to_lowercase().starts_with("\"enablegameoverlay\"") {
            lines[i] = line;
            return Some(lines.join(newline) + newline);
        } else {
            system_next = depth == 1 && text.eq_ignore_ascii_case("\"system\"");
        }
    }
    let block = ["\t\"system\"", "\t{", line.as_str(), "\t}"].map(String::from);
    let at = root_end?;
    lines.splice(at..at, block);
    Some(lines.join(newline) + newline)
}

fn is_off(source: &str) -> bool {
    with_overlay(source, true).is_some_and(|wanted| wanted.lines().eq(source.lines()))
}

fn config_files() -> Vec<std::path::PathBuf> {
    let Some(root) = steam::find_root() else { return Vec::new() };
    fs::read_dir(root.join("userdata"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|user| user.path().join("config").join("localconfig.vdf"))
        .filter(|file| file.is_file())
        .collect()
}

/// A sobreposição da Steam está desativada em todas as contas deste PC?
pub fn steam_overlay_off() -> bool {
    let files = config_files();
    !files.is_empty() && files.iter().all(|f| fs::read_to_string(f).is_ok_and(|text| is_off(&text)))
}

/// Só com a Steam fechada: aberta, ela grava por cima ao sair.
pub fn write_steam_overlay(off: bool) -> Result<(), String> {
    if processes::is_running("steam.exe") {
        return Err("A Steam está aberta".into());
    }
    for file in config_files() {
        let source = fs::read_to_string(&file).map_err(|e| e.to_string())?;
        if is_off(&source) == off {
            continue;
        }
        let changed = with_overlay(&source, off).ok_or("Não entendi o arquivo de configuração da Steam")?;
        // Cópia do original, e troca de uma vez para não deixar o arquivo pela metade.
        let backup = file.with_extension("vdf.joaoconsolee");
        if !backup.exists() {
            fs::copy(&file, &backup).map_err(|e| e.to_string())?;
        }
        let temporary = file.with_extension("vdf.novo");
        fs::write(&temporary, changed).map_err(|e| e.to_string())?;
        fs::rename(&temporary, &file).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Muda a opção; com a Steam aberta, fecha, grava e abre de novo.
pub fn set_steam_overlay(off: bool) -> Result<(), String> {
    if !processes::is_running("steam.exe") {
        return write_steam_overlay(off);
    }
    let program = steam::find_root().ok_or("A Steam não está instalada")?.join("steam.exe");
    Command::new(&program).arg("-shutdown").spawn().map_err(|e| e.to_string())?;
    let asked = Instant::now();
    while processes::is_running("steam.exe") {
        if asked.elapsed() > Duration::from_secs(45) {
            return Err("A Steam não fechou. Feche-a e tente de novo".into());
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    let result = write_steam_overlay(off);
    Command::new(&program).arg("-silent").spawn().map_err(|e| e.to_string())?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_only_the_system_block() {
        let file = "\"UserLocalConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"system\"\n\t\t{\n\t\t}\n\t}\n\t\"system\"\n\t{\n\t\t\"EnableGameOverlay\"\t\t\"1\"\n\t}\n}\n";
        let off = with_overlay(file, true).unwrap();
        assert_eq!(off, file.replace("\"1\"", "\"0\""));
        assert!(is_off(&off) && !is_off(file));

        // Sem a linha, e sem o bloco.
        let empty = "\"UserLocalConfigStore\"\n{\n\t\"system\"\n\t{\n\t}\n}\n";
        assert!(is_off(&with_overlay(empty, true).unwrap()));
        let none = "\"UserLocalConfigStore\"\n{\n}\n";
        let added = with_overlay(none, true).unwrap();
        assert!(added.contains("\"system\"") && is_off(&added));
        assert_eq!(with_overlay("lixo", true), None);
    }
}
