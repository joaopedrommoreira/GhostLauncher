//! As janelas da Steam (instalar, avisos) e o navegador não aceitam controle. Enquanto
//! a janela pedida estiver na frente, o controle vira mouse.
//! Só controles XInput (Xbox e compatíveis).

use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager};
use windows_sys::Win32::Foundation::{CloseHandle, HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromPoint};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSEINPUT,
    SendInput, VK_BACK, VK_C, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_MENU, VK_RETURN, VK_RIGHT, VK_TAB,
    VK_UP,
};
use windows_sys::Win32::UI::Input::XboxController::{
    XINPUT_GAMEPAD_A, XINPUT_GAMEPAD_B, XINPUT_GAMEPAD_DPAD_DOWN, XINPUT_GAMEPAD_DPAD_LEFT,
    XINPUT_GAMEPAD_DPAD_RIGHT, XINPUT_GAMEPAD_DPAD_UP, XINPUT_GAMEPAD_LEFT_SHOULDER,
    XINPUT_GAMEPAD_RIGHT_SHOULDER, XINPUT_GAMEPAD_START, XINPUT_GAMEPAD_X,
    XINPUT_GAMEPAD_Y, XINPUT_STATE, XInputGetState,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, IsIconic, GetForegroundWindow, GetSystemMetrics, GetWindowRect, GetWindowThreadProcessId, PostMessageW,
    SM_CXSCREEN, SM_CYSCREEN, SetCursorPos, WM_CLOSE,
};

const TICK: Duration = Duration::from_millis(16);
const DEADZONE: f32 = 8000.0;
const STICK_SPEED: f32 = 18.0;
const DPAD_SPEED: f32 = 5.0;
/// Inclinação que conta como direção no teclado, e o ritmo de quem segura (como no launcher).
const KEY_STICK: f32 = 16000.0;
const FIRST_REPEAT: Duration = Duration::from_millis(400);
const NEXT_REPEAT: Duration = Duration::from_millis(120);
/// Rolagem por instante com o analógico direito no fim; 120 = um dente da roda do mouse.
const SCROLL_SPEED: f32 = 24.0;

/// Em quais janelas o controle vira mouse.
#[derive(Clone, Copy, PartialEq)]
pub enum Target {
    /// B cancela (Esc).
    Steam,
    /// As Configurações do Windows: B é o botão direito, X dá dois cliques e Y copia.
    Windows,
    /// A janela de login do launcher (HWND), com a página da Steam. B desiste.
    Login(isize),
    /// A janela de uma loja (HWND). Como no navegador, e também LB volta a página e RB abre o teclado.
    Store(isize),
    /// A janela de login da Epic (HWND): mouse e teclado, como numa loja. Start desiste.
    Epic(isize),
    /// O Epic Games Launcher: B cancela (Esc), como na Steam.
    EpicApp,
}

impl Target {
    fn matches(self, path: &str) -> bool {
        let name = path.rsplit('\\').next().unwrap_or_default();
        let is = |known: &str| name.eq_ignore_ascii_case(known);
        match self {
            Target::Steam => is("steam.exe") || is("steamwebhelper.exe"),
            // A janela do app Configurações pertence ao ApplicationFrameHost.
            Target::Windows => is("SystemSettings.exe") || is("ApplicationFrameHost.exe"),
            // Reconhecida pela janela, não pelo programa.
            Target::Login(_) => false,
            // As janelinhas que a loja abre (PayPal, login) pertencem ao WebView2.
            Target::Store(_) => is("msedgewebview2.exe"),
            Target::Epic(_) => false,
            Target::EpicApp => is("EpicGamesLauncher.exe"),
        }
    }

    /// Quanto tempo o modo dura sem ninguém encerrar.
    fn limit(self) -> Duration {
        Duration::from_secs(60 * match self {
            Target::Steam | Target::EpicApp => 5,
            // Acaba quando a loja fecha.
            Target::Store(_) => 24 * 60,
            _ => 20,
        })
    }
}

/// Só a chamada mais recente continua rodando.
static CURRENT: AtomicU64 = AtomicU64::new(0);

#[derive(Default, Clone, Copy)]
struct Pad {
    buttons: u16,
    x: f32,
    y: f32,
    /// Analógico direito, na vertical.
    scroll: f32,
}

