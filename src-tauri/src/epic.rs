//! Jogos da Epic. Os instalados vêm dos arquivos que o Epic Games Launcher grava no PC, sem
//! conta. A biblioteca completa precisa de login: a pessoa entra na página oficial da Epic, e o
//! launcher troca o código que ela devolve usando a identificação do app da própria Epic, como
//! fazem o Playnite e o Legendary. A Epic não oferece outro caminho para programas de terceiros,
//! e por isso a tela avisa do risco antes. O login nunca entra no backup.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Emitter, Manager, Url, WebviewUrl, WebviewWindowBuilder};
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

use crate::session::crypt;

pub const LOGIN_WINDOW: &str = "epic-login";
const COOKIE: &str = "jc_epic_code";
const SITE: &str = "https://www.epicgames.com/";
/// Identificação pública do Epic Games Launcher, a mesma do código do Legendary.
const CLIENT: &str = "34a02cf8f4414e29b15921876da36f9a";
const BASIC: &str = "basic MzRhMDJjZjhmNDQxNGUyOWIxNTkyMTg3NmRhMzZmOWE6ZGFhZmJjY2M3Mzc3NDUwMzlkZmZlNTNkOTRmYzc2Y2Y=";
const AGENT: &str = "UELauncher/11.0.1-14907503+++Portal+Release-Live Windows/10.0.19041.1.256.64bit";
const TOKEN: &str = "https://account-public-service-prod03.ol.epicgames.com/account/api/oauth/token";
const LIBRARY: &str = "https://library-service.live.use1a.on.epicgames.com/library/api/public/items";
const CATALOG: &str = "https://catalog-public-service-prod06.ol.epicgames.com/catalog/api/shared/namespace";
const LOGIN_LIMIT: Duration = Duration::from_secs(20 * 60);
const FRESH: Duration = Duration::from_secs(60 * 60);

/// Lê o código na página final do login e o deixa num cookie, que o launcher sabe ler.
const READ_CODE: &str = r#"if (location.hostname === 'www.epicgames.com' && location.pathname === '/id/api/redirect') {
  const found = /"authorizationCode"\s*:\s*"([0-9a-zA-Z]+)"/.exec(document.body?.textContent ?? '');
  if (found) document.cookie = 'jc_epic_code=' + found[1] + ';path=/;secure;max-age=120';
}"#;

#[derive(Serialize, Deserialize)]
pub struct Account {
    access_token: String,
    refresh_token: String,
    account_id: String,
    pub name: String,
    /// Segundos desde 1970.
    expires: u64,
}

/// Um jogo da Epic, instalado ou só na conta.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Game {
    pub app: String,
    pub namespace: String,
    pub item: String,
    pub title: String,
    pub cover: Option<String>,
    #[serde(default)]
    pub installed: bool,
    #[serde(skip)]
    pub folder: PathBuf,
}

