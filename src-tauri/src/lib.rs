mod achievements;
mod app_update;
mod art;
mod audio;
mod backup;
#[cfg(windows)]
mod bluetooth;
mod connections;
mod drives;
#[cfg(windows)]
mod epic;
#[cfg(windows)]
mod guide;
#[cfg(windows)]
mod overlay;
#[cfg(windows)]
mod processes;
#[cfg(windows)]
mod screenshot;
mod preferences;
mod live;
mod manual;
#[cfg(windows)]
mod mods;
mod owned;
mod session;
mod steam;
#[cfg(windows)]
mod startup;
#[cfg(windows)]
mod steam_pad;
mod steam_web;
#[cfg(windows)]
mod store;
mod updates;
mod video;
#[cfg(windows)]
mod wifi;

use std::collections::HashSet;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;

use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;

/// Protege o jogos.json e lembra quais jogos manuais estão abertos.
#[derive(Default)]
struct Manual {
    file: Mutex<()>,
    running: Mutex<HashSet<String>>,
}

fn games_file(app: &AppHandle) -> Result<PathBuf, String> {
    let folder = app.path().app_data_dir().map_err(|e| e.to_string())?;
    Ok(folder.join("jogos.json"))
}

fn change_games(app: &AppHandle, change: impl FnOnce(&mut Vec<manual::Entry>)) -> Result<(), String> {
    let _guard = app.state::<Manual>().inner().file.lock().map_err(|e| e.to_string())?;
    manual::update(&games_file(app)?, change)
}

/// None quando a Steam não está instalada.
#[tauri::command(async)]
fn list_games(app: AppHandle) -> Option<Vec<steam::Game>> {
    let games = steam::installed_games(&steam::find_root()?);
    // Libera para a interface só os arquivos de capa encontrados.
    for cover in games.iter().filter_map(|g| g.cover.as_ref()) {
        let _ = app.asset_protocol_scope().allow_file(cover);
    }
    Some(games)
}

/// appids ocultos na Steam: não aparecem no launcher, instalados ou não.
#[tauri::command(async)]
fn hidden_games() -> Vec<u32> {
    steam::find_root().map(|root| steam::hidden_games(&root).into_iter().collect()).unwrap_or_default()
}

#[tauri::command]
fn launch_game(app: AppHandle, appid: u32) -> Result<(), String> {
    open_steam(&app, format!("steam://rungameid/{appid}"))
}

#[tauri::command]
fn install_game(app: AppHandle, appid: u32) -> Result<(), String> {
    open_steam(&app, format!("steam://install/{appid}"))
}

/// A própria Steam pede a confirmação antes de apagar.
#[tauri::command]
fn uninstall_game(app: AppHandle, appid: u32) -> Result<(), String> {
    open_steam(&app, format!("steam://uninstall/{appid}"))
}

#[tauri::command]
fn show_downloads(app: AppHandle) -> Result<(), String> {
    open_steam(&app, "steam://open/downloads".into())
}

fn open_steam(app: &AppHandle, url: String) -> Result<(), String> {
    app.opener().open_url(url, None::<&str>).map_err(|error| error.to_string())?;
    #[cfg(windows)]
    steam_pad::start(app.clone(), steam_pad::Target::Steam);
    Ok(())
}

/// (sessão cifrada, lista salva)
fn steam_files(app: &AppHandle) -> Result<(PathBuf, PathBuf), String> {
    let folder = app.path().app_data_dir().map_err(|e| e.to_string())?;
    Ok((folder.join("steam_sessao.bin"), folder.join("steam_biblioteca.json")))
}

#[tauri::command(async)]
fn owned_games(app: AppHandle) -> Result<Vec<owned::Owned>, String> {
    let (session_file, cache) = steam_files(&app)?;
    owned::games(&session_file, &cache, || steam_web::token(&app, &session_file))
}