/// Botões de um controle simulado, para testar o caminho inteiro sem controle.
#[cfg(test)]
pub static FAKE_BUTTONS: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);

/// Junta todos os controles ligados.
fn read_pads() -> Pad {
    #[cfg(test)]
    return Pad { buttons: FAKE_BUTTONS.load(Ordering::SeqCst), ..Pad::default() };
    #[cfg(not(test))]
    real_pads()
}

#[cfg_attr(test, allow(dead_code))]
fn real_pads() -> Pad {
    let mut all = Pad::default();
    for user in 0..4 {
        // SAFETY: XINPUT_STATE é só dados, preenchidos pelo Windows.
        let mut state: XINPUT_STATE = unsafe { std::mem::zeroed() };
        if unsafe { XInputGetState(user, &mut state) } != 0 {
            continue;
        }
        let pad = state.Gamepad;
        all.buttons |= pad.wButtons;
        let (x, y) = (f32::from(pad.sThumbLX), f32::from(pad.sThumbLY));
        if x.abs() > all.x.abs() {
            all.x = x;
        }
        if y.abs() > all.y.abs() {
            all.y = y;
        }
        let scroll = f32::from(pad.sThumbRY);
        if scroll.abs() > all.scroll.abs() {
            all.scroll = scroll;
        }
    }
    all
}

/// De -1 a 1. Curva quadrática: inclinar pouco dá precisão, inclinar tudo atravessa a tela.
fn stick(value: f32) -> f32 {
    let amount = ((value.abs() - DEADZONE) / (32767.0 - DEADZONE)).clamp(0.0, 1.0);
    amount * amount * value.signum()
}

/// Quanto o ponteiro anda neste instante (y positivo = para baixo).
fn movement(pad: Pad) -> (i32, i32) {
    let dpad = |negative: u16, positive: u16| {
        let pressed = |button| f32::from(u8::from(pad.buttons & button != 0));
        (pressed(positive) - pressed(negative)) * DPAD_SPEED
    };
    let x = stick(pad.x) * STICK_SPEED + dpad(XINPUT_GAMEPAD_DPAD_LEFT, XINPUT_GAMEPAD_DPAD_RIGHT);
    let y = -stick(pad.y) * STICK_SPEED + dpad(XINPUT_GAMEPAD_DPAD_UP, XINPUT_GAMEPAD_DPAD_DOWN);
    (x.round() as i32, y.round() as i32)
}

fn process_of(window: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: aceita qualquer identificador de janela, inclusive nulo.
    unsafe { GetWindowThreadProcessId(window, &mut pid) };
    pid
}

fn is_target(pid: u32, target: Target) -> bool {
    // SAFETY: o identificador aberto é fechado logo depois; o tamanho do buffer é informado.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return false;
        }
        let mut path = [0u16; 1024];
        let mut length = path.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut length);
        CloseHandle(process);
        ok != 0 && target.matches(&String::from_utf16_lossy(&path[..length as usize]))
    }
}

/// Esta janela é uma das que o alvo controla?
pub fn accepts(window: HWND, target: Target) -> bool {
    matches!(target, Target::Login(own) | Target::Store(own) | Target::Epic(own) if own == window as isize)
        || is_target(process_of(window), target)
}

fn send(input: INPUT) {
    // SAFETY: um único INPUT válido, com o tamanho correto.
    unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) };
}

/// `wheel` só vale com MOUSEEVENTF_WHEEL (positivo = para cima).
fn mouse_event(flags: u32, wheel: i32) {
    let mi = MOUSEINPUT { dx: 0, dy: 0, mouseData: wheel as _, dwFlags: flags, time: 0, dwExtraInfo: 0 };
    send(INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi } });
}

fn mouse(flags: u32) {
    mouse_event(flags, 0);
}

fn key(code: u16, flags: u32) {
    let ki = KEYBDINPUT { wVk: code, wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 };
    send(INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } });
}

fn tap(code: u16) {
    key(code, 0);
    key(code, KEYEVENTF_KEYUP);
}

pub fn press_backspace() {
    tap(VK_BACK);
}

pub fn press_enter() {
    tap(VK_RETURN);
}

