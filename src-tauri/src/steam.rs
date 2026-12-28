//! Lê a biblioteca da Steam direto dos arquivos locais (sem rede nem login).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Game {
    pub appid: u32,
    pub title: String,
    pub minutes: u64,
    /// Segundos desde 1970; None = nunca jogado.
    pub last_played: Option<u64>,
    pub cover: Option<PathBuf>,
    /// None = instalado. Some = ainda na fila, baixando ou pausado.
    pub download: Option<Download>,
}

#[derive(Debug, Serialize)]
pub struct Download {
    /// Bytes, como a Steam gravou pela última vez (ela não grava a cada instante).
    pub done: u64,
    pub total: u64,
    pub paused: bool,
}

/// Steamworks Common Redistributables: aparece como app, mas não é um jogo.
const NOT_GAMES: [u32; 1] = [228980];
const FULLY_INSTALLED: u64 = 4;
const UPDATE_PAUSED: u64 = 512;

// ---------- Formato VDF (usado em .vdf e .acf) ----------

enum Value {
    Text(String),
    Block(Vec<(String, Value)>),
}

impl Value {
    /// Busca uma chave sem diferenciar maiúsculas, como a própria Steam.
    fn get(&self, key: &str) -> Option<&Value> {
        self.entries()
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v)
    }

    fn entries(&self) -> &[(String, Value)] {
        match self {
            Value::Block(entries) => entries,
            Value::Text(_) => &[],
        }
    }

    fn text(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            Value::Text(text) => Some(text),
            Value::Block(_) => None,
        }
    }

    fn number(&self, key: &str) -> Option<u64> {
        self.text(key)?.parse().ok()
    }
}

enum Token {
    Text(String),
    Open,
    Close,
}

fn tokens(source: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' => out.push(Token::Open),
            '}' => out.push(Token::Close),
            '"' => {
                let mut text = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => match chars.next() {
                            Some('n') => text.push('\n'),
                            Some('t') => text.push('\t'),
                            Some(other) => text.push(other),
                            None => break,
                        },
                        other => text.push(other),
                    }
                }
                out.push(Token::Text(text));
            }
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

fn parse_block(tokens: &mut impl Iterator<Item = Token>) -> Vec<(String, Value)> {
    let mut entries = Vec::new();
    while let Some(token) = tokens.next() {
        let key = match token {
            Token::Text(key) => key,
            Token::Close => break,
            Token::Open => continue,
        };
        match tokens.next() {
            Some(Token::Text(text)) => entries.push((key, Value::Text(text))),
            Some(Token::Open) => entries.push((key, Value::Block(parse_block(tokens)))),
            _ => break,
        }
    }
    entries
}

fn read_vdf(path: &Path) -> Option<Value> {
    let bytes = fs::read(path).ok()?;
    let source = String::from_utf8_lossy(&bytes);
    Some(Value::Block(parse_block(&mut tokens(&source).into_iter())))
}

// ---------- Biblioteca ----------

