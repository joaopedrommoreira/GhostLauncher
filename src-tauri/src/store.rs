//! As lojas abertas dentro do launcher, e o teclado que aparece por cima delas.
//! O controle vira mouse pelo `steam_pad`; o teclado nunca pega o foco, para o texto cair na página.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use tauri::webview::{Color, NewWindowResponse};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, Url, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};
use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, GetWindowThreadProcessId, SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow,
};

use crate::epic;
use crate::steam_pad::{self, Target};
use crate::steam_web;

pub const WINDOW: &str = "store";
pub const KEYBOARD: &str = "keyboard";
/// O launcher mostra os botões no rodapé, por baixo da loja: o CSS de `.store` usa o mesmo tamanho.
const PAGE_HEIGHT: f64 = 0.9;
const KEYBOARD_HEIGHT: f64 = 0.46;

static KEYBOARD_OPEN: AtomicBool = AtomicBool::new(false);

struct Shop {
    title: &'static str,
    url: &'static str,
    folder: PathBuf,
}

/// Recebe um nome, não um endereço: só abre as lojas desta lista.
fn shop(app: &AppHandle, id: &str) -> Result<Shop, String> {
    match id {
        // O mesmo navegador do login: quem já entrou na Steam pelo launcher entra direto.
        "steam" => Ok(Shop {
            title: "Steam",
            url: "https://store.steampowered.com/?l=brazilian",
            folder: steam_web::folder(app)?,
        }),
        // A página da chave, no mesmo navegador: o "entrar com a Steam" aproveita o login.
        "sgdb" => Ok(Shop {
            title: "SteamGridDB",
            url: "https://www.steamgriddb.com/profile/preferences/api",
            folder: steam_web::folder(app)?,
        }),
        "nuuvem" => {
            let local = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
            Ok(Shop { title: "Nuuvem", url: "https://www.nuuvem.com/br-pt", folder: local.join("lojas") })
        }
        _ => Err("Loja desconhecida".into()),
    }
}

/// O pagamento passa por bancos e carteiras, então o site é livre, mas só com conexão segura.
/// Endereços como steam:// ficam de fora.
fn may_visit(url: &Url) -> bool {
    url.scheme() == "https" || url.as_str().starts_with("about:")
}

pub fn open(app: &AppHandle, id: &str) -> Result<(), String> {
    if let Some(window) = app.get_webview_window(WINDOW) {
        return window.set_focus().map_err(|e| e.to_string());
    }
    let text = |e: tauri::Error| e.to_string();
    let shop = shop(app, id)?;
    let main = app.get_webview_window("main").ok_or("A janela do launcher sumiu")?;
    let scale = main.scale_factor().map_err(text)?;
    let size = main.inner_size().map_err(text)?.to_logical::<f64>(scale);
    let place = main.inner_position().map_err(text)?.to_logical::<f64>(scale);
    let handle = app.clone();
    let window = WebviewWindowBuilder::new(
        app,
        WINDOW,
        WebviewUrl::External(shop.url.parse().map_err(|_| "Endereço inválido")?),
    )
    .title(shop.title)
    .data_directory(shop.folder)
    .background_color(Color(20, 20, 20, 255))
    .on_navigation(may_visit)
    .on_new_window(move |url, features| {
        // Com tamanho pedido é uma janelinha de verdade (PayPal, login): a página precisa dela.
        if features.size().is_some() {
            return if may_visit(&url) { NewWindowResponse::Allow } else { NewWindowResponse::Deny };
        }
        // Um link comum "em outra aba": aqui só há uma.
        if may_visit(&url) {
            let app = handle.clone();
            thread::spawn(move || app.get_webview_window(WINDOW).map(|window| window.navigate(url)));
        }
        NewWindowResponse::Deny
    })
    .parent(&main)
    .map_err(text)?
    .position(place.x, place.y)
    .inner_size(size.width, size.height * PAGE_HEIGHT)
    .decorations(false)
    .shadow(false)
    .resizable(false)
    .skip_taskbar(true)
    .build()
    .map_err(text)?;

    let handle = app.clone();
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed) {
            hide_keyboard(&handle);
            let _ = handle.emit_to("main", "store-closed", ());
        }
    });
    let page = window.hwnd().map_err(text)?.0 as isize;
    steam_pad::start(app.clone(), Target::Store(page));

    // Fica pronto e escondido, para aparecer na hora no primeiro RB.
    if app.get_webview_window(KEYBOARD).is_none() {
        create_keyboard(app).map_err(text)?;
    }
    Ok(())
}

pub fn close(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(WINDOW) {
        let _ = window.destroy();
    }
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.set_focus();
    }
}

/// Página anterior.
pub fn back(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(WINDOW) {
        let _ = window.eval("history.back()");
    }
}

// ---------- Teclado ----------

