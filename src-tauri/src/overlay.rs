//! A sobreposição do botão Guia: uma janela por cima do jogo, sem injetar nada nele.
//! O controle é lido aqui, porque o jogo pode continuar com o foco do Windows.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindowBuilder};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows_sys::Win32::UI::Input::XboxController::XINPUT_STATE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{KEYEVENTF_KEYUP, VK_MENU, keybd_event};
use windows_sys::Win32::UI::Shell::{QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetWindowThreadProcessId, HWND_TOPMOST, SW_HIDE,
    SW_MINIMIZE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetForegroundWindow, SetWindowPos,
    ShowWindow,
};
use winreg::RegKey;
use winreg::enums::HKEY_CURRENT_USER;

use crate::processes::{self, Game};
use crate::{Manual, epic, games_file, guide, manual, startup, steam};

const LABEL: &str = "overlay";
const GUIDE: u16 = 0x0400;
const UP: u16 = 0x0001;
const DOWN: u16 = 0x0002;
const A: u16 = 0x1000;
const B: u16 = 0x2000;
const STICK: i16 = 16000;

#[derive(Clone)]
pub struct Session {
    id: String,
    pub title: String,
    pub started: Instant,
    pub game: Game,
}

#[derive(Default)]
pub struct Overlay {
    pub session: Mutex<Option<Session>>,
    /// A janela que estava na frente (o jogo).
    previous: Mutex<isize>,
    visible: AtomicBool,
}

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html".into()))
        .title("Sobreposição")
        .visible(false)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .build()?;
    Ok(())
}

/// XInputGetStateEx (ordinal 100, não documentada): a única que informa o botão Guia.
type ReadPad = unsafe extern "system" fn(u32, *mut XINPUT_STATE) -> u32;

fn load_reader() -> Option<ReadPad> {
    let name: Vec<u16> = "xinput1_4.dll".encode_utf16().chain([0]).collect();
    // SAFETY: o nome termina em zero; o ordinal 100 tem a assinatura de XInputGetState.
    unsafe {
        let library = LoadLibraryW(name.as_ptr());
        if library.is_null() {
            return None;
        }
        let found = GetProcAddress(library, 100 as *const u8)?;
        Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, ReadPad>(found))
    }
}

/// Os botões de todos os controles; o analógico esquerdo vale como cima e baixo.
fn buttons(read: ReadPad) -> u16 {
    let mut all = 0;
    for user in 0..4 {
        // SAFETY: XINPUT_STATE é só dados, preenchidos pelo Windows.
        let mut state: XINPUT_STATE = unsafe { std::mem::zeroed() };
        if unsafe { read(user, &mut state) } != 0 {
            continue;
        }
        all |= state.Gamepad.wButtons;
        if state.Gamepad.sThumbLY > STICK {
            all |= UP;
        }
        if state.Gamepad.sThumbLY < -STICK {
            all |= DOWN;
        }
    }
    all
}

fn steam_appid() -> u32 {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Valve\Steam")
        .and_then(|key| key.get_value("RunningAppID"))
        .unwrap_or(0)
}

/// Um jogo da Epic com algum programa rodando de dentro da pasta dele.
fn epic_game() -> Option<(String, String, Game)> {
    let installed = epic::installed();
    if installed.is_empty() {
        return None;
    }
    let running = processes::list();
    let game = installed.into_iter().find(|game| running.iter().any(|p| p.path.starts_with(&game.folder)))?;
    Some((format!("epic:{}", game.app), game.title, Game::Folder(game.folder)))
}

/// O jogo aberto agora: o da Steam, o da Epic ou um adicionado à mão.
fn current_game(app: &AppHandle, before: Option<&Session>) -> Option<Session> {
    let new = |id: String, title: String, game: Game| Some(Session { id, title, started: Instant::now(), game });
    let same = |id: &str| before.filter(|s| s.id == id).cloned();

    let appid = steam_appid();
    if appid != 0 {
        let id = format!("steam-{appid}");
        return same(&id).or_else(|| match steam::find_root().and_then(|root| steam::install_folder(&root, appid)) {
            Some((title, folder)) => new(id, title, Game::Folder(folder)),
            None => new(id, "Jogo da Steam".into(), Game::Unknown),
        });
    }
    if let Some(found) = epic_game() {
        let (id, title, game) = found;
        return same(&id).or_else(|| new(id, title, game));
    }
    let id = app.state::<Manual>().running.lock().ok()?.iter().next().cloned()?;
    same(&id).or_else(|| {
        let entry = manual::load(&games_file(app).ok()?).ok()?.into_iter().find(|e| e.id == id)?;
        new(id.clone(), entry.title, Game::Program(entry.path))
    })
}

/// A janela do jogo, ou a que estiver na frente quando a sobreposição abriu.
pub fn previous(app: &AppHandle) -> HWND {
    app.state::<Overlay>().previous.lock().map(|p| *p as HWND).unwrap_or(std::ptr::null_mut())
}