fn data_folder(app: &AppHandle) -> Result<PathBuf, String> {
    app.path().app_data_dir().map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn sgdb_status(app: AppHandle) -> Result<bool, String> {
    Ok(art::has_key(&data_folder(&app)?))
}

/// Lê a chave da área de transferência: digitar 32 letras com o controle seria penoso.
#[tauri::command(async)]
fn sgdb_paste_key(app: AppHandle) -> Result<(), String> {
    let text = arboard::Clipboard::new()
        .and_then(|mut clipboard| clipboard.get_text())
        .map_err(|_| "Não há texto copiado")?;
    art::save_key(&data_folder(&app)?, &text)
}

#[tauri::command]
fn sgdb_remove_key(app: AppHandle) -> Result<(), String> {
    art::remove_key(&data_folder(&app)?)
}

#[tauri::command(async)]
fn find_cover(app: AppHandle, id: String, appid: Option<u32>, title: String) -> Result<Option<PathBuf>, String> {
    let found = art::cover(&data_folder(&app)?, &id, appid, &title)?;
    if let Some(path) = &found {
        app.asset_protocol_scope().allow_file(path).map_err(|e| e.to_string())?;
    }
    Ok(found)
}

#[tauri::command(async)]
fn find_backgrounds(app: AppHandle, appid: Option<u32>, title: String) -> Result<Vec<art::Art>, String> {
    art::heroes(&data_folder(&app)?, appid, &title)
}

fn allow_image(app: &AppHandle, path: PathBuf) -> Result<PathBuf, String> {
    app.asset_protocol_scope().allow_file(&path).map_err(|e| e.to_string())?;
    Ok(path)
}

#[tauri::command(async)]
fn set_background(app: AppHandle, url: String) -> Result<PathBuf, String> {
    let path = art::set_background(&data_folder(&app)?, &url)?;
    allow_image(&app, path)
}

#[tauri::command(async)]
fn background(app: AppHandle) -> Result<Option<PathBuf>, String> {
    art::background(&data_folder(&app)?).map(|path| allow_image(&app, path)).transpose()
}

#[tauri::command]
fn remove_background(app: AppHandle) -> Result<(), String> {
    art::remove_background(&data_folder(&app)?)
}

#[tauri::command(async)]
fn connections() -> connections::Connections {
    connections::read()
}

#[tauri::command(async)]
fn audio_devices() -> Result<Vec<audio::Device>, String> {
    audio::devices()
}

#[tauri::command(async)]
fn set_audio_device(id: String) -> Result<(), String> {
    audio::select(&id)
}

/// Nome que o Windows dá à tela em que o launcher está ("\\.\DISPLAY1").
fn screen_name(app: &AppHandle) -> Result<String, String> {
    app.get_webview_window("main")
        .and_then(|window| window.current_monitor().ok().flatten())
        .and_then(|monitor| monitor.name().cloned())
        .ok_or_else(|| "Não consegui identificar a tela".into())
}

/// Depois de trocar a resolução, a janela precisa ocupar a tela toda de novo.
fn refit(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        std::thread::sleep(std::time::Duration::from_millis(600));
        let _ = window.set_fullscreen(false);
        let _ = window.set_fullscreen(true);
    }
}

#[tauri::command(async)]
fn video_modes(app: AppHandle) -> Result<video::Modes, String> {
    video::modes(&screen_name(&app)?)
}

/// Vale por alguns segundos; `keep_video_mode` confirma.
#[tauri::command(async)]
fn set_video_mode(app: AppHandle, width: u32, height: u32, rate: u32) -> Result<(), String> {
    let restored = app.clone();
    video::try_mode(screen_name(&app)?, width, height, rate, move || refit(&restored))?;
    refit(&app);
    Ok(())
}

#[tauri::command(async)]
fn keep_video_mode(app: AppHandle) -> Result<(), String> {
    video::keep(&screen_name(&app)?)
}

#[tauri::command(async)]
fn revert_video_mode(app: AppHandle) -> Result<(), String> {
    video::revert(&screen_name(&app)?);
    refit(&app);
    Ok(())
}

#[tauri::command(async)]
fn wifi_scan() -> Result<Vec<wifi::Network>, String> {
    wifi::scan()
}

#[tauri::command(async)]
fn wifi_connect(name: String, password: Option<String>) -> Result<wifi::Outcome, String> {
    wifi::connect(&name, password.as_deref())
}

#[tauri::command(async)]
fn bluetooth_state() -> Result<bluetooth::State, String> {
    bluetooth::state()
}

#[tauri::command(async)]
fn bluetooth_power(on: bool) -> Result<(), String> {
    bluetooth::set_power(on)
}