/// Deixa o teclado pronto para uma página que não é loja (o login da Epic).
pub fn prepare_keyboard(app: &AppHandle) -> tauri::Result<()> {
    if app.get_webview_window(KEYBOARD).is_none() {
        create_keyboard(app)?;
    }
    Ok(())
}

fn create_keyboard(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    WebviewWindowBuilder::new(app, KEYBOARD, WebviewUrl::App("index.html".into()))
        .title("Teclado")
        .visible(false)
        .focused(false)
        .focusable(false)
        .decorations(false)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .build()
}

/// Sem ativar a janela, como o `show` do Tauri pode fazer: a loja precisa continuar na frente.
/// Mostrar e esconder ficam os dois aqui, porque o Tauri não sabe do que foi feito por fora.
fn set_keyboard_visible(app: &AppHandle, visible: bool) {
    if let Some(handle) = app.get_webview_window(KEYBOARD).and_then(|keyboard| keyboard.hwnd().ok()) {
        // SAFETY: um identificador que já fechou só faz a chamada falhar.
        unsafe { ShowWindow(handle.0 as HWND, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE }) };
    }
}

pub fn keyboard_open() -> bool {
    KEYBOARD_OPEN.load(Ordering::SeqCst)
}

/// Abre embaixo, ou em cima se o ponteiro (e o campo que ele clicou) está na metade de baixo.
pub fn show_keyboard(app: &AppHandle) {
    let Some(keyboard) = app.get_webview_window(KEYBOARD) else { return };
    // No modo desktop o launcher está minimizado: vale a tela da janela da frente.
    let area = if steam_pad::desktop_active() {
        // SAFETY: sem argumentos.
        crate::overlay::monitor_of(unsafe { GetForegroundWindow() } as HWND)
    } else {
        app.get_webview_window("main").and_then(|main| {
            let (size, place) = (main.inner_size().ok()?, main.inner_position().ok()?);
            Some((place.x, place.y, size.width as i32, size.height as i32))
        })
    };
    let Some((left, top, width, full)) = area else { return };
    let mut pointer = POINT { x: 0, y: 0 };
    // SAFETY: `pointer` é um POINT válido para escrita.
    unsafe { GetCursorPos(&mut pointer) };
    let height = (f64::from(full) * KEYBOARD_HEIGHT) as i32;
    let on_top = pointer.y > top + full / 2;
    let y = if on_top { top } else { top + full - height };
    let _ = keyboard.set_position(PhysicalPosition::new(left, y));
    let _ = keyboard.set_size(PhysicalSize::new(width as u32, height as u32));
    let _ = app.emit_to(KEYBOARD, "keyboard-shown", ());
    set_keyboard_visible(app, true);
    KEYBOARD_OPEN.store(true, Ordering::SeqCst);
}

pub fn hide_keyboard(app: &AppHandle) {
    KEYBOARD_OPEN.store(false, Ordering::SeqCst);
    set_keyboard_visible(app, false);
}

pub fn keyboard_input(app: &AppHandle, action: &str) {
    let _ = app.emit_to(KEYBOARD, "keyboard-input", action);
}

/// A loja (ou uma janelinha dela) está na frente? Senão tenta trazer.
fn ready(app: &AppHandle) -> Result<(), String> {
    // No modo desktop o texto vai para a janela que a pessoa escolheu, fora do launcher.
    if steam_pad::desktop_active() {
        let mut owner = 0;
        // SAFETY: sem argumentos; um identificador nulo só deixa o número em zero.
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut owner) };
        return if owner != 0 && owner != std::process::id() { Ok(()) } else { Err("Nenhum programa na frente".into()) };
    }
    let (window, epic) = match app.get_webview_window(WINDOW) {
        Some(window) => (window, false),
        None => (app.get_webview_window(epic::LOGIN_WINDOW).ok_or("Nenhuma página aberta")?, true),
    };
    let handle = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    let target = if epic { Target::Epic(handle) } else { Target::Store(handle) };
    // SAFETY: sem argumentos.
    let front = || unsafe { GetForegroundWindow() } as HWND;
    if !steam_pad::accepts(front(), target) {
        let _ = window.set_focus();
        thread::sleep(Duration::from_millis(60));
    }
    // Nunca digita em outro programa.
    if steam_pad::accepts(front(), target) { Ok(()) } else { Err("A loja não está na frente".into()) }
}

pub fn type_text(app: &AppHandle, text: &str) -> Result<(), String> {
    ready(app)?;
    steam_pad::type_text(text);
    Ok(())
}

