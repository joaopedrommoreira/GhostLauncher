//! Entrar na Steam pela página oficial dela, numa janela do launcher, como o Playnite.
//! Para a Steam é um navegador comum: o login, o QR Code e a renovação são feitos pela própria
//! página. O launcher só lê o cookie que ela deixa. (O método antigo se passava pelo app do
//! celular, e isso levou a Steam a bloquear a conta por suspeita de invasão.)

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use crate::connections;
use crate::session::{self, Session};
use crate::steam;

pub const LOGIN_WINDOW: &str = "steam-login";
const LOGIN: &str = "https://store.steampowered.com/login/?l=brazilian";
/// O mesmo endereço para onde a loja manda o navegador quando o acesso vence.
const RENEW: &str = "https://login.steampowered.com/jwt/refresh?redir=https%3A%2F%2Fstore.steampowered.com%2Flogin%2F";
const STORE: &str = "https://store.steampowered.com/";
const COOKIE: &str = "steamLoginSecure";

const LOGIN_LIMIT: Duration = Duration::from_secs(15 * 60);
const RENEW_LIMIT: Duration = Duration::from_secs(12);
/// Depois de uma renovação que falhou, não insiste a cada consulta.
const RETRY: Duration = Duration::from_secs(10 * 60);

/// Uma renovação por vez, e quando a última falhou.
#[derive(Default)]
pub struct Renewal(Mutex<Option<Instant>>);

/// Navegador separado do resto do launcher, para "Sair" apagar tudo dele.
pub fn folder(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("steam_web"))
}

/// A janela só anda por páginas da Steam.
fn is_steam_page(url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default();
    let belongs = |domain: &str| host == domain || host.ends_with(&format!(".{domain}"));
    url.as_str() == "about:blank"
        || (url.scheme() == "https" && (belongs("steampowered.com") || belongs("steamcommunity.com")))
}

fn window<'a>(
    app: &'a AppHandle,
    label: &str,
    url: &str,
) -> Result<WebviewWindowBuilder<'a, tauri::Wry, AppHandle>, String> {
    let url: Url = url.parse().map_err(|_| "Endereço inválido")?;
    Ok(WebviewWindowBuilder::new(app, label, WebviewUrl::External(url))
        .data_directory(folder(app)?)
        .on_navigation(is_steam_page)
        .on_new_window(|_, _| NewWindowResponse::Deny))
}

fn hidden(app: &AppHandle, url: &str) -> Result<WebviewWindow, String> {
    // Um nome por janela: a anterior pode ainda estar fechando.
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let label = format!("steam-oculta-{}", COUNT.fetch_add(1, Ordering::Relaxed));
    window(app, &label, url)?
        .visible(false)
        .focused(false)
        .skip_taskbar(true)
        .build()
        .map_err(|e| e.to_string())
}

/// O acesso que a página deixou, se ainda vale.
fn current(window: &WebviewWindow) -> Option<Session> {
    let cookies = window.cookies_for_url(STORE.parse().ok()?).ok()?;
    let cookie = cookies.iter().find(|cookie| cookie.name() == COOKIE)?;
    Session::from_cookie(cookie.value()).filter(Session::is_fresh)
}

/// Abre a página e espera a pessoa entrar. None = ela fechou a janela.
pub fn login(app: &AppHandle) -> Result<Option<Session>, String> {
    if app.get_webview_window(LOGIN_WINDOW).is_some() {
        return Err("A janela da Steam já está aberta".into());
    }
    let main = app.get_webview_window("main").ok_or("A janela do launcher sumiu")?;
    let scale = main.scale_factor().map_err(|e| e.to_string())?;
    let screen = main.inner_size().map_err(|e| e.to_string())?.to_logical::<f64>(scale);
    let page = window(app, LOGIN_WINDOW, LOGIN)?
        .title("Entrar na Steam")
        .parent(&main)
        .map_err(|e| e.to_string())?
        .inner_size((screen.width * 0.7).min(1100.0), screen.height * 0.68)
        .center()
        .skip_taskbar(true)
        .build()
        .map_err(|e| e.to_string())?;
    #[cfg(windows)]
    if let Ok(handle) = page.hwnd() {
        use crate::steam_pad::{Target, start};
        start(app.clone(), Target::Login(handle.0 as isize));
    }

    let started = Instant::now();
    while started.elapsed() < LOGIN_LIMIT {
        thread::sleep(Duration::from_secs(1));
        if app.get_webview_window(LOGIN_WINDOW).is_none() {
            return Ok(None);
        }
        if let Some(mut found) = current(&page) {
            // A página ainda termina de gravar o que usa para renovar o acesso.
            thread::sleep(Duration::from_secs(2));
            let _ = page.destroy();
            let _ = main.set_focus();
            found.account = steam::find_root()
                .and_then(|root| steam::account_name(&root, &found.steam_id))
                .unwrap_or_default();
            if let Ok(mut failed) = app.state::<Renewal>().0.lock() {
                *failed = None;
            }
            return Ok(Some(found));
        }
    }
    cancel(app);
    Ok(None)
}

pub fn cancel(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(LOGIN_WINDOW) {
        let _ = window.destroy();
    }
}