#[tauri::command(async)]
fn bluetooth_search() -> Result<Vec<bluetooth::Nearby>, String> {
    bluetooth::search()
}

#[tauri::command(async)]
fn bluetooth_pair(id: String) -> Result<(), String> {
    bluetooth::pair(&id)
}

#[tauri::command(async)]
fn bluetooth_disconnect(id: String) -> Result<(), String> {
    bluetooth::disconnect(&id)
}

#[tauri::command(async)]
fn bluetooth_remove(id: String) -> Result<(), String> {
    bluetooth::remove(&id)
}

/// Só as páginas conhecidas; o controle vira mouse nelas.
#[tauri::command]
fn open_windows_settings(app: AppHandle, page: String) -> Result<(), String> {
    let url = match page.as_str() {
        "wifi" => "ms-settings:network-wifi",
        "bluetooth" => "ms-settings:bluetooth",
        "localizacao" => "ms-settings:privacy-location",
        _ => return Err("Página desconhecida".into()),
    };
    app.opener().open_url(url, None::<&str>).map_err(|error| error.to_string())?;
    #[cfg(windows)]
    steam_pad::start(app.clone(), steam_pad::Target::Windows);
    Ok(())
}

#[derive(serde::Serialize)]
struct Playing {
    title: String,
    seconds: u64,
}

#[tauri::command]
fn overlay_info(state: State<overlay::Overlay>) -> Result<Option<Playing>, String> {
    let session = state.session.lock().map_err(|e| e.to_string())?;
    Ok(session.as_ref().map(|s| Playing { title: s.title.clone(), seconds: s.started.elapsed().as_secs() }))
}

#[tauri::command(async)]
fn desktop_mode(app: AppHandle) -> Result<(), String> {
    overlay::enter_desktop(&app)
}

/// Abre o Vortex e deixa o controle como mouse, com teclado no RB.
#[tauri::command(async)]
fn mods_open(app: AppHandle) -> Result<(), String> {
    let program = mods::program().ok_or("O Vortex não está instalado")?;
    Command::new(&program).spawn().map_err(|e| format!("Não consegui abrir o Vortex: {e}"))?;
    overlay::enter_desktop(&app)
}

#[tauri::command(async)]
fn overlay_close(app: AppHandle) {
    overlay::hide(&app, true);
}

#[tauri::command(async)]
fn overlay_quit_game(app: AppHandle) -> Result<(), String> {
    overlay::quit_game(&app)
}

/// Esconde a sobreposição para ela não sair na foto, e volta com o aviso.
#[tauri::command(async)]
fn overlay_screenshot(app: AppHandle, state: State<overlay::Overlay>, stamp: String) -> Result<PathBuf, String> {
    let title = state.session.lock().map_err(|e| e.to_string())?.as_ref().map(|s| s.title.clone());
    let area = overlay::monitor_of(overlay::previous(&app)).ok_or("Não achei a tela")?;
    let folder = app.path().picture_dir().map_err(|e| e.to_string())?.join("GhostLauncher");
    overlay::hide(&app, true);
    std::thread::sleep(std::time::Duration::from_millis(400));
    let saved = screenshot::save(&folder, title.as_deref().unwrap_or("Captura"), &stamp, area);
    overlay::show(&app);
    saved
}

