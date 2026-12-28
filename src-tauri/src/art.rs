//! Capas do SteamGridDB para os jogos que ficaram sem.
//! A chave fica cifrada neste PC e só é enviada para www.steamgriddb.com.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

use crate::session::crypt;

const API: &str = "https://www.steamgriddb.com/api/v2";
const GRIDS: &str = "dimensions=600x900&types=static&nsfw=false&humor=false";
/// Depois disso, um jogo sem capa é procurado de novo.
const RETRY_AFTER: Duration = Duration::from_secs(7 * 24 * 60 * 60);

fn key_file(folder: &Path) -> PathBuf {
    folder.join("steamgriddb.bin")
}

fn covers(folder: &Path) -> PathBuf {
    folder.join("capas")
}

fn load_key(folder: &Path) -> Option<String> {
    let sealed = fs::read(key_file(folder)).ok()?;
    String::from_utf8(crypt(&sealed, false)?).ok()
}

pub fn has_key(folder: &Path) -> bool {
    load_key(folder).is_some()
}

fn looks_like_key(text: &str) -> bool {
    (16..=128).contains(&text.len()) && text.chars().all(|c| c.is_ascii_alphanumeric())
}

/// Some(json) para sucesso, None para "não existe".
fn get(url: &str, key: &str) -> Result<Option<Value>, String> {
    let result = ureq::get(url)
        .header("Authorization", &format!("Bearer {key}"))
        .header("User-Agent", "GhostLauncher")
        .config()
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .call();
    let mut response = match result {
        Ok(response) => response,
        Err(ureq::Error::StatusCode(404)) => return Ok(None),
        Err(ureq::Error::StatusCode(401 | 403)) => return Err("O SteamGridDB recusou a chave".into()),
        Err(ureq::Error::StatusCode(code)) => return Err(format!("O SteamGridDB respondeu HTTP {code}")),
        Err(_) => return Err("Sem conexão com o SteamGridDB".into()),
    };
    let body = response.body_mut().read_to_string().map_err(|_| "Resposta incompleta")?;
    serde_json::from_str(&body).map(Some).map_err(|_| "O SteamGridDB respondeu algo inesperado".into())
}

/// Confere a chave com o serviço antes de guardar.
pub fn save_key(folder: &Path, text: &str) -> Result<(), String> {
    let key = text.trim();
    if !looks_like_key(key) {
        return Err("O que está copiado não parece uma chave. Copie a chave no site e tente de novo".into());
    }
    get(&format!("{API}/search/autocomplete/portal"), key)?;
    let sealed = crypt(key.as_bytes(), true).ok_or("O Windows não conseguiu proteger a chave")?;
    fs::create_dir_all(folder)
        .and_then(|()| fs::write(key_file(folder), sealed))
        .map_err(|e| e.to_string())?;
    forget_misses(folder);
    Ok(())
}