/// O que já se sabe da conta: `None` = item que não é jogo (para não perguntar de novo).
#[derive(Default, Serialize, Deserialize)]
struct Library(BTreeMap<String, Option<Game>>);

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Só letras, números e poucos sinais: vão dentro de um endereço.
fn safe(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

// ---------- Instalados ----------

fn manifests() -> PathBuf {
    let data = std::env::var_os("ProgramData").map_or_else(|| PathBuf::from(r"C:\ProgramData"), PathBuf::from);
    data.join(r"Epic\EpicGamesLauncher\Data\Manifests")
}

fn parse_manifest(text: &str) -> Option<Game> {
    let value: Value = serde_json::from_str(text).ok()?;
    let field = |name: &str| value[name].as_str().unwrap_or_default().to_string();
    let (app, main) = (field("AppName"), field("MainGameAppName"));
    let is_game = value["AppCategories"].as_array()?.iter().any(|c| c == "games");
    // Complementos apontam para outro jogo; instalação pela metade ainda não abre.
    if !is_game || (!main.is_empty() && main != app) || value["bIsIncompleteInstall"] == true {
        return None;
    }
    let game = Game {
        app,
        namespace: field("CatalogNamespace"),
        item: field("CatalogItemId"),
        title: field("DisplayName"),
        cover: None,
        installed: true,
        folder: field("InstallLocation").into(),
    };
    (safe(&game.app) && safe(&game.namespace) && safe(&game.item) && game.folder.is_dir()).then_some(game)
}

/// O launcher novo registra cada jogo na lista de programas do Windows.
/// `id` é "namespace:catalogItemId:appName".
fn from_registry(id: &str, title: String, folder: PathBuf) -> Option<Game> {
    let mut parts = id.split(':');
    let (namespace, item, app) = (parts.next()?, parts.next()?, parts.next()?);
    let valid = parts.next().is_none() && [namespace, item, app].into_iter().all(safe);
    (valid && !title.is_empty() && folder.is_dir()).then(|| Game {
        app: app.into(),
        namespace: namespace.into(),
        item: item.into(),
        title,
        cover: None,
        installed: true,
        folder,
    })
}

fn registered() -> Vec<Game> {
    const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
    let mut found = Vec::new();
    for hive in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let Ok(list) = RegKey::predef(hive).open_subkey(UNINSTALL) else { continue };
        for name in list.enum_keys().flatten().filter(|name| name.starts_with("EpicGames-")) {
            let Ok(key) = list.open_subkey(&name) else { continue };
            let value = |name: &str| key.get_value::<String, _>(name).unwrap_or_default();
            found.extend(from_registry(&value("EpicAppId"), value("DisplayName"), value("InstallLocation").into()));
        }
    }
    found
}

/// Este jogo pode ser desinstalado por um endereço (só no launcher novo).
pub fn has_uninstaller(app: &str) -> bool {
    registered().iter().any(|game| game.app == app)
}

/// Do launcher novo (registro) e do antigo (arquivos .item), sem repetir.
pub fn installed() -> Vec<Game> {
    let mut games = registered();
    let known: HashSet<String> = games.iter().map(|game| game.app.clone()).collect();
    games.extend(from_manifests().into_iter().filter(|game| !known.contains(&game.app)));
    games
}

fn from_manifests() -> Vec<Game> {
    fs::read_dir(manifests())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|e| e == "item"))
        .filter_map(|entry| parse_manifest(&fs::read_to_string(entry.path()).ok()?))
        .collect()
}

// ---------- Sessão ----------

fn session_file(folder: &Path) -> PathBuf {
    folder.join("epic_sessao.bin")
}

fn library_file(folder: &Path) -> PathBuf {
    folder.join("epic_biblioteca.json")
}

pub fn account(folder: &Path) -> Option<Account> {
    let sealed = fs::read(session_file(folder)).ok()?;
    serde_json::from_slice(&crypt(&sealed, false)?).ok()
}

fn save(folder: &Path, account: &Account) -> Result<(), String> {
    let text = serde_json::to_vec(account).map_err(|e| e.to_string())?;
    let sealed = crypt(&text, true).ok_or("O Windows não conseguiu cifrar o login")?;
    fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    fs::write(session_file(folder), sealed).map_err(|e| e.to_string())
}

fn request_token(form: [(&str, &str); 3]) -> Result<Account, String> {
    let mut response = ureq::post(TOKEN)
        .header("Authorization", BASIC)
        .header("User-Agent", AGENT)
        .send_form(form)
        .map_err(|e| format!("A Epic recusou o login: {e}"))?;
    let text = response.body_mut().read_to_string().map_err(|e| e.to_string())?;
    let value: Value = serde_json::from_str(&text).map_err(|_| "Resposta inesperada da Epic")?;
    let field = |name: &str| value[name].as_str().map(str::to_string).ok_or("Resposta inesperada da Epic");
    Ok(Account {
        access_token: field("access_token")?,
        refresh_token: field("refresh_token")?,
        account_id: field("account_id")?,
        name: field("displayName").unwrap_or_default(),
        expires: now() + value["expires_in"].as_u64().unwrap_or(0),
    })
}

/// Token válido, renovado se preciso.
fn token(folder: &Path) -> Result<String, String> {
    let saved = account(folder).ok_or("Entre na Epic em Configurações")?;
    if saved.expires > now() + 120 {
        return Ok(saved.access_token);
    }
    let new = request_token([
        ("grant_type", "refresh_token"),
        ("refresh_token", &saved.refresh_token),
        ("token_type", "eg1"),
    ])
    .map_err(|_| "O login da Epic venceu. Em Configurações, saia e entre de novo")?;
    save(folder, &new)?;
    Ok(new.access_token)
}