/// Posição e tamanho do monitor onde está a janela.
pub fn monitor_of(window: HWND) -> Option<(i32, i32, i32, i32)> {
    // SAFETY: a estrutura recebe o tamanho antes da chamada.
    unsafe {
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut info) == 0 {
            return None;
        }
        let area = info.rcMonitor;
        Some((area.left, area.top, area.right - area.left, area.bottom - area.top))
    }
}

/// O Windows não deixa um programa em segundo plano pegar o foco; unir as filas de entrada resolve.
fn take_focus(window: HWND) {
    // SAFETY: identificadores inválidos só fazem as chamadas falharem.
    unsafe {
        let front = GetWindowThreadProcessId(GetForegroundWindow(), std::ptr::null_mut());
        let own = GetCurrentThreadId();
        let attached = front != 0 && front != own && AttachThreadInput(own, front, 1) != 0;
        SetForegroundWindow(window);
        if attached {
            AttachThreadInput(own, front, 0);
        }
    }
}

/// Traz a janela do launcher para a frente.
pub fn focus_launcher(app: &AppHandle) {
    let Some(main) = app.get_webview_window("main") else { return };
    let _ = main.unminimize();
    let _ = main.show();
    tap_alt();
    let _ = main.set_focus();
    if let Ok(handle) = main.hwnd() {
        take_focus(handle.0 as HWND);
    }
}

/// Nada na frente, ou só a área de trabalho.
fn nothing_in_front(window: HWND) -> bool {
    if window.is_null() {
        return true;
    }
    let mut name = [0u16; 32];
    // SAFETY: o tamanho do buffer é informado.
    let length = unsafe { GetClassNameW(window, name.as_mut_ptr(), name.len() as i32) };
    matches!(String::from_utf16_lossy(&name[..length.max(0) as usize]).as_str(), "Progman" | "WorkerW")
}

/// Ao iniciar com o Windows, outros programas abrem por cima: insiste por este tempo.
const STARTUP: Duration = Duration::from_secs(45);
/// Segundos na área de trabalho antes de o launcher voltar.
const IDLE: u32 = 3;

/// Minimiza o launcher (e o jogo, se veio da sobreposição) e deixa o controle como mouse.
pub fn enter_desktop(app: &AppHandle) -> Result<(), String> {
    let main = app.get_webview_window("main").ok_or("A janela do launcher sumiu")?;
    let from_game = app.state::<Overlay>().visible.load(Ordering::SeqCst);
    let game = previous(app);
    crate::store::prepare_keyboard(app).map_err(|e| e.to_string())?;
    // Antes de minimizar: assim o launcher não puxa o foco de volta ao ver a área de trabalho.
    crate::steam_pad::start_desktop(app.clone());
    if from_game {
        hide(app, false);
        // SAFETY: um identificador que já fechou só faz a chamada falhar.
        unsafe { ShowWindow(game, SW_MINIMIZE) };
    }
    main.minimize().map_err(|e| e.to_string())
}

/// Tela cheia exclusiva: o jogo se minimiza se perder o foco.
fn exclusive_fullscreen() -> bool {
    let mut state = 0;
    // SAFETY: `state` é válido para escrita.
    unsafe { SHQueryUserNotificationState(&mut state) == 0 && state == QUNS_RUNNING_D3D_FULL_SCREEN }
}

/// O Windows só deixa trocar o foco depois de uma entrada do usuário, e o controle não conta.
/// Um toque em Alt conta.
fn tap_alt() {
    // SAFETY: apertar e soltar uma tecla, sem ponteiros.
    unsafe {
        keybd_event(VK_MENU as u8, 0, 0, 0);
        keybd_event(VK_MENU as u8, 0, KEYEVENTF_KEYUP, 0);
    }
}

/// Espera soltar A, B e Guia (no máximo 1 s), para o jogo não receber o botão que fechou o painel.
fn wait_release() {
    let Some(read) = load_reader() else { return };
    let asked = Instant::now();
    while buttons(read) & (A | B | GUIDE) != 0 && asked.elapsed() < Duration::from_secs(1) {
        std::thread::sleep(Duration::from_millis(15));
    }
}