#[cfg(windows)]
pub fn find_root() -> Option<PathBuf> {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use winreg::RegKey;

    [
        (HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamPath"),
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Valve\Steam", "InstallPath"),
    ]
    .into_iter()
    .filter_map(|(hive, key, name)| {
        let path: String = RegKey::predef(hive).open_subkey(key).ok()?.get_value(name).ok()?;
        Some(PathBuf::from(path))
    })
    .find(|path| path.join("steamapps").is_dir())
}

#[cfg(not(windows))]
pub fn find_root() -> Option<PathBuf> {
    None
}

/// Nome que a conta usa na Steam, se ela já entrou no programa da Steam neste PC.
pub fn account_name(root: &Path, steam_id: &str) -> Option<String> {
    let file = read_vdf(&root.join("config/loginusers.vdf"))?;
    let user = file.get("users")?.get(steam_id)?;
    user.text("PersonaName").or_else(|| user.text("AccountName")).map(str::to_string)
}

/// A pasta da Steam mais as bibliotecas em outros discos.
fn libraries(root: &Path) -> Vec<PathBuf> {
    let mut found = vec![root.to_path_buf()];
    if let Some(file) = read_vdf(&root.join("steamapps").join("libraryfolders.vdf")) {
        if let Some(folders) = file.get("libraryfolders") {
            for (_, folder) in folders.entries() {
                if let Some(path) = folder.text("path") {
                    found.push(PathBuf::from(path));
                }
            }
        }
    }
    found
}

/// (minutos jogados, última vez) por appid, somando as contas deste PC.
fn playtimes(root: &Path) -> HashMap<u32, (u64, u64)> {
    let mut times: HashMap<u32, (u64, u64)> = HashMap::new();
    let Ok(users) = fs::read_dir(root.join("userdata")) else {
        return times;
    };
    for user in users.flatten() {
        let Some(file) = read_vdf(&user.path().join("config").join("localconfig.vdf")) else {
            continue;
        };
        let apps = ["UserLocalConfigStore", "Software", "Valve", "Steam", "apps"]
            .iter()
            .try_fold(&file, |node, key| node.get(key));
        for (id, app) in apps.map(Value::entries).unwrap_or_default() {
            let Ok(appid) = id.parse() else { continue };
            let entry = times.entry(appid).or_default();
            entry.0 += app.number("Playtime").unwrap_or(0);
            entry.1 = entry.1.max(app.number("LastPlayed").unwrap_or(0));
        }
    }
    times
}

/// A capa vertical que a própria Steam já baixou, se houver.
fn cover(root: &Path, appid: u32) -> Option<PathBuf> {
    const NAME: &str = "library_600x900.jpg";
    let cache = root.join("appcache").join("librarycache");
    let folder = cache.join(appid.to_string());
    // O layout do cache mudou entre versões da Steam.
    let mut candidates = vec![folder.join(NAME), cache.join(format!("{appid}_{NAME}"))];
    if let Ok(entries) = fs::read_dir(&folder) {
        candidates.extend(entries.flatten().map(|e| e.path().join(NAME)));
    }
    candidates.into_iter().find(|path| path.is_file())
}

/// Os jogos marcados como ocultos na Steam, somando as contas deste PC.
/// A Steam guarda a coleção "hidden" num JSON de pares [chave, {value: "<json>"}].
pub fn hidden_games(root: &Path) -> HashSet<u32> {
    let mut hidden = HashSet::new();
    let users = fs::read_dir(root.join("userdata")).into_iter().flatten().flatten();
    for user in users {
        let file = user.path().join("config/cloudstorage/cloud-storage-namespace-1.json");
        let Ok(bytes) = fs::read(file) else { continue };
        let Ok(entries) = serde_json::from_slice::<Vec<(String, serde_json::Value)>>(&bytes) else {
            continue;
        };
        let collection = entries
            .iter()
            .find(|(key, entry)| key == "user-collections.hidden" && entry["is_deleted"] != true)
            .and_then(|(_, entry)| serde_json::from_str::<serde_json::Value>(entry["value"].as_str()?).ok());
        let Some(collection) = collection else { continue };
        let ids = |list: &str| -> HashSet<u32> {
            let values = collection[list].as_array().into_iter().flatten();
            values.filter_map(|v| u32::try_from(v.as_u64()?).ok()).collect()
        };
        hidden.extend(ids("added").difference(&ids("removed")));
    }
    hidden
}

/// (nome, pasta) de um jogo instalado.
pub fn install_folder(root: &Path, appid: u32) -> Option<(String, PathBuf)> {
    libraries(root).into_iter().find_map(|library| {
        let apps = library.join("steamapps");
        let file = read_vdf(&apps.join(format!("appmanifest_{appid}.acf")))?;
        let state = file.get("AppState")?;
        let folder = state.text("installdir").filter(|name| !name.is_empty())?;
        Some((state.text("name")?.to_string(), apps.join("common").join(folder)))
    })
}

pub fn installed_games(root: &Path) -> Vec<Game> {
    let times = playtimes(root);
    let mut games: HashMap<u32, Game> = HashMap::new();

    for library in libraries(root) {
        let Ok(entries) = fs::read_dir(library.join("steamapps")) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.starts_with("appmanifest_") || !name.ends_with(".acf") {
                continue;
            }
            let Some(file) = read_vdf(&entry.path()) else { continue };
            let Some(state) = file.get("AppState") else { continue };
            let (Some(appid), Some(title)) = (state.number("appid"), state.text("name")) else {
                continue;
            };
            let Ok(appid) = u32::try_from(appid) else { continue };
            if NOT_GAMES.contains(&appid) {
                continue;
            }
            let flags = state.number("StateFlags").unwrap_or(0);
            let download = (flags & FULLY_INSTALLED == 0).then(|| Download {
                done: state.number("BytesDownloaded").unwrap_or(0),
                total: state.number("BytesToDownload").unwrap_or(0),
                paused: flags & UPDATE_PAUSED != 0,
            });
            let (minutes, played) = times.get(&appid).copied().unwrap_or_default();
            let played = played.max(state.number("LastPlayed").unwrap_or(0));
            games.insert(
                appid,
                Game {
                    appid,
                    title: title.to_string(),
                    minutes,
                    last_played: (played > 0).then_some(played),
                    cover: cover(root, appid),
                    download,
                },
            );
        }
    }

    let mut games: Vec<Game> = games.into_values().collect();
    games.sort_by_key(|game| game.title.to_lowercase());
    games
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: PathBuf, content: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn manifest(appid: u32, name: &str, flags: u32) -> String {
        format!(
            "\"AppState\"\n{{\n \"appid\" \"{appid}\"\n \"name\" \"{name}\"\n \"StateFlags\" \"{flags}\"\n}}\n"
        )
    }

    #[test]
    fn reads_installed_games_from_every_library() {
        let base = std::env::temp_dir().join(format!("steam-teste-{}", std::process::id()));
        let root = base.join("Steam");
        let other = base.join("OutroDisco");
        let escaped = other.to_string_lossy().replace('\\', "\\\\");

        write(
            root.join("steamapps/libraryfolders.vdf"),
            &format!("\"libraryfolders\"\n{{\n \"1\" {{ \"path\" \"{escaped}\" }}\n}}\n"),
        );
        write(root.join("steamapps/appmanifest_10.acf"), &manifest(10, "Zebra", 4));
        write(
            root.join("steamapps/appmanifest_20.acf"),
            r#""AppState" { "appid" "20" "name" "Baixando" "StateFlags" "1538"
                "BytesToDownload" "1000" "BytesDownloaded" "250" }"#,
        );
        write(root.join("steamapps/appmanifest_228980.acf"), &manifest(228980, "Redist", 4));
        write(other.join("steamapps/appmanifest_30.acf"), &manifest(30, "abelha", 4));
        write(
            root.join("userdata/1/config/localconfig.vdf"),
            r#""UserLocalConfigStore" { "Software" { "Valve" { "Steam" { "apps" {
                "10" { "Playtime" "125" "LastPlayed" "1700000000" }
            } } } } }"#,
        );
        write(root.join("appcache/librarycache/30/abc123/library_600x900.jpg"), "jpg");

        write(
            root.join("userdata/1/config/cloudstorage/cloud-storage-namespace-1.json"),
            r#"[["user-collections.favorite",{"value":"{\"added\":[10]}"}],
                ["user-collections.hidden",{"value":"{\"added\":[20,30],\"removed\":[30]}"}]]"#,
        );

        let games = installed_games(&root);
        assert_eq!(hidden_games(&root), HashSet::from([20]));
        fs::remove_dir_all(&base).unwrap();

        let titles: Vec<&str> = games.iter().map(|g| g.title.as_str()).collect();
        assert_eq!(titles, ["abelha", "Baixando", "Zebra"]);
        assert!(games[0].cover.is_some());
        assert_eq!(games[0].last_played, None);
        assert!(games[0].download.is_none());
        let download = games[1].download.as_ref().unwrap();
        assert_eq!((download.done, download.total, download.paused), (250, 1000, true));
        assert_eq!(games[2].minutes, 125);
        assert_eq!(games[2].last_played, Some(1_700_000_000));
    }
}