// ---------- Login ----------

fn web_folder(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("epic_web"))
}

/// Só conexões seguras: a conta pode ser ligada ao Google, à Steam e a outros.
fn may_visit(url: &Url) -> bool {
    url.scheme() == "https" || url.as_str() == "about:blank"
}

pub fn cancel(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(LOGIN_WINDOW) {
        let _ = window.destroy();
    }
    crate::store::hide_keyboard(app);
}

/// Abre a página e espera a pessoa entrar. None = ela fechou a janela.
pub fn login(app: &AppHandle, folder: &Path) -> Result<Option<String>, String> {
    if app.get_webview_window(LOGIN_WINDOW).is_some() {
        return Err("A janela da Epic já está aberta".into());
    }
    let main = app.get_webview_window("main").ok_or("A janela do launcher sumiu")?;
    let scale = main.scale_factor().map_err(|e| e.to_string())?;
    let screen = main.inner_size().map_err(|e| e.to_string())?.to_logical::<f64>(scale);
    let url = format!(
        "{SITE}id/login?redirectUrl=https%3A%2F%2Fwww.epicgames.com%2Fid%2Fapi%2Fredirect%3FclientId%3D{CLIENT}%26responseType%3Dcode"
    );
    let url: Url = url.parse().map_err(|_| "Endereço inválido")?;
    let page = WebviewWindowBuilder::new(app, LOGIN_WINDOW, WebviewUrl::External(url))
        .title("Entrar na Epic Games")
        .data_directory(web_folder(app)?)
        .on_navigation(may_visit)
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .parent(&main)
        .map_err(|e| e.to_string())?
        .inner_size((screen.width * 0.7).min(1100.0), screen.height * 0.8)
        .center()
        .skip_taskbar(true)
        .build()
        .map_err(|e| e.to_string())?;
    #[cfg(windows)]
    if let Ok(handle) = page.hwnd() {
        use crate::steam_pad::{Target, start};
        crate::store::prepare_keyboard(app).map_err(|e| e.to_string())?;
        start(app.clone(), Target::Epic(handle.0 as isize));
    }

    let site: Url = SITE.parse().map_err(|_| "Endereço inválido")?;
    let started = Instant::now();
    while started.elapsed() < LOGIN_LIMIT {
        thread::sleep(Duration::from_millis(700));
        if app.get_webview_window(LOGIN_WINDOW).is_none() {
            crate::store::hide_keyboard(app);
            return Ok(None);
        }
        let _ = page.eval(READ_CODE);
        let cookies = page.cookies_for_url(site.clone()).unwrap_or_default();
        let Some(cookie) = cookies.iter().find(|c| c.name() == COOKIE) else { continue };
        let code = cookie.value().to_string();
        cancel(app);
        let _ = main.set_focus();
        let found =
            request_token([("grant_type", "authorization_code"), ("code", &code), ("token_type", "eg1")])?;
        save(folder, &found)?;
        // A lista salva podia ser de outra conta.
        let _ = fs::remove_file(library_file(folder));
        return Ok(Some(found.name));
    }
    cancel(app);
    Ok(None)
}

/// Apaga o login, a lista e os cookies da Epic.
pub fn logout(app: &AppHandle, folder: &Path) -> Result<(), String> {
    cancel(app);
    for file in [session_file(folder), library_file(folder)] {
        match fs::remove_file(file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
            _ => {}
        }
    }
    let web = web_folder(app)?;
    if !web.exists() {
        return Ok(());
    }
    let page = WebviewWindowBuilder::new(app, "epic-limpeza", WebviewUrl::External("about:blank".parse().map_err(|_| "")?))
        .data_directory(web)
        .visible(false)
        .focused(false)
        .skip_taskbar(true)
        .build()
        .map_err(|e| e.to_string())?;
    let result = page.clear_all_browsing_data().map_err(|e| e.to_string());
    thread::sleep(Duration::from_secs(1));
    let _ = page.destroy();
    result
}