/// Digita na janela da frente, com qualquer acento, sem depender do teclado do Windows.
pub fn type_text(text: &str) {
    for unit in text.encode_utf16() {
        for flags in [KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP] {
            let ki = KEYBDINPUT { wVk: 0, wScan: unit, dwFlags: flags, time: 0, dwExtraInfo: 0 };
            send(INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } });
        }
    }
}

/// O direcional ou o analógico esquerdo, para andar pelas teclas.
fn direction(pad: Pad) -> Option<&'static str> {
    let held = |button: u16| pad.buttons & button != 0;
    if held(XINPUT_GAMEPAD_DPAD_UP) || pad.y > KEY_STICK {
        Some("up")
    } else if held(XINPUT_GAMEPAD_DPAD_DOWN) || pad.y < -KEY_STICK {
        Some("down")
    } else if held(XINPUT_GAMEPAD_DPAD_LEFT) || pad.x < -KEY_STICK {
        Some("left")
    } else if held(XINPUT_GAMEPAD_DPAD_RIGHT) || pad.x > KEY_STICK {
        Some("right")
    } else {
        None
    }
}

/// Com o teclado na tela aberto, os botões são dele.
fn keyboard_buttons(app: &AppHandle, pad: Pad, pressed: u16, walking: &mut Option<(&'static str, Instant)>) {
    if let Some(action) = direction(pad) {
        let now = Instant::now();
        match *walking {
            Some((same, next)) if same == action && now < next => {}
            Some((same, _)) if same == action => {
                *walking = Some((action, now + NEXT_REPEAT));
                crate::store::keyboard_input(app, action);
            }
            _ => {
                *walking = Some((action, now + FIRST_REPEAT));
                crate::store::keyboard_input(app, action);
            }
        }
    } else {
        *walking = None;
    }
    for (button, action) in [
        (XINPUT_GAMEPAD_A, "press"),
        (XINPUT_GAMEPAD_X, "erase"),
        (XINPUT_GAMEPAD_Y, "space"),
        (XINPUT_GAMEPAD_LEFT_SHOULDER, "shift"),
        (XINPUT_GAMEPAD_START, "enter"),
    ] {
        if pressed & button != 0 {
            crate::store::keyboard_input(app, action);
        }
    }
    if pressed & (XINPUT_GAMEPAD_B | XINPUT_GAMEPAD_RIGHT_SHOULDER) != 0 {
        crate::store::hide_keyboard(app);
    }
}

/// SetCursorPos não faz o Windows mostrar um ponteiro escondido (depois de um toque, ou sem
/// mouse ligado); um movimento "de verdade" faz.
fn wake_pointer() {
    for dx in [1, -1] {
        let mi = MOUSEINPUT { dx, dy: 0, mouseData: 0, dwFlags: MOUSEEVENTF_MOVE, time: 0, dwExtraInfo: 0 };
        send(INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi } });
    }
}

/// O meio da tela principal.
fn screen_center() -> POINT {
    // SAFETY: sem ponteiros.
    unsafe { POINT { x: GetSystemMetrics(SM_CXSCREEN) / 2, y: GetSystemMetrics(SM_CYSCREEN) / 2 } }
}

fn point_at(at: POINT) {
    // SAFETY: sem ponteiros.
    unsafe { SetCursorPos(at.x, at.y) };
    wake_pointer();
}

/// Leva o ponteiro ao meio da janela, para não precisar atravessar a tela. A janela pode estar
/// fora de todas as telas (a Steam tem algumas assim): aí vai para o meio da principal.
fn center_on(window: HWND) {
    let mut area = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: `area` é um RECT válido para escrita; identificadores inválidos só falham.
    let found = unsafe { IsIconic(window) == 0 && GetWindowRect(window, &mut area) != 0 };
    let middle = POINT { x: (area.left + area.right) / 2, y: (area.top + area.bottom) / 2 };
    // SAFETY: `middle` é passado por valor.
    let visible = found && !unsafe { MonitorFromPoint(middle, MONITOR_DEFAULTTONULL) }.is_null();
    point_at(if visible { middle } else { screen_center() });
}