/// Deixa a própria Steam renovar, numa janela escondida com os cookies do login.
fn renew(app: &AppHandle) -> Option<Session> {
    let page = hidden(app, RENEW).ok()?;
    let started = Instant::now();
    let mut found = None;
    let mut refused: Option<Instant> = None;
    while found.is_none() && started.elapsed() < RENEW_LIMIT {
        thread::sleep(Duration::from_millis(300));
        found = current(&page);
        // Parou na página de login sem acesso novo: a Steam quer que a pessoa entre de novo.
        let at_login = page.url().is_ok_and(|url| {
            url.host_str() == Some("store.steampowered.com") && url.path().starts_with("/login")
        });
        if at_login && refused.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(2) {
            break;
        }
    }
    let _ = page.destroy();
    found
}

/// Token para consultar a Steam, renovado se já venceu.
pub fn token(app: &AppHandle, file: &Path) -> Result<String, String> {
    let state = app.state::<Renewal>();
    let mut failed = state.0.lock().map_err(|e| e.to_string())?;
    let saved = session::load(file)?.ok_or("Entre na Steam em Configurações")?;
    if saved.is_fresh() {
        return Ok(saved.access_token);
    }
    if connections::read().network == connections::Network::Offline {
        return Err("Sem conexão com a Steam".into());
    }
    let expired = "O login da Steam venceu. Em Configurações, saia e entre de novo";
    if failed.is_some_and(|at| at.elapsed() < RETRY) {
        return Err(expired.into());
    }
    let Some(mut new) = renew(app).filter(|new| new.steam_id == saved.steam_id) else {
        *failed = Some(Instant::now());
        return Err(expired.into());
    };
    *failed = None;
    new.account = saved.account;
    session::save(file, &new)?;
    Ok(new.access_token)
}

/// Apaga os cookies da Steam guardados pelo launcher.
pub fn forget(app: &AppHandle) -> Result<(), String> {
    cancel(app);
    if !folder(app)?.exists() {
        return Ok(());
    }
    let state = app.state::<Renewal>();
    let mut failed = state.0.lock().map_err(|e| e.to_string())?;
    let page = hidden(app, "about:blank")?;
    let result = page.clear_all_browsing_data().map_err(|e| e.to_string());
    // A limpeza continua por um instante depois da chamada.
    thread::sleep(Duration::from_secs(1));
    let _ = page.destroy();
    *failed = None;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_on_steam_pages() {
        let allowed = |url: &str| is_steam_page(&url.parse().unwrap());
        assert!(allowed(LOGIN) && allowed(RENEW) && allowed("https://steamcommunity.com/login/"));
        assert!(!allowed("http://store.steampowered.com/"));
        assert!(!allowed("https://store.steampowered.com.exemplo.com/"));
        assert!(!allowed("https://falsosteampowered.com/"));
    }

    /// Abre a página de verdade, escondida e sem conta, para ver se os cookies são lidos:
    /// cargo test --lib opens_the_real_page -- --ignored --nocapture
    #[test]
    #[ignore]
    fn opens_the_real_page() {
        let mut context = tauri::generate_context!();
        context.config_mut().app.windows.clear();
        context.config_mut().identifier = "com.joaoconsolee.teste".into();
        let app = tauri::Builder::default().any_thread().manage(Renewal::default()).build(context).unwrap();
        let handle = app.handle().clone();
        let worker = thread::spawn(move || {
            let page = hidden(&handle, LOGIN).unwrap();
            let mut names = Vec::new();
            for _ in 0..40 {
                thread::sleep(Duration::from_millis(500));
                // O teste enxerga a página pelo mesmo caminho do login: um cookie.
                let _ = page.eval("if (document.querySelector('input[type=password]')) document.cookie = 'formulario=1;path=/'");
                names = page.cookies_for_url(STORE.parse().unwrap()).unwrap();
                if names.iter().any(|c| c.name() == "formulario") {
                    break;
                }
            }
            let names: Vec<String> = names.iter().map(|c| c.name().to_string()).collect();
            let address = page.url().unwrap();
            let nobody = current(&page).is_none();
            page.destroy().unwrap();
            thread::sleep(Duration::from_millis(500));
            let started = Instant::now();
            let renewed = renew(&handle).is_some();
            let waited = started.elapsed();
            let forgotten = forget(&handle);
            let page = hidden(&handle, "about:blank").unwrap();
            let left = page.cookies_for_url(STORE.parse().unwrap()).unwrap().len();
            page.destroy().unwrap();
            let data = folder(&handle).unwrap();
            handle.exit(0);
            (names, address, nobody, renewed, waited, forgotten, left, data)
        });
        app.run_return(|_, event| {
            // Sem janelas o Tauri encerraria antes da hora.
            if let tauri::RunEvent::ExitRequested { code: None, api, .. } = event {
                api.prevent_exit();
            }
        });
        let (names, address, nobody, renewed, waited, forgotten, left, data) = worker.join().unwrap();
        println!("{address} cookies={names:?} renovou={renewed} em {waited:?} pasta={}", data.display());
        assert!(names.iter().any(|name| name == "formulario"));
        assert!(nobody && !renewed);
        assert_eq!((forgotten, left), (Ok(()), 0));
    }
}
