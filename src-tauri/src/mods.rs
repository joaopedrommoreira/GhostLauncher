//! O Vortex, gerenciador de mods oficial da Nexus Mods: instalar e abrir.
//! O instalador vem só do release oficial no GitHub, e é conferido antes de rodar.

use std::fs;
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Deserialize;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager};
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

const RELEASE: &str = "https://api.github.com/repos/Nexus-Mods/Vortex/releases/latest";
const DOWNLOADS: &str = "https://github.com/Nexus-Mods/Vortex/releases/download/";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static INSTALLING: AtomicBool = AtomicBool::new(false);

#[derive(Deserialize)]
struct Release {
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    browser_download_url: String,
    digest: Option<String>,
}

/// O instalador do release, com o SHA-256 que o GitHub informa. Sem ele, não serve.
fn installer(release: Release) -> Option<(Asset, String)> {
    let asset = release.assets.into_iter().find(|a| {
        a.name.starts_with("vortex-setup-")
            && a.name.ends_with(".exe")
            && !a.name.contains(['/', '\\'])
            && a.browser_download_url.starts_with(DOWNLOADS)
    })?;
    let hash = asset.digest.as_deref()?.strip_prefix("sha256:")?.to_ascii_lowercase();
    Some((asset, hash))
}

/// Onde o Vortex.exe está, se instalado.
pub fn program() -> Option<PathBuf> {
    const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
    const UNINSTALL_32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";
    let mut folders = Vec::new();
    for (root, path) in [(HKEY_LOCAL_MACHINE, UNINSTALL), (HKEY_LOCAL_MACHINE, UNINSTALL_32), (HKEY_CURRENT_USER, UNINSTALL)] {
        let Ok(list) = RegKey::predef(root).open_subkey(path) else { continue };
        for key in list.enum_keys().flatten().filter_map(|name| list.open_subkey(name).ok()) {
            let text = |name: &str| key.get_value::<String, _>(name).unwrap_or_default();
            if !text("DisplayName").starts_with("Vortex") {
                continue;
            }
            folders.push(PathBuf::from(text("InstallLocation").trim_matches('"')));
            // "C:\...\Vortex.exe,0"
            let icon = text("DisplayIcon");
            let icon = icon.split(',').next().unwrap_or_default().trim_matches('"');
            folders.extend(Path::new(icon).parent().map(Path::to_path_buf));
        }
    }
    if let Some(base) = std::env::var_os("ProgramFiles") {
        folders.push(PathBuf::from(base).join(r"Black Tree Gaming Ltd\Vortex"));
    }
    folders.into_iter().filter(|f| f.is_absolute()).map(|f| f.join("Vortex.exe")).find(|exe| exe.is_file())
}

fn progress(app: &AppHandle, text: String) {
    let _ = app.emit_to("main", "mods-progress", text);
}

fn download(app: &AppHandle, asset: &Asset, hash: &str, file: &Path) -> Result<(), String> {
    let response = ureq::get(&asset.browser_download_url)
        .header("User-Agent", "GhostLauncher")
        .call()
        .map_err(|e| format!("Não consegui baixar o Vortex: {e}"))?;
    let mut body = response.into_body().into_reader();
    let mut out = fs::File::create(file).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    let (mut done, mut shown) = (0u64, u64::MAX);
    loop {
        let read = body.read(&mut buffer).map_err(|e| format!("O download parou: {e}"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        out.write_all(&buffer[..read]).map_err(|e| e.to_string())?;
        done += read as u64;
        let percent = (done * 100 / asset.size.max(1)).min(100);
        if percent != shown {
            shown = percent;
            progress(app, format!("Baixando o Vortex: {percent}%"));
        }
    }
    let found: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if found != hash {
        return Err("O arquivo baixado não confere com o original. Tente de novo".into());
    }
    Ok(())
}

/// Instalação silenciosa: o instalador roda como administrador, e o Windows não deixa o
/// controle-como-mouse clicar numa janela assim. Só a permissão aparece na tela.
fn run_installer(file: &Path) -> Result<(), String> {
    let script = "$ErrorActionPreference = 'Stop'; \
        $p = Start-Process -FilePath $env:GL_INSTALLER -ArgumentList '/S' -Wait -PassThru; exit $p.ExitCode";
    let status = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("GL_INSTALLER", file)
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() { Ok(()) } else { Err("A instalação foi cancelada ou falhou".into()) }
}

fn latest() -> Result<Release, String> {
    let text = ureq::get(RELEASE)
        .header("User-Agent", "GhostLauncher")
        .call()
        .map_err(|e| format!("Não consegui falar com o GitHub: {e}"))?
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

fn download_and_install(app: &AppHandle) -> Result<(), String> {
    progress(app, "Procurando a versão mais nova…".into());
    let (asset, hash) = installer(latest()?).ok_or("Não achei o instalador oficial do Vortex")?;
    let folder = app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("instaladores");
    fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let file = folder.join(&asset.name);
    let result = download(app, &asset, &hash, &file).and_then(|()| {
        progress(app, "Instalando. Confirme a permissão do Windows e aguarde…".into());
        run_installer(&file)
    });
    let _ = fs::remove_file(&file);
    result?;
    program().map(|_| ()).ok_or_else(|| "O instalador terminou, mas o Vortex não apareceu".into())
}

#[derive(serde::Serialize)]
pub struct State {
    installed: bool,
    installing: bool,
}

#[tauri::command]
pub fn mods_state() -> State {
    State { installed: program().is_some(), installing: INSTALLING.load(Ordering::SeqCst) }
}

#[tauri::command]
pub async fn mods_install(app: AppHandle) -> Result<(), String> {
    if INSTALLING.swap(true, Ordering::SeqCst) {
        return Err("A instalação já está em andamento".into());
    }
    let result = tauri::async_runtime::spawn_blocking(move || download_and_install(&app)).await;
    INSTALLING.store(false, Ordering::SeqCst);
    result.map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_takes_the_official_installer_with_a_hash() {
        let release = |url: &str, digest: Option<&str>| Release {
            assets: vec![Asset {
                name: "vortex-setup-2.0.0.exe".into(),
                size: 1,
                browser_download_url: url.into(),
                digest: digest.map(String::from),
            }],
        };
        let good = format!("{DOWNLOADS}v2.0.0/vortex-setup-2.0.0.exe");
        assert_eq!(installer(release(&good, Some("sha256:AB"))).unwrap().1, "ab");
        assert!(installer(release(&good, None)).is_none());
        assert!(installer(release("https://exemplo.com/vortex-setup-2.0.0.exe", Some("sha256:ab"))).is_none());
    }

    /// cargo test --lib finds_the_release -- --ignored --nocapture
    #[test]
    #[ignore]
    fn finds_the_release() {
        let (asset, hash) = installer(latest().unwrap()).unwrap();
        println!("{} {} {hash}", asset.name, asset.size);
    }
}