fn run(app: AppHandle, mine: u64, target: Target) {
    let started = Instant::now();
    // O A que abriu a janela ainda pode estar apertado: não conta como clique.
    let mut before = read_pads().buttons;
    let mut window: HWND = std::ptr::null_mut();
    let mut holding_click = false;
    let mut seen = false;
    let store = matches!(target, Target::Store(_) | Target::Epic(_));
    let epic = matches!(target, Target::Epic(_));
    let page_label = if epic { crate::epic::LOGIN_WINDOW } else { crate::store::WINDOW };
    let mut walking: Option<(&str, Instant)> = None;
    let mut refocused = Instant::now();

    while CURRENT.load(Ordering::SeqCst) == mine && started.elapsed() < target.limit() {
        thread::sleep(TICK);
        let pad = read_pads();
        let pressed = pad.buttons & !before;
        let released = before & !pad.buttons;
        before = pad.buttons;

        // Antes de olhar a janela: ela pode ter mudado com o A apertado.
        if released & XINPUT_GAMEPAD_A != 0 && holding_click {
            mouse(MOUSEEVENTF_LEFTUP);
            holding_click = false;
        }

        // SAFETY: sem argumentos.
        let front = unsafe { GetForegroundWindow() };
        let pid = process_of(front);
        let login = target == Target::Login(front as isize);
        let own = login || target == Target::Store(front as isize) || target == Target::Epic(front as isize);
        if store && app.get_webview_window(page_label).is_none() {
            break;
        }
        if store && pid == std::process::id() && !own {
            // Um clique no rodapé do launcher ou no teclado: devolve o foco para a loja.
            let is_front = |label: &str| {
                let window = app.get_webview_window(label).and_then(|window| window.hwnd().ok());
                window.is_some_and(|window| window.0 as HWND == front)
            };
            let ours = is_front("main") || is_front(crate::store::KEYBOARD);
            if ours && refocused.elapsed() > Duration::from_millis(200) {
                refocused = Instant::now();
                if let Some(page) = app.get_webview_window(page_label) {
                    let _ = page.set_focus();
                }
            }
            // Com o teclado aberto, os botões são dele mesmo que o foco ainda não tenha voltado.
            if !ours || !crate::store::keyboard_open() {
                continue;
            }
        } else if pid == std::process::id() && !own {
            // Voltou para o launcher: acabou.
            if seen {
                break;
            }
            continue;
        } else if !own && !is_target(pid, target) {
            continue;
        }
        seen = true;
        if front != window && !(store && crate::store::keyboard_open()) {
            window = front;
            center_on(front);
        }

        let wheel = (stick(pad.scroll) * SCROLL_SPEED).round() as i32;
        if wheel != 0 {
            mouse_event(MOUSEEVENTF_WHEEL, wheel);
        }
        if store && crate::store::keyboard_open() {
            keyboard_buttons(&app, pad, pressed, &mut walking);
            continue;
        }
        if store && pressed & XINPUT_GAMEPAD_RIGHT_SHOULDER != 0 {
            crate::store::show_keyboard(&app);
            continue;
        }
        if store && own && !epic && pressed & XINPUT_GAMEPAD_LEFT_SHOULDER != 0 {
            crate::store::back(&app);
        }

        let (dx, dy) = movement(pad);
        if dx != 0 || dy != 0 {
            let mut at = POINT { x: 0, y: 0 };
            // SAFETY: `at` é um POINT válido para escrita.
            unsafe {
                if GetCursorPos(&mut at) != 0 {
                    SetCursorPos(at.x + dx, at.y + dy);
                }
            }
        }
        if pressed & XINPUT_GAMEPAD_A != 0 {
            mouse(MOUSEEVENTF_LEFTDOWN);
            holding_click = true;
        }
        if login && pressed & (XINPUT_GAMEPAD_B | XINPUT_GAMEPAD_START) != 0 {
            crate::steam_web::cancel(&app);
            break;
        }
        if pressed & XINPUT_GAMEPAD_B != 0 {
            if matches!(target, Target::Steam | Target::EpicApp) {
                key(VK_ESCAPE, 0);
                key(VK_ESCAPE, KEYEVENTF_KEYUP);
            } else {
                mouse(MOUSEEVENTF_RIGHTDOWN);
                mouse(MOUSEEVENTF_RIGHTUP);
            }
        }
        if !matches!(target, Target::Steam | Target::EpicApp) {
            if pressed & XINPUT_GAMEPAD_X != 0 && !holding_click {
                for _ in 0..2 {
                    mouse(MOUSEEVENTF_LEFTDOWN);
                    mouse(MOUSEEVENTF_LEFTUP);
                }
            }
            if pressed & XINPUT_GAMEPAD_Y != 0 {
                key(VK_CONTROL, 0);
                key(VK_C, 0);
                key(VK_C, KEYEVENTF_KEYUP);
                key(VK_CONTROL, KEYEVENTF_KEYUP);
            }
        }
        if store && pressed & XINPUT_GAMEPAD_START != 0 {
            if epic {
                crate::epic::cancel(&app);
                break;
            }
            if own {
                // O launcher fecha a loja e relê a biblioteca.
                let _ = app.emit_to("main", "store-leave", ());
                break;
            }
            // Numa janelinha da loja, fecha só ela.
            // SAFETY: um identificador que já fechou só faz a chamada falhar.
            unsafe { PostMessageW(front, WM_CLOSE, 0, 0) };
            continue;
        }
        if pressed & XINPUT_GAMEPAD_START != 0 {
            if let Some(main) = app.get_webview_window("main") {
                let _ = main.set_focus();
            }
            break;
        }
    }
    // Nunca deixar o botão do mouse preso.
    if holding_click {
        mouse(MOUSEEVENTF_LEFTUP);
    }
}

