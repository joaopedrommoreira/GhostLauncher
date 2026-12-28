//! Exporta e importa os dados do usuário num arquivo .jcbackup (um zip).
//! A chave do SteamGridDB é cifrada neste PC pelo Windows; no backup ela vai cifrada com a senha
//! escolhida, para abrir em outra instalação. O login da Steam fica de fora: uma sessão que
//! aparece em outro PC parece roubada, e a Steam pode bloquear a conta.

use std::fs::{self, File};
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

use aes_gcm::aead::Aead;
use aes_gcm::{Aes256Gcm, KeyInit};
use argon2::{Algorithm, Argon2, Params, Version};
use serde::{Deserialize, Serialize};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::session::crypt;

pub const EXTENSION: &str = "jcbackup";
pub const MIN_PASSWORD: usize = 8;

const FILES: [&str; 2] = ["jogos.json", "preferencias.json"];
const FOLDERS: [&str; 2] = ["capas", "conquistas"];
const SGDB: &str = "steamgriddb.bin";
const SECRETS: &str = "segredos.bin";
const MARK: &str = "joaoconsolee.txt";
/// Limite por arquivo ao ler um backup.
const MAX_FILE: u64 = 40 * 1024 * 1024;

/// Os segredos abertos, só na memória. Backups antigos também traziam o login: é ignorado.
#[derive(Default, Serialize, Deserialize)]
struct Secrets {
    sgdb: Option<String>,
}

fn open_sealed(folder: &Path, name: &str) -> Option<String> {
    String::from_utf8(crypt(&fs::read(folder.join(name)).ok()?, false)?).ok()
}

fn current_secrets(folder: &Path) -> Secrets {
    Secrets { sgdb: open_sealed(folder, SGDB) }
}

/// Há chave para proteger com senha?
pub fn has_secrets(folder: &Path) -> bool {
    current_secrets(folder).sgdb.is_some()
}

fn cipher(password: &str, salt: &[u8]) -> Result<Aes256Gcm, String> {
    let params = Params::new(64 * 1024, 3, 1, Some(32)).map_err(|e| e.to_string())?;
    let mut key = [0u8; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), salt, &mut key)
        .map_err(|e| e.to_string())?;
    Aes256Gcm::new_from_slice(&key).map_err(|e| e.to_string())
}

/// sal (16) + nonce (12) + texto cifrado
fn seal(password: &str, plain: &[u8]) -> Result<Vec<u8>, String> {
    let mut salt = [0u8; 16];
    let mut nonce = [0u8; 12];
    getrandom::fill(&mut salt).and_then(|()| getrandom::fill(&mut nonce)).map_err(|e| e.to_string())?;
    let sealed = cipher(password, &salt)?
        .encrypt(&nonce.into(), plain)
        .map_err(|_| "Não consegui cifrar")?;
    Ok([&salt[..], &nonce[..], &sealed[..]].concat())
}

fn unseal(password: &str, data: &[u8]) -> Result<Vec<u8>, String> {
    let wrong = "Senha errada";
    let (salt, rest) = data.split_at_checked(16).ok_or(wrong)?;
    let (nonce, sealed) = rest.split_at_checked(12).ok_or(wrong)?;
    let nonce: [u8; 12] = nonce.try_into().map_err(|_| wrong)?;
    cipher(password, salt)?.decrypt(&nonce.into(), sealed).map_err(|_| wrong.into())
}

fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.ends_with(".tmp")
        && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

/// Só estes caminhos entram e saem de um backup: nada escapa da pasta de dados.
fn allowed(name: &str) -> bool {
    if FILES.contains(&name) {
        return true;
    }
    match name.split_once('/') {
        Some((folder, file)) => FOLDERS.contains(&folder) && safe_name(file),
        None => name.starts_with("fundo-") && safe_name(name),
    }
}