// ---------- Biblioteca ----------

fn get(token: &str, url: &str, query: &[(&str, &str)]) -> Result<Value, String> {
    let mut request = ureq::get(url).header("Authorization", &format!("bearer {token}")).header("User-Agent", AGENT);
    for (key, value) in query {
        request = request.query(key, value);
    }
    let mut response = request.call().map_err(|e| format!("Não consegui falar com a Epic: {e}"))?;
    let text = response.body_mut().read_to_string().map_err(|e| e.to_string())?;
    serde_json::from_str(&text).map_err(|_| "Resposta inesperada da Epic".into())
}

/// (appName, namespace, catalogItemId) de tudo que está na conta.
fn owned_items(token: &str) -> Result<Vec<(String, String, String)>, String> {
    let mut found = Vec::new();
    let mut cursor = String::new();
    loop {
        let mut query = vec![("includeMetadata", "true")];
        if !cursor.is_empty() {
            query.push(("cursor", &cursor));
        }
        let page = get(token, LIBRARY, &query)?;
        for record in page["records"].as_array().ok_or("Resposta inesperada da Epic")? {
            let field = |name: &str| record[name].as_str().unwrap_or_default().to_string();
            let (app, namespace, item) = (field("appName"), field("namespace"), field("catalogItemId"));
            // "ue" é o conteúdo da Unreal Engine.
            if namespace != "ue" && safe(&app) && safe(&namespace) && safe(&item) {
                found.push((app, namespace, item));
            }
        }
        match page["responseMetadata"]["nextCursor"].as_str() {
            Some(next) if next != cursor => cursor = next.to_string(),
            _ => return Ok(found),
        }
    }
}

/// O jogo descrito pelo catálogo; None se for complemento ou outra coisa.
fn from_catalog(info: &Value, app: &str, namespace: &str, item: &str) -> Option<Game> {
    let is_game = info["categories"].as_array()?.iter().any(|c| c["path"] == "games");
    if !is_game || !info["mainGameItem"].is_null() {
        return None;
    }
    let images = info["keyImages"].as_array();
    let cover = images.and_then(|all| {
        let image = all.iter().find(|i| i["type"] == "DieselGameBoxTall")?;
        image["url"].as_str().filter(|url| url.starts_with("https://")).map(str::to_string)
    });
    Some(Game {
        app: app.into(),
        namespace: namespace.into(),
        item: item.into(),
        title: info["title"].as_str()?.to_string(),
        cover,
        installed: false,
        folder: PathBuf::new(),
    })
}

fn load_library(folder: &Path) -> Library {
    fs::read(library_file(folder)).ok().and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default()
}

fn sync(folder: &Path) -> Result<(), String> {
    let token = token(folder)?;
    let owned = owned_items(&token)?;
    let mut library = load_library(folder);
    let keep: HashSet<&str> = owned.iter().map(|(app, ..)| app.as_str()).collect();
    library.0.retain(|app, _| keep.contains(app.as_str()));

    let new: Vec<_> = owned.iter().filter(|(app, ..)| !library.0.contains_key(app)).collect();
    let results = Mutex::new(Vec::new());
    thread::scope(|scope| {
        for chunk in new.chunks(new.len().div_ceil(8).max(1)) {
            scope.spawn(|| {
                for (app, namespace, item) in chunk.iter().map(|entry| &**entry) {
                    let url = format!("{CATALOG}/{namespace}/bulk/items");
                    let query = [
                        ("id", item.as_str()),
                        ("includeMainGameDetails", "true"),
                        ("country", "BR"),
                        ("locale", "pt-BR"),
                    ];
                    // Uma falha só deixa este jogo para a próxima vez.
                    let Ok(reply) = get(&token, &url, &query) else { continue };
                    let game = from_catalog(&reply[item.as_str()], app, namespace, item);
                    if let Ok(mut results) = results.lock() {
                        results.push((app.clone(), game));
                    }
                }
            });
        }
    });
    library.0.extend(results.into_inner().map_err(|e| e.to_string())?);
    let text = serde_json::to_vec(&library).map_err(|e| e.to_string())?;
    fs::write(library_file(folder), text).map_err(|e| e.to_string())
}