#[tauri::command]
fn shutdown_pc() -> Result<(), String> {
    Command::new("shutdown.exe").args(["/s", "/t", "0"]).spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[derive(serde::Serialize)]
struct GuideState {
    enabled: bool,
    steam_off: bool,
    steam_running: bool,
}

#[tauri::command(async)]
fn guide_state(app: AppHandle) -> Result<GuideState, String> {
    Ok(GuideState {
        enabled: guide::load(&data_folder(&app)?).enabled,
        steam_off: guide::steam_overlay_off(),
        steam_running: processes::is_running("steam.exe"),
    })
}

#[tauri::command(async)]
fn set_guide_enabled(app: AppHandle, enabled: bool) -> Result<(), String> {
    let folder = data_folder(&app)?;
    let options = guide::Options { enabled, ..guide::load(&folder) };
    guide::save(&folder, options)?;
    guide::apply_game_bar(&folder, options)
}

/// Com a Steam aberta, ela é fechada e aberta de novo.
#[tauri::command(async)]
fn set_steam_overlay(app: AppHandle, state: State<overlay::Overlay>, off: bool) -> Result<(), String> {
    if state.session.lock().map_err(|e| e.to_string())?.is_some() {
        return Err("Feche o jogo antes de mudar isso".into());
    }
    let folder = data_folder(&app)?;
    guide::save(&folder, guide::Options { steam_off: off, ..guide::load(&folder) })?;
    guide::set_steam_overlay(off)
}

#[derive(serde::Serialize)]
struct Startup {
    /// Falso na versão de desenvolvimento.
    available: bool,
    enabled: bool,
}

#[tauri::command]
fn startup_state(app: AppHandle) -> Result<Startup, String> {
    Ok(Startup { available: startup::AVAILABLE, enabled: startup::enabled(&data_folder(&app)?) })
}

#[tauri::command]
fn set_startup(app: AppHandle, enabled: bool) -> Result<(), String> {
    startup::set(&data_folder(&app)?, enabled)
}

#[tauri::command(async)]
fn epic_games(app: AppHandle) -> Result<Vec<epic::Game>, String> {
    Ok(epic::games(&app, &data_folder(&app)?))
}

#[tauri::command(async)]
fn epic_account(app: AppHandle) -> Result<Option<String>, String> {
    Ok(epic::account(&data_folder(&app)?).map(|a| a.name))
}

/// Só responde quando a pessoa entra (nome da conta) ou desiste (None).
#[tauri::command(async)]
fn epic_login(app: AppHandle) -> Result<Option<String>, String> {
    epic::login(&app, &data_folder(&app)?)
}

#[tauri::command]
fn epic_login_cancel(app: AppHandle) {
    epic::cancel(&app);
}

#[tauri::command(async)]
fn epic_logout(app: AppHandle) -> Result<(), String> {
    epic::logout(&app, &data_folder(&app)?)
}

/// Sem o programa da Epic os endereços dela não abrem nada.
fn open_epic(app: &AppHandle, link: String) -> Result<(), String> {
    winreg::RegKey::predef(winreg::enums::HKEY_CLASSES_ROOT)
        .open_subkey("com.epicgames.launcher")
        .map_err(|_| "Instale o Epic Games Launcher neste PC")?;
    app.opener().open_url(link, None::<&str>).map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn epic_launch(app: AppHandle, id: String) -> Result<(), String> {
    let link = epic::link(&data_folder(&app)?, &id, "launch")?;
    open_epic(&app, link)
}

#[tauri::command(async)]
fn epic_install(app: AppHandle, id: String) -> Result<(), String> {
    let link = epic::link(&data_folder(&app)?, &id, "install")?;
    open_epic(&app, link)?;
    steam_pad::start(app.clone(), steam_pad::Target::EpicApp);
    Ok(())
}

/// No launcher novo a Epic desinstala por um endereço; no antigo, só dá para abrir o programa.
#[tauri::command(async)]
fn epic_uninstall(app: AppHandle, id: String) -> Result<(), String> {
    let link = if epic::has_uninstaller(&id) {
        epic::link(&data_folder(&app)?, &id, "uninstall")?
    } else {
        "com.epicgames.launcher://".into()
    };
    open_epic(&app, link)?;
    steam_pad::start(app.clone(), steam_pad::Target::EpicApp);
    Ok(())
}

/// A instalação em andamento.
#[derive(Default)]
struct Installing(#[cfg(windows)] Mutex<Option<updates::Running>>);

/// Fora do AppData: o processo de administrador precisa gravar onde o launcher consegue ler.
fn update_status_file(app: &AppHandle) -> Result<PathBuf, String> {
    let home = app.path().home_dir().map_err(|e| e.to_string())?;
    Ok(home.join(".joaoconsolee").join("atualizacao.json"))
}

#[tauri::command(async)]
fn check_updates() -> Result<updates::Found, String> {
    updates::search()
}

/// O Windows pede a permissão de administrador antes de começar.
#[cfg(windows)]
#[tauri::command(async)]
fn install_updates(app: AppHandle, state: State<Installing>, ids: Vec<String>) -> Result<(), String> {
    let mut running = state.0.lock().map_err(|e| e.to_string())?;
    if running.as_ref().is_some_and(updates::Running::alive) {
        return Err("Já há uma instalação em andamento".into());
    }
    *running = Some(updates::install(&ids, &update_status_file(&app)?)?);
    Ok(())
}

#[cfg(windows)]
#[tauri::command]
fn update_status(app: AppHandle, state: State<Installing>) -> Result<updates::Status, String> {
    let running = state.0.lock().map_err(|e| e.to_string())?;
    let alive = running.as_ref().is_some_and(updates::Running::alive);
    Ok(updates::status(&update_status_file(&app)?, alive))
}

#[tauri::command]
fn reboot_pc() -> Result<(), String> {
    updates::reboot()
}

/// A tela do próprio Windows, para o que o launcher não cobre.
#[tauri::command]
fn open_windows_update(app: AppHandle) -> Result<(), String> {
    app.opener()
        .open_url("ms-settings:windowsupdate", None::<&str>)
        .map_err(|error| error.to_string())?;
    #[cfg(windows)]
    steam_pad::start(app.clone(), steam_pad::Target::Windows);
    Ok(())
}

/// None quando ninguém entrou na conta.
#[tauri::command(async)]
fn game_achievements(app: AppHandle, appid: u32) -> Result<Option<achievements::Achievements>, String> {
    let (session_file, _) = steam_files(&app)?;
    let Some(account) = session::load(&session_file)? else {
        return Ok(None);
    };
    let saved = data_folder(&app)?.join("conquistas").join(format!("{appid}.json"));
    achievements::cached(&saved, || {
        achievements::of_game(&steam_web::token(&app, &session_file)?, &account.steam_id, appid)
    })
    .map(Some)
}

#[tauri::command]
fn load_preferences(app: AppHandle) -> Result<Option<serde_json::Value>, String> {
    preferences::load(&data_folder(&app)?)
}

#[tauri::command]
fn save_preferences(app: AppHandle, value: serde_json::Value) -> Result<(), String> {
    preferences::save(&data_folder(&app)?, &value)
}

#[tauri::command(async)]
fn list_drives() -> Vec<drives::Drive> {
    drives::list()
}

#[tauri::command(async)]
fn backup_has_secrets(app: AppHandle) -> Result<bool, String> {
    Ok(backup::has_secrets(&data_folder(&app)?))
}

/// `drive` é a raiz escolhida; no disco do Windows o arquivo vai para Downloads.
#[tauri::command(async)]
fn export_data(
    app: AppHandle,
    drive: PathBuf,
    stamp: String,
    password: Option<String>,
) -> Result<PathBuf, String> {
    let chosen = drives::list().into_iter().find(|d| d.root == drive).ok_or("Esse armazenamento sumiu")?;
    let destination = if chosen.system {
        app.path().download_dir().map_err(|e| e.to_string())?
    } else {
        chosen.root
    };
    backup::export(&data_folder(&app)?, &destination, &stamp, password.as_deref()).map_err(|error| {
        if chosen.kind == "DVD" {
            format!("Não consegui gravar no DVD ({error}). Ele precisa estar formatado para usar como um pendrive")
        } else {
            format!("Não consegui exportar: {error}")
        }
    })
}

#[derive(serde::Serialize)]
struct BackupFile {
    path: PathBuf,
    name: String,
    place: String,
}

/// Procura backups na raiz de cada armazenamento e na pasta Downloads.
#[tauri::command(async)]
fn find_backups(app: AppHandle) -> Vec<BackupFile> {
    let downloads = app.path().download_dir().ok().map(|path| (path, "Downloads".to_string()));
    let roots = drives::list().into_iter().map(|d| {
        let place = format!("{} {}", d.kind, d.root.display());
        (d.root, place)
    });
    let mut found = Vec::new();
    for (folder, place) in downloads.into_iter().chain(roots) {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e.eq_ignore_ascii_case(backup::EXTENSION)) {
                let name = entry.file_name().to_string_lossy().into_owned();
                found.push(BackupFile { path, name, place: place.clone() });
            }
        }
    }
    // O nome tem a data: os mais novos primeiro.
    found.sort_by(|a, b| b.name.cmp(&a.name));
    found
}

#[tauri::command(async)]
fn backup_needs_password(path: PathBuf) -> Result<bool, String> {
    backup::needs_password(&path)
}

#[tauri::command(async)]
fn import_data(app: AppHandle, path: PathBuf, password: Option<String>) -> Result<(), String> {
    let _guard = app.state::<Manual>().inner().file.lock().map_err(|e| e.to_string())?;
    backup::import(&data_folder(&app)?, &path, password.as_deref())
}

/// Vazio quando ninguém entrou na conta.
#[tauri::command(async)]
fn download_progress(app: AppHandle) -> Result<Vec<live::Progress>, String> {
    let (session_file, _) = steam_files(&app)?;
    if session::load(&session_file)?.is_none() {
        return Ok(Vec::new());
    }
    live::progress(&steam_web::token(&app, &session_file)?)
}

/// Abre a página da Steam e só responde quando a pessoa entra (nome da conta) ou desiste (None).
#[tauri::command(async)]
fn steam_login(app: AppHandle) -> Result<Option<String>, String> {
    let Some(account) = steam_web::login(&app)? else {
        return Ok(None);
    };
    let (session_file, cache) = steam_files(&app)?;
    session::save(&session_file, &account)?;
    // A lista salva podia ser de outra conta.
    let _ = std::fs::remove_file(cache);
    Ok(Some(account.account))
}

#[tauri::command(async)]
fn store_open(app: AppHandle, id: String) -> Result<(), String> {
    store::open(&app, &id)
}

#[tauri::command(async)]
fn store_close(app: AppHandle) -> Result<(), String> {
    store::close(&app);
    // O que foi comprado aparece já, sem esperar a lista salva envelhecer.
    let (_, cache) = steam_files(&app)?;
    if let Ok(file) = std::fs::File::options().write(true).open(cache) {
        let _ = file.set_modified(std::time::UNIX_EPOCH);
    }
    Ok(())
}

#[tauri::command(async)]
fn store_type(app: AppHandle, text: String) -> Result<(), String> {
    store::type_text(&app, &text)
}

#[tauri::command(async)]
fn store_press(app: AppHandle, key: String) -> Result<(), String> {
    store::press(&app, &key)
}

#[tauri::command(async)]
fn store_keyboard_close(app: AppHandle) {
    store::hide_keyboard(&app);
}

#[tauri::command(async)]
fn steam_login_cancel(app: AppHandle) {
    steam_web::cancel(&app);
}

#[tauri::command(async)]
fn steam_account(app: AppHandle) -> Result<Option<String>, String> {
    Ok(session::load(&steam_files(&app)?.0)?.map(|s| s.account))
}

#[tauri::command(async)]
fn steam_logout(app: AppHandle) -> Result<(), String> {
    let (session_file, cache) = steam_files(&app)?;
    let _ = std::fs::remove_file(cache);
    match std::fs::remove_file(session_file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
        _ => {}
    }
    steam_web::forget(&app)
}

#[tauri::command]
fn manual_games(app: AppHandle, state: State<Manual>) -> Result<Vec<manual::Entry>, String> {
    let _guard = state.file.lock().map_err(|e| e.to_string())?;
    manual::load(&games_file(&app)?)
}

#[tauri::command(async)]
fn browse(app: AppHandle, path: Option<PathBuf>) -> Result<manual::Listing, String> {
    manual::browse(path, app.path().home_dir().ok())
}

#[tauri::command]
fn add_game(app: AppHandle, state: State<Manual>, path: PathBuf) -> Result<String, String> {
    let _guard = state.file.lock().map_err(|e| e.to_string())?;
    manual::add(&games_file(&app)?, &path)
}

/// Tira da estante; o jogo continua no disco.
#[tauri::command]
fn remove_game(app: AppHandle, id: String) -> Result<(), String> {
    change_games(&app, |list| list.retain(|e| e.id != id))
}

/// Recebe o id, não um caminho: só abre o que foi adicionado à estante.
#[tauri::command]
fn launch_manual(app: AppHandle, state: State<Manual>, id: String) -> Result<(), String> {
    let entry = {
        let _guard = state.file.lock().map_err(|e| e.to_string())?;
        manual::load(&games_file(&app)?)?
            .into_iter()
            .find(|e| e.id == id)
            .ok_or("Jogo não encontrado")?
    };
    let mut running = state.running.lock().map_err(|e| e.to_string())?;
    if running.contains(&id) {
        return Err("O jogo já está aberto".into());
    }

    let mut command = Command::new(&entry.path);
    // Muitos jogos só acham os próprios arquivos rodando da pasta deles.
    if let Some(folder) = entry.path.parent() {
        command.current_dir(folder);
    }
    let child = match command.spawn() {
        Ok(child) => Some(child),
        // 740: o jogo pede administrador; o Windows mostra o pedido (sem contar o tempo).
        Err(e) if e.raw_os_error() == Some(740) => {
            app.opener()
                .open_path(entry.path.to_string_lossy(), None::<&str>)
                .map_err(|e| e.to_string())?;
            None
        }
        Err(e) => return Err(e.to_string()),
    };

    let started = manual::now();
    change_games(&app, |list| {
        if let Some(e) = list.iter_mut().find(|e| e.id == id) {
            e.last_played = Some(started);
        }
    })?;

    if let Some(mut child) = child {
        running.insert(id.clone());
        let app = app.clone();
        std::thread::spawn(move || {
            let _ = child.wait();
            let played = manual::now().saturating_sub(started);
            let _ = change_games(&app, |list| {
                if let Some(e) = list.iter_mut().find(|e| e.id == id) {
                    e.seconds += played;
                }
            });
            if let Ok(mut running) = app.state::<Manual>().running.lock() {
                running.remove(&id);
            }
            let _ = app.emit("library-changed", ());
        });
    }
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    // Só na versão final: abrir o programa de novo traz o que já está rodando.
    #[cfg(not(debug_assertions))]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| overlay::focus_launcher(app)));
    builder
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(overlay::Overlay::default())
        .setup(|app| {
            overlay::create(app.handle())?;
            if let Ok(folder) = data_folder(app.handle()) {
                let _ = guide::apply_game_bar(&folder, guide::load(&folder));
                let _ = startup::apply(&folder);
            }
            overlay::watch(app.handle().clone());
            Ok(())
        })
        // A sobreposição fica escondida: sem isto o programa continuaria rodando.
        .on_window_event(|window, event| {
            if window.label() == "main" && matches!(event, tauri::WindowEvent::Destroyed) {
                window.app_handle().exit(0);
            }
        })
        .manage(Manual::default())
        .manage(steam_web::Renewal::default())
        .manage(Installing::default())
        .invoke_handler(tauri::generate_handler![
            list_games,
            hidden_games,
            launch_game,
            install_game,
            uninstall_game,
            show_downloads,
            download_progress,
            game_achievements,
            connections,
            audio_devices,
            set_audio_device,
            video_modes,
            set_video_mode,
            keep_video_mode,
            revert_video_mode,
            open_windows_update,
            startup_state,
            epic_games,
            epic_account,
            epic_login,
            epic_login_cancel,
            epic_logout,
            epic_launch,
            epic_install,
            epic_uninstall,
            desktop_mode,
            mods_open,
            mods::mods_state,
            mods::mods_install,
            app_update::app_update_check,
            app_update::app_update_install,
            set_startup,
            overlay_info,
            overlay_close,
            overlay_quit_game,
            overlay_screenshot,
            shutdown_pc,
            guide_state,
            set_guide_enabled,
            set_steam_overlay,
            open_windows_settings,
            wifi_scan,
            wifi_connect,
            bluetooth_state,
            bluetooth_power,
            bluetooth_search,
            bluetooth_pair,
            bluetooth_disconnect,
            bluetooth_remove,
            check_updates,
            install_updates,
            update_status,
            reboot_pc,
            load_preferences,
            save_preferences,
            list_drives,
            backup_has_secrets,
            export_data,
            find_backups,
            backup_needs_password,
            import_data,
            sgdb_status,
            sgdb_paste_key,
            sgdb_remove_key,
            find_cover,
            find_backgrounds,
            set_background,
            background,
            remove_background,
            owned_games,
            steam_login,
            store_open,
            store_close,
            store_type,
            store_press,
            store_keyboard_close,
            steam_login_cancel,
            steam_account,
            steam_logout,
            manual_games,
            browse,
            add_game,
            remove_game,
            launch_manual
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