pub fn remove_key(folder: &Path) -> Result<(), String> {
    match fs::remove_file(key_file(folder)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

fn forget_misses(folder: &Path) {
    for entry in fs::read_dir(covers(folder)).into_iter().flatten().flatten() {
        if entry.path().extension().is_some_and(|e| e == "semcapa") {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Nome de arquivo seguro para o id do jogo ("steam:10", "exe:123").
fn file_stem(id: &str) -> String {
    id.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect()
}

fn cached(folder: &Path, stem: &str) -> Option<PathBuf> {
    ["jpg", "png", "webp"]
        .iter()
        .map(|extension| covers(folder).join(format!("{stem}.{extension}")))
        .find(|path| path.is_file())
}

fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => char::from(b).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Só baixa imagens do próprio SteamGridDB.
fn image_extension(url: &str) -> Option<&'static str> {
    let (host, path) = url.strip_prefix("https://")?.split_once('/')?;
    if host != "steamgriddb.com" && !host.ends_with(".steamgriddb.com") {
        return None;
    }
    let lower = path.to_ascii_lowercase();
    ["jpg", "png", "webp"].into_iter().find(|e| lower.ends_with(&format!(".{e}")))
}

/// Artes de um tipo ("grids" ou "heroes"): pelo appid da Steam ou, sem ele, pelo nome.
fn search(key: &str, kind: &str, query: &str, appid: Option<u32>, title: &str) -> Result<Vec<Value>, String> {
    let reply = match appid {
        Some(appid) => get(&format!("{API}/{kind}/steam/{appid}?{query}"), key)?,
        None => {
            let found = get(&format!("{API}/search/autocomplete/{}", encode(title)), key)?;
            let Some(id) = found.and_then(|v| v["data"][0]["id"].as_u64()) else {
                return Ok(Vec::new());
            };
            get(&format!("{API}/{kind}/game/{id}?{query}"), key)?
        }
    };
    Ok(reply.and_then(|v| v["data"].as_array().cloned()).unwrap_or_default())
}

fn download(url: &str) -> Result<Vec<u8>, String> {
    ureq::get(url)
        .header("User-Agent", "GhostLauncher")
        .config()
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .call()
        .ok()
        .and_then(|mut response| {
            response.body_mut().with_config().limit(30 * 1024 * 1024).read_to_vec().ok()
        })
        .ok_or_else(|| "Não consegui baixar a imagem".into())
}

/// Grava num temporário para nunca deixar uma imagem pela metade.
fn write_image(path: &Path, image: Vec<u8>) -> Result<(), String> {
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, image)
        .and_then(|()| fs::rename(&temporary, path))
        .map_err(|e| e.to_string())
}

// ---------- Fundo da tela ----------

/// Tamanho padrão: as versões 4K pesariam sem ganho visível.
const HEROES: &str = "dimensions=1920x620&types=static&nsfw=false&humor=false";

#[derive(Debug, serde::Serialize)]
pub struct Art {
    pub url: String,
    pub thumb: String,
}

pub fn heroes(folder: &Path, appid: Option<u32>, title: &str) -> Result<Vec<Art>, String> {
    let key = load_key(folder).ok_or("Configure a chave do SteamGridDB em Configurações")?;
    let found = search(&key, "heroes", HEROES, appid, title)?;
    Ok(found
        .iter()
        .filter_map(|item| {
            let url = item["url"].as_str()?;
            let thumb = item["thumb"].as_str().unwrap_or(url);
            image_extension(url)?;
            Some(Art { url: url.into(), thumb: thumb.into() })
        })
        .collect())
}

pub fn background(folder: &Path) -> Option<PathBuf> {
    fs::read_dir(folder)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            name.starts_with("fundo-") && !name.ends_with(".tmp")
        })
}

pub fn remove_background(folder: &Path) -> Result<(), String> {
    while let Some(path) = background(folder) {
        fs::remove_file(path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn set_background(folder: &Path, url: &str) -> Result<PathBuf, String> {
    let extension = image_extension(url).ok_or("Endereço de imagem não permitido")?;
    let image = download(url)?;
    fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    remove_background(folder)?;
    // Um nome novo a cada troca, para a tela não mostrar a imagem antiga guardada.
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let path = folder.join(format!("fundo-{stamp}.{extension}"));
    write_image(&path, image)?;
    Ok(path)
}

/// A capa guardada ou uma nova. None sem chave ou quando o serviço não tem.
pub fn cover(folder: &Path, id: &str, appid: Option<u32>, title: &str) -> Result<Option<PathBuf>, String> {
    let stem = file_stem(id);
    if let Some(path) = cached(folder, &stem) {
        return Ok(Some(path));
    }
    let Some(key) = load_key(folder) else {
        return Ok(None);
    };
    let miss = covers(folder).join(format!("{stem}.semcapa"));
    let missed_recently = fs::metadata(&miss)
        .and_then(|m| m.modified())
        .is_ok_and(|at| at.elapsed().is_ok_and(|age| age < RETRY_AFTER));
    if missed_recently {
        return Ok(None);
    }
    fs::create_dir_all(covers(folder)).map_err(|e| e.to_string())?;

    let found = search(&key, "grids", GRIDS, appid, title)?;
    let url = found.first().and_then(|item| item["url"].as_str());
    let Some((url, extension)) = url.and_then(|url| image_extension(url).map(|e| (url, e))) else {
        let _ = fs::write(miss, "");
        return Ok(None);
    };
    let path = covers(folder).join(format!("{stem}.{extension}"));
    write_image(&path, download(url)?)?;
    Ok(Some(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_downloads_and_file_names_safe() {
        assert_eq!(file_stem("steam:10/../x"), "steam_10____x");
        assert_eq!(encode("Jogo & Cia?"), "Jogo%20%26%20Cia%3F");
        assert_eq!(image_extension("https://cdn2.steamgriddb.com/grid/a.PNG"), Some("png"));
        assert_eq!(image_extension("https://steamgriddb.com.exemplo.net/a.png"), None);
        assert_eq!(image_extension("http://cdn2.steamgriddb.com/a.png"), None);
        assert!(!looks_like_key("https://www.steamgriddb.com"));
        assert!(looks_like_key(&"a1".repeat(16)));
    }

    #[test]
    fn stays_quiet_without_a_key() {
        let folder = std::env::temp_dir().join(format!("capas-teste-{}", std::process::id()));
        assert!(!has_key(&folder));
        assert_eq!(cover(&folder, "steam:10", Some(10), "x").unwrap(), None);
    }
}