/// Instalados e, com login, o resto da conta. Responde na hora com o que já sabe; se a lista
/// salva estiver velha, atualiza por trás e avisa a tela.
pub fn games(app: &AppHandle, folder: &Path) -> Vec<Game> {
    static SYNCING: AtomicBool = AtomicBool::new(false);
    let logged = account(folder).is_some();
    let stale = fs::metadata(library_file(folder))
        .and_then(|m| m.modified())
        .ok()
        .and_then(|at| at.elapsed().ok())
        .is_none_or(|age| age > FRESH);
    if logged && stale && !SYNCING.swap(true, Ordering::SeqCst) {
        let (app, folder) = (app.clone(), folder.to_path_buf());
        thread::spawn(move || {
            let result = sync(&folder);
            SYNCING.store(false, Ordering::SeqCst);
            let _ = match result {
                Ok(()) => app.emit_to("main", "library-changed", ()),
                Err(error) => app.emit_to("main", "epic-error", error),
            };
        });
    }
    let mut games = installed();
    if logged {
        let mut known = load_library(folder).0;
        for game in &mut games {
            game.cover = known.remove(&game.app).flatten().and_then(|owned| owned.cover);
        }
        games.extend(known.into_values().flatten());
    }
    games
}

/// Endereço que o Epic Games Launcher entende, só para um jogo conhecido.
pub fn link(folder: &Path, app: &str, action: &str) -> Result<String, String> {
    let game = installed()
        .into_iter()
        .find(|g| g.app == app)
        .or_else(|| load_library(folder).0.remove(app).flatten())
        .ok_or("Jogo da Epic desconhecido")?;
    let Game { namespace, item, app, .. } = game;
    let extra = if action == "launch" { "&silent=true" } else { "" };
    Ok(format!("com.epicgames.launcher://apps/{namespace}%3A{item}%3A{app}?action={action}{extra}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_installed_games_and_skips_add_ons() {
        let folder = std::env::temp_dir().display().to_string().replace('\\', "\\\\");
        let manifest = |app: &str, main: &str| {
            format!(
                r#"{{"AppName":"{app}","MainGameAppName":"{main}","AppCategories":["public","games"],
                "CatalogNamespace":"ns","CatalogItemId":"item","DisplayName":"Jogo","InstallLocation":"{folder}"}}"#
            )
        };
        let game = parse_manifest(&manifest("Abc", "Abc")).unwrap();
        assert_eq!((game.title.as_str(), game.installed), ("Jogo", true));
        assert!(parse_manifest(&manifest("Dlc", "Abc")).is_none());
        assert!(parse_manifest(&manifest("a b", "")).is_none());
    }

    #[test]
    fn reads_the_new_launcher_registration() {
        let folder = std::env::temp_dir();
        let game = from_registry("ns:item:app", "Jogo".into(), folder.clone()).unwrap();
        assert_eq!((game.namespace.as_str(), game.item.as_str(), game.app.as_str()), ("ns", "item", "app"));
        assert!(from_registry("ns:item", "Jogo".into(), folder.clone()).is_none());
        assert!(from_registry("ns:item:a&b", "Jogo".into(), folder).is_none());
    }

    /// Mostra os instalados deste PC: cargo test this_pc_epic -- --ignored --nocapture
    #[test]
    #[ignore]
    fn this_pc_epic() {
        for game in installed() {
            println!("{} | {} | desinstala={}", game.title, game.folder.display(), has_uninstaller(&game.app));
        }
    }

    #[test]
    fn keeps_only_games_from_the_catalog() {
        let info = serde_json::json!({ "title": "Jogo", "categories": [{ "path": "games" }],
            "keyImages": [{ "type": "DieselGameBoxTall", "url": "https://cdn1.epicgames.com/a.jpg" }] });
        assert!(from_catalog(&info, "a", "n", "i").unwrap().cover.is_some());
        let addon = serde_json::json!({ "title": "DLC", "categories": [{ "path": "games" }], "mainGameItem": {} });
        assert!(from_catalog(&addon, "a", "n", "i").is_none());
    }
}