/// Qual chamada é a do modo desktop; só vale enquanto for a mais recente.
static DESKTOP: AtomicU64 = AtomicU64::new(0);

pub fn desktop_active() -> bool {
    let mine = DESKTOP.load(Ordering::SeqCst);
    mine != 0 && mine == CURRENT.load(Ordering::SeqCst)
}

/// A janela é do jogo aberto? Então o controle é dele, não do mouse.
fn is_game(app: &AppHandle, pid: u32) -> bool {
    let state = app.state::<crate::overlay::Overlay>();
    let game = state.session.lock().ok().and_then(|session| session.as_ref().map(|s| s.game.clone()));
    game.is_some_and(|game| crate::processes::includes(&game, pid))
}

/// O controle vira mouse em qualquer janela, até o Start ou até o launcher voltar para a frente.
fn run_desktop(app: AppHandle, mine: u64) {
    let mut before = read_pads().buttons;
    let (mut holding_click, mut holding_alt, mut seen) = (false, false, false);
    let mut walking: Option<(&str, Instant)> = None;
    // (janela, é o jogo, quando foi conferido): listar processos a cada instante seria caro.
    let mut checked: Option<(isize, bool, Instant)> = None;
    point_at(screen_center());

    while CURRENT.load(Ordering::SeqCst) == mine {
        thread::sleep(TICK);
        let pad = read_pads();
        let pressed = pad.buttons & !before;
        let released = before & !pad.buttons;
        before = pad.buttons;

        if released & XINPUT_GAMEPAD_A != 0 && holding_click {
            mouse(MOUSEEVENTF_LEFTUP);
            holding_click = false;
        }
        if released & XINPUT_GAMEPAD_LEFT_SHOULDER != 0 && holding_alt {
            key(VK_MENU, KEYEVENTF_KEYUP);
            holding_alt = false;
        }

        // SAFETY: sem argumentos.
        let front = unsafe { GetForegroundWindow() };
        let pid = process_of(front);
        if !holding_alt {
            if pid == std::process::id() {
                let main = app.get_webview_window("main").and_then(|main| main.hwnd().ok());
                // A pessoa voltou para o launcher. As outras janelas dele (Guia) só pausam.
                if seen && main.is_some_and(|main| main.0 as HWND == front) {
                    break;
                }
                continue;
            }
            seen = true;
            let game = match checked {
                Some((window, game, at)) if window == front as isize && at.elapsed() < Duration::from_secs(1) => game,
                _ => {
                    let game = is_game(&app, pid);
                    checked = Some((front as isize, game, Instant::now()));
                    game
                }
            };
            if game {
                crate::store::hide_keyboard(&app);
                continue;
            }
        }

        if crate::store::keyboard_open() {
            keyboard_buttons(&app, pad, pressed, &mut walking);
            continue;
        }
        if pressed & XINPUT_GAMEPAD_RIGHT_SHOULDER != 0 && !holding_alt && !holding_click {
            crate::store::show_keyboard(&app);
            walking = None;
            continue;
        }

        // Com LB segurado, o direcional escolhe a janela do Alt+Tab.
        if holding_alt {
            let now = Instant::now();
            match direction(pad) {
                Some(action) => {
                    let due = match walking {
                        Some((same, next)) if same == action => (now >= next).then_some(NEXT_REPEAT),
                        _ => Some(FIRST_REPEAT),
                    };
                    if let Some(wait) = due {
                        walking = Some((action, now + wait));
                        tap(match action {
                            "up" => VK_UP,
                            "down" => VK_DOWN,
                            "left" => VK_LEFT,
                            _ => VK_RIGHT,
                        });
                    }
                }
                None => walking = None,
            }
            continue;
        }
        if pressed & XINPUT_GAMEPAD_LEFT_SHOULDER != 0 && !holding_click {
            key(VK_MENU, 0);
            tap(VK_TAB);
            holding_alt = true;
            walking = None;
            continue;
        }

        let wheel = (stick(pad.scroll) * SCROLL_SPEED).round() as i32;
        if wheel != 0 {
            mouse_event(MOUSEEVENTF_WHEEL, wheel);
        }
        let (dx, dy) = movement(pad);
        if dx != 0 || dy != 0 {
            let mut at = POINT { x: 0, y: 0 };
            // SAFETY: `at` é um POINT válido para escrita.
            unsafe {
                if GetCursorPos(&mut at) != 0 {
                    SetCursorPos(at.x + dx, at.y + dy);
                }
            }
        }
        if pressed & XINPUT_GAMEPAD_A != 0 {
            mouse(MOUSEEVENTF_LEFTDOWN);
            holding_click = true;
        }
        if pressed & XINPUT_GAMEPAD_B != 0 {
            mouse(MOUSEEVENTF_RIGHTDOWN);
            mouse(MOUSEEVENTF_RIGHTUP);
        }
        if pressed & XINPUT_GAMEPAD_X != 0 && !holding_click {
            for _ in 0..2 {
                mouse(MOUSEEVENTF_LEFTDOWN);
                mouse(MOUSEEVENTF_LEFTUP);
            }
        }
        if pressed & XINPUT_GAMEPAD_Y != 0 {
            key(VK_CONTROL, 0);
            tap(VK_C);
            key(VK_CONTROL, KEYEVENTF_KEYUP);
        }
        if pressed & XINPUT_GAMEPAD_START != 0 {
            // Antes de pedir o foco: senão o modo ainda pareceria ativo.
            let _ = DESKTOP.compare_exchange(mine, 0, Ordering::SeqCst, Ordering::SeqCst);
            crate::overlay::focus_launcher(&app);
            break;
        }
    }
    crate::store::hide_keyboard(&app);
    // Nada pode ficar preso.
    if holding_click {
        mouse(MOUSEEVENTF_LEFTUP);
    }
    if holding_alt {
        key(VK_MENU, KEYEVENTF_KEYUP);
    }
    let _ = DESKTOP.compare_exchange(mine, 0, Ordering::SeqCst, Ordering::SeqCst);
}

pub fn start_desktop(app: AppHandle) {
    let mine = CURRENT.fetch_add(1, Ordering::SeqCst) + 1;
    DESKTOP.store(mine, Ordering::SeqCst);
    thread::spawn(move || run_desktop(app, mine));
}

pub fn start(app: AppHandle, target: Target) {
    let mine = CURRENT.fetch_add(1, Ordering::SeqCst) + 1;
    thread::spawn(move || run(app, mine, target));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_acts_on_its_windows_and_ignores_stick_drift() {
        let steam = r"C:\Program Files (x86)\Steam\bin\cef\steamwebhelper.exe";
        let brave = r"C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe";
        assert!(Target::Steam.matches(steam) && !Target::Steam.matches(brave));
        assert!(!Target::Store(1).matches(brave) && !Target::Store(1).matches(steam));
        assert_eq!(movement(Pad { x: 5000.0, y: -5000.0, ..Pad::default() }), (0, 0));
        assert_eq!(stick(-5000.0), 0.0);
        // Analógico para cima move o ponteiro para cima.
        assert_eq!(movement(Pad { x: 32767.0, y: 32767.0, ..Pad::default() }), (18, -18));
    }
}
