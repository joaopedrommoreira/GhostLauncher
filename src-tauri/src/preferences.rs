//! Escolhas feitas na interface (favoritos, por exemplo), guardadas no AppData.

use std::fs;
use std::io;
use std::path::Path;

use serde_json::Value;

const FILE: &str = "preferencias.json";

/// None na primeira vez.
pub fn load(folder: &Path) -> Result<Option<Value>, String> {
    match fs::read(folder.join(FILE)) {
        // Ilegível vira erro, para nunca ser sobrescrito por uma lista vazia.
        Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(|e| format!("{FILE} inválido: {e}")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

pub fn save(folder: &Path, value: &Value) -> Result<(), String> {
    let temporary = folder.join("preferencias.tmp");
    fs::create_dir_all(folder)
        .and_then(|()| fs::write(&temporary, value.to_string()))
        .and_then(|()| fs::rename(&temporary, folder.join(FILE)))
        .map_err(|e| e.to_string())
}