/// Os arquivos de dados presentes na pasta, com o nome que terão no backup.
fn data_files(folder: &Path) -> Vec<(String, PathBuf)> {
    let inside = |sub: &str| {
        let prefix = if sub.is_empty() { String::new() } else { format!("{sub}/") };
        fs::read_dir(folder.join(sub))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.path().is_file())
            .map(move |entry| (format!("{prefix}{}", entry.file_name().to_string_lossy()), entry.path()))
    };
    inside("")
        .chain(FOLDERS.iter().flat_map(|sub| inside(sub)))
        .filter(|(name, _)| allowed(name))
        .collect()
}

fn write_zip(folder: &Path, target: &Path, password: Option<&str>) -> Result<(), String> {
    let text = |e: zip::result::ZipError| e.to_string();
    let io = |e: std::io::Error| e.to_string();
    let mut zip = ZipWriter::new(File::create(target).map_err(io)?);
    let compressed = SimpleFileOptions::default();
    // Imagens já são compactadas.
    let stored = compressed.compression_method(CompressionMethod::Stored);

    zip.start_file(MARK, compressed).map_err(text)?;
    zip.write_all(b"Backup do GhostLauncher, formato 1\n").map_err(io)?;

    for (name, path) in data_files(folder) {
        let options = if name.ends_with(".json") { compressed } else { stored };
        zip.start_file(name, options).map_err(text)?;
        zip.write_all(&fs::read(path).map_err(io)?).map_err(io)?;
    }

    let secrets = current_secrets(folder);
    if secrets.sgdb.is_some() {
        let password = password
            .filter(|p| p.chars().count() >= MIN_PASSWORD)
            .ok_or_else(|| format!("A senha precisa de pelo menos {MIN_PASSWORD} caracteres"))?;
        let plain = serde_json::to_vec(&secrets).map_err(|e| e.to_string())?;
        zip.start_file(SECRETS, stored).map_err(text)?;
        zip.write_all(&seal(password, &plain)?).map_err(io)?;
    }
    // Garante que chegou ao pendrive antes de dizer que terminou.
    zip.finish().map_err(text)?.sync_all().map_err(io)
}

/// Grava o backup em `destination` e devolve o caminho do arquivo.
pub fn export(folder: &Path, destination: &Path, stamp: &str, password: Option<&str>) -> Result<PathBuf, String> {
    if !safe_name(stamp) {
        return Err("Nome de arquivo inválido".into());
    }
    let file = destination.join(format!("GhostLauncher-backup-{stamp}.{EXTENSION}"));
    let temporary = file.with_extension("parcial");
    let result = write_zip(folder, &temporary, password)
        .and_then(|()| fs::rename(&temporary, &file).map_err(|e| e.to_string()));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.map(|()| file)
}

fn open(file: &Path) -> Result<ZipArchive<Cursor<Vec<u8>>>, String> {
    let invalid = "Este arquivo não é um backup do GhostLauncher";
    if file.extension().is_none_or(|e| !e.eq_ignore_ascii_case(EXTENSION)) {
        return Err(invalid.into());
    }
    let bytes = fs::read(file).map_err(|e| format!("Não consegui ler o backup: {e}"))?;
    let zip = ZipArchive::new(Cursor::new(bytes)).map_err(|_| invalid)?;
    if zip.index_for_name(MARK).is_none() {
        return Err(invalid.into());
    }
    Ok(zip)
}

/// O backup pede senha?
pub fn needs_password(file: &Path) -> Result<bool, String> {
    Ok(open(file)?.index_for_name(SECRETS).is_some())
}