pub fn press(app: &AppHandle, key: &str) -> Result<(), String> {
    ready(app)?;
    match key {
        "Backspace" => steam_pad::press_backspace(),
        "Enter" => steam_pad::press_enter(),
        _ => return Err("Tecla desconhecida".into()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_visits_secure_pages() {
        let allowed = |url: &str| may_visit(&url.parse().unwrap());
        assert!(allowed("https://www.nuuvem.com/br-pt") && allowed("about:blank"));
        assert!(!allowed("http://www.nuuvem.com/") && !allowed("steam://install/10"));
        assert!(!allowed("file:///C:/Windows"));
    }

    /// O caminho inteiro com um controle simulado (pega o foco por alguns segundos):
    /// cargo test --lib keyboard_answers -- --ignored --nocapture
    #[test]
    #[ignore]
    fn keyboard_answers_without_a_click() {
        use crate::steam_pad::FAKE_BUTTONS;
        const RB: u16 = 0x0200;
        const A: u16 = 0x1000;
        const RIGHT: u16 = 0x0008;
        let mut context = tauri::generate_context!();
        context.config_mut().app.windows.clear();
        context.config_mut().identifier = "com.joaoconsolee.teste".into();
        let app = tauri::Builder::default()
            .any_thread()
            .invoke_handler(tauri::generate_handler![
                crate::store_open,
                crate::store_close,
                crate::store_type,
                crate::store_press,
                crate::store_keyboard_close
            ])
            .build(context)
            .unwrap();
        let handle = app.handle().clone();
        let worker = thread::spawn(move || {
            // Fecha o programa de teste mesmo se algo falhar no meio.
            struct Quit(AppHandle);
            impl Drop for Quit {
                fn drop(&mut self) {
                    self.0.exit(0);
                }
            }
            let _quit = Quit(handle.clone());
            let wait = |ms| thread::sleep(Duration::from_millis(ms));
            // A interface de verdade: ela também reage a foco e a botões.
            let page = WebviewUrl::App("index.html".into());
            let main = WebviewWindowBuilder::new(&handle, "main", page).fullscreen(true).build().unwrap();
            wait(4000);
            let ask = |label: &str, js: &str| {
                let (send, receive) = std::sync::mpsc::channel();
                let window = handle.get_webview_window(label)?;
                window.eval_with_callback(js, move |answer| drop(send.send(answer))).ok()?;
                receive.recv_timeout(Duration::from_secs(3)).ok()
            };
            let press = |button: u16| {
                FAKE_BUTTONS.store(button, Ordering::SeqCst);
                wait(80);
                FAKE_BUTTONS.store(0, Ordering::SeqCst);
                wait(350);
            };
            // SAFETY: sem argumentos.
            let front = || {
                let now = unsafe { GetForegroundWindow() } as HWND;
                let is = |label: &&str| {
                    let found = handle.get_webview_window(label).and_then(|w| w.hwnd().ok());
                    found.is_some_and(|w| w.0 as HWND == now)
                };
                ["main", WINDOW, KEYBOARD].into_iter().find(is).unwrap_or("outro programa")
            };
            let mut report = Vec::new();
            let key = |key: &str| {
                ask("main", &format!("window.dispatchEvent(new KeyboardEvent('keydown', {{ key: '{key}' }}))"));
                wait(300);
            };
            let _ = main.set_focus();
            wait(300);
            key("q");
            let state = "document.visibilityState + ' foco=' + document.hasFocus() + ' tecla=' + document.querySelector('.focused')?.textContent";
            for round in 1..=2 {
                key("Enter");
                wait(6000);
                report.push(format!("{round} loja aberta: frente={}", front()));
                ask(WINDOW, "document.querySelector('input[role=combobox]').focus()");
                press(RB);
                wait(400);
                // O pior caso: o Windows dá o foco ao teclado.
                let keyboard = handle.get_webview_window(KEYBOARD).unwrap().hwnd().unwrap().0 as HWND;
                // SAFETY: a janela existe.
                unsafe { windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow(keyboard) };
                report.push(format!("{round} foco tomado: frente={}", front()));
                report.push(format!("{round} RB sem clicar: aberto={} frente={} teclado={:?}", keyboard_open(), front(), ask(KEYBOARD, state)));
                press(RIGHT);
                press(RIGHT);
                report.push(format!("{round} direita 2x: frente={} teclado={:?}", front(), ask(KEYBOARD, state)));
                press(A);
                let field = ask(WINDOW, "document.querySelector('input[role=combobox]').value");
                report.push(format!("{round} A: campo={field:?}"));
                press(RB);
                report.push(format!("{round} RB de novo: aberto={} frente={}", keyboard_open(), front()));
                press(0x0010);
                wait(1500);
                report.push(format!("{round} Start: loja fechada={} frente={}", handle.get_webview_window(WINDOW).is_none(), front()));
            }
            wait(500);
            drop(main);
            report
        });
        app.run_return(|_, event| {
            if let tauri::RunEvent::ExitRequested { code: None, api, .. } = event {
                api.prevent_exit();
            }
        });
        let report = worker.join().unwrap().join("\n");
        println!("{report}");
        assert_eq!(report.matches("tecla=e").count(), 2, "o teclado não respondeu sem um clique");
        assert_eq!(report.matches("campo=Some(\"\\\"e").count(), 2, "a letra não chegou ao campo");
    }
}