pub fn show(app: &AppHandle) {
    let (Some(window), state) = (app.get_webview_window(LABEL), app.state::<Overlay>()) else {
        return;
    };
    // SAFETY: sem argumentos.
    let front = unsafe { GetForegroundWindow() };
    let own = window.hwnd().is_ok_and(|h| h.0 as HWND == front);
    if !own {
        if let Ok(mut previous) = state.previous.lock() {
            *previous = front as isize;
        }
    }
    if let Some((x, y, width, height)) = monitor_of(previous(app)) {
        let _ = window.set_position(PhysicalPosition::new(x, y));
        let _ = window.set_size(PhysicalSize::new(width as u32, height as u32));
    }
    state.visible.store(true, Ordering::SeqCst);
    let _ = window.emit_to(LABEL, "overlay-shown", ());
    // Com o foco aqui, o jogo para de receber o controle. Em tela cheia exclusiva não dá.
    let take = !exclusive_fullscreen();
    let _ = window.set_focusable(take);
    let Ok(handle) = window.hwnd() else { return };
    let handle = handle.0 as HWND;
    // Mostrada por fora do Tauri, para não ativar a janela (e escondida do mesmo jeito).
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
    // SAFETY: um identificador que já fechou só faz a chamada falhar.
    unsafe { SetWindowPos(handle, HWND_TOPMOST, 0, 0, 0, 0, flags) };
    if take {
        tap_alt();
        let _ = window.set_focus();
        take_focus(handle);
    }
}

/// `back` devolve o foco ao jogo.
pub fn hide(app: &AppHandle, back: bool) {
    app.state::<Overlay>().visible.store(false, Ordering::SeqCst);
    if let Some(handle) = app.get_webview_window(LABEL).and_then(|window| window.hwnd().ok()) {
        // SAFETY: um identificador que já fechou só faz a chamada falhar.
        unsafe { ShowWindow(handle.0 as HWND, SW_HIDE) };
    }
    if back {
        wait_release();
        // SAFETY: um identificador que já fechou só faz a chamada falhar.
        unsafe { SetForegroundWindow(previous(app)) };
    }
}

/// Vigia o botão Guia e o jogo aberto enquanto o launcher estiver rodando.
pub fn watch(app: AppHandle) {
    std::thread::spawn(move || {
        let Some(read) = load_reader() else { return };
        let folder = app.path().app_data_dir().ok();
        let mut before = buttons(read);
        let mut checked: Option<Instant> = None;
        let mut steam_checked: Option<Instant> = None;
        let started = Instant::now();
        let at_startup = std::env::args().any(|a| a == startup::ARGUMENT);
        let mut idle = 0;
        loop {
            std::thread::sleep(Duration::from_millis(30));
            let state = app.state::<Overlay>();
            let due = |last: Option<Instant>, every: u64| last.is_none_or(|t| t.elapsed() >= Duration::from_secs(every));

            if due(checked, 1) {
                checked = Some(Instant::now());
                let old = state.session.lock().ok().and_then(|s| s.clone());
                let now = current_game(&app, old.as_ref());
                let closed = old.is_some() && now.is_none();
                if let Ok(mut session) = state.session.lock() {
                    *session = now;
                }
                if closed && state.visible.load(Ordering::SeqCst) {
                    hide(&app, false);
                }

                // Mantém o launcher em foco sem passar por cima do que foi aberto de propósito.
                let playing = state.session.lock().is_ok_and(|s| s.is_some());
                // SAFETY: sem argumentos.
                let front = unsafe { GetForegroundWindow() };
                let mut owner = 0;
                // SAFETY: aceita qualquer identificador, inclusive nulo.
                unsafe { GetWindowThreadProcessId(front, &mut owner) };
                idle = if !playing && nothing_in_front(front) { idle + 1 } else { 0 };
                let starting = at_startup && !playing && started.elapsed() < STARTUP && owner != std::process::id();
                if !crate::steam_pad::desktop_active() && (closed || starting || idle >= IDLE) {
                    focus_launcher(&app);
                }
            }
            // A Steam só aceita a mudança fechada: aplica quando der.
            if due(steam_checked, 10) {
                steam_checked = Some(Instant::now());
                let options = folder.as_deref().map(guide::load).unwrap_or_default();
                if options.enabled && options.steam_off && !guide::steam_overlay_off() {
                    let _ = guide::write_steam_overlay(true);
                }
            }

            let now = buttons(read);
            let pressed = now & !before;
            before = now;
            let visible = state.visible.load(Ordering::SeqCst);
            if pressed & GUIDE != 0 {
                let playing = state.session.lock().is_ok_and(|s| s.is_some());
                let enabled = folder.as_deref().map(guide::load).unwrap_or_default().enabled;
                if visible {
                    hide(&app, true);
                } else if playing && enabled {
                    show(&app);
                }
            } else if visible {
                for (button, action) in [(UP, "up"), (DOWN, "down"), (A, "confirm"), (B, "back")] {
                    if pressed & button != 0 {
                        let _ = app.emit_to(LABEL, "overlay-input", action);
                    }
                }
            }
        }
    });
}

/// Encerra o jogo da sessão e volta para o launcher.
pub fn quit_game(app: &AppHandle) -> Result<(), String> {
    let session = app.state::<Overlay>().session.lock().map_err(|e| e.to_string())?.clone();
    let session = session.ok_or("Nenhum jogo aberto")?;
    processes::close(&session.game)?;
    hide(app, false);
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.set_focus();
        if let Ok(handle) = main.hwnd() {
            take_focus(handle.0 as HWND);
        }
    }
    Ok(())
}