/// Troca os dados atuais pelos do backup. Nada muda se a senha ou o arquivo estiverem errados.
pub fn import(folder: &Path, file: &Path, password: Option<&str>) -> Result<(), String> {
    let mut zip = open(file)?;
    let mut files = Vec::new();
    let mut sealed = None;
    for index in 0..zip.len() {
        let entry = zip.by_index(index).map_err(|e| e.to_string())?;
        let name = entry.name().to_string();
        if name != SECRETS && !allowed(&name) {
            continue;
        }
        let mut bytes = Vec::new();
        entry.take(MAX_FILE + 1).read_to_end(&mut bytes).map_err(|_| "O backup está danificado")?;
        if bytes.len() as u64 > MAX_FILE {
            return Err("O backup tem um arquivo grande demais".into());
        }
        if name == SECRETS {
            sealed = Some(bytes);
        } else {
            files.push((name, bytes));
        }
    }

    // Abre e protege os segredos para este PC antes de mexer em qualquer arquivo.
    let mut protected = None;
    if let Some(sealed) = sealed {
        let plain = unseal(password.unwrap_or_default(), &sealed)?;
        let secrets: Secrets = serde_json::from_slice(&plain).map_err(|_| "O backup está danificado")?;
        if let Some(value) = secrets.sgdb {
            let bytes = crypt(value.as_bytes(), true).ok_or("O Windows não conseguiu proteger os dados")?;
            protected = Some((SGDB.to_string(), bytes));
        }
    }

    for (name, path) in data_files(folder) {
        fs::remove_file(path).map_err(|e| format!("Não consegui substituir {name}: {e}"))?;
    }
    for (name, bytes) in files.into_iter().chain(protected) {
        let target = folder.join(&name);
        target
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::write(&target, bytes))
            .map_err(|e| format!("Não consegui gravar {name}: {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goes_to_another_folder_with_the_password() {
        let base = std::env::temp_dir().join(format!("backup-teste-{}", std::process::id()));
        let (old, new, usb) = (base.join("antigo"), base.join("novo"), base.join("pendrive"));
        for folder in [&old.join("capas"), &new, &usb] {
            fs::create_dir_all(folder).unwrap();
        }
        fs::write(old.join("jogos.json"), "[]").unwrap();
        fs::write(old.join("capas/steam_10.jpg"), "imagem").unwrap();
        fs::write(old.join("fundo-1.png"), "fundo").unwrap();
        fs::write(old.join("outro.txt"), "fica de fora").unwrap();
        fs::write(old.join(SGDB), crypt(b"chave-secreta-123", true).unwrap()).unwrap();
        fs::write(old.join("steam_sessao.bin"), crypt(b"login-do-pc-velho", true).unwrap()).unwrap();
        fs::write(new.join("steam_sessao.bin"), "login deste PC").unwrap();
        fs::write(new.join("fundo-9.png"), "antigo").unwrap();

        assert!(has_secrets(&old));
        assert!(export(&old, &usb, "curta", Some("1234")).is_err());
        let file = export(&old, &usb, "2026-01-01", Some("senha-boa")).unwrap();
        let raw = fs::read(&file).unwrap();
        assert!(!raw.windows(13).any(|w| w == b"chave-secreta"));
        assert!(needs_password(&file).unwrap());

        assert_eq!(import(&new, &file, Some("errada")), Err("Senha errada".into()));
        assert!(new.join("fundo-9.png").exists(), "senha errada não pode mudar nada");

        import(&new, &file, Some("senha-boa")).unwrap();
        assert_eq!(fs::read_to_string(new.join("capas/steam_10.jpg")).unwrap(), "imagem");
        assert_eq!(open_sealed(&new, SGDB).as_deref(), Some("chave-secreta-123"));
        assert!(!new.join("fundo-9.png").exists());
        assert!(!new.join("outro.txt").exists());
        // Cada PC fica com o próprio login.
        assert_eq!(fs::read_to_string(new.join("steam_sessao.bin")).unwrap(), "login deste PC");
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn ignores_the_login_in_old_backups() {
        let old: Secrets = serde_json::from_str(r#"{"session":"login","sgdb":"chave"}"#).unwrap();
        assert_eq!(serde_json::to_string(&old).unwrap(), r#"{"sgdb":"chave"}"#);
    }

    #[test]
    fn refuses_paths_outside_the_data_folder() {
        for name in ["../x", "capas/../x", "capas/a/b", "C:\\x", "fundo-..\\x", "steam_sessao.bin", SGDB] {
            assert!(!allowed(name), "{name}");
        }
        assert!(allowed("conquistas/10.json"));
    }
}
