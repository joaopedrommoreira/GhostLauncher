//! Windows Update pela interface COM do próprio Windows, usada através do PowerShell.
//! Procurar não pede nada. Instalar abre o PowerShell como administrador (o Windows pergunta),
//! e o andamento volta por um arquivo de status.

use std::path::{Path, PathBuf};
use std::process::Command;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};

/// Sem drivers opcionais nem o que já está instalado ou oculto.
const CRITERIA: &str = "IsInstalled=0 and IsHidden=0 and BrowseOnly=0";

const SEARCH: &str = r#"
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$found = (New-Object -ComObject Microsoft.Update.Session).CreateUpdateSearcher().Search('__CRITERIA__')
$list = @(foreach ($u in $found.Updates) {
  if (-not $u.InstallationBehavior.CanRequestUserInput) {
    @{ id = $u.Identity.UpdateID; title = $u.Title; size = [double]$u.MaxDownloadSize }
  }
})
$reboot = (New-Object -ComObject Microsoft.Update.SystemInfo).RebootRequired
ConvertTo-Json -Compress -Depth 3 @{ updates = $list; reboot = $reboot }
"#;

const INSTALL: &str = r#"
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$file = '__FILE__'
$ids = @(__IDS__)
$state = @{ state = 'running'; current = 0; total = $ids.Count; title = ''; phase = 'Preparando'; failed = @(); reboot = $false; message = '' }
function Save-State {
  ConvertTo-Json -Compress $state | Set-Content -LiteralPath "$file.tmp" -Encoding UTF8
  Move-Item -LiteralPath "$file.tmp" -Destination $file -Force
}
try {
  Save-State
  $session = New-Object -ComObject Microsoft.Update.Session
  $found = $session.CreateUpdateSearcher().Search('__CRITERIA__').Updates
  $chosen = @($found | Where-Object { $ids -contains $_.Identity.UpdateID })
  $state.total = $chosen.Count
  foreach ($u in $chosen) {
    $state.current++
    $state.title = $u.Title
    $state.phase = 'Baixando'
    Save-State
    try {
      if (-not $u.EulaAccepted) { $u.AcceptEula() }
      $one = New-Object -ComObject Microsoft.Update.UpdateColl
      [void]$one.Add($u)
      $downloader = $session.CreateUpdateDownloader()
      $downloader.Updates = $one
      [void]$downloader.Download()
      $state.phase = 'Instalando'
      Save-State
      $installer = $session.CreateUpdateInstaller()
      $installer.Updates = $one
      $result = $installer.Install()
      # 2 = deu certo, 3 = deu certo com avisos
      if ($result.ResultCode -ne 2 -and $result.ResultCode -ne 3) { $state.failed += $u.Title }
      if ($result.RebootRequired) { $state.reboot = $true }
    } catch { $state.failed += $u.Title }
  }
  $state.state = 'done'
} catch {
  $state.state = 'error'
  $state.message = $_.Exception.Message
}
Save-State
"#;

#[derive(Debug, Serialize, Deserialize)]
pub struct Update {
    pub id: String,
    pub title: String,
    /// Bytes, no máximo.
    pub size: f64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Found {
    pub updates: Vec<Update>,
    pub reboot: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Status {
    /// "running", "done" ou "error".
    pub state: String,
    pub current: u32,
    pub total: u32,
    pub title: String,
    pub phase: String,
    pub failed: Vec<String>,
    pub reboot: bool,
    pub message: String,
}

fn powershell() -> PathBuf {
    let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    PathBuf::from(windows).join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
}

/// O formato de -EncodedCommand: UTF-16 em base64. O script não passa por nenhum arquivo.
fn encode(script: &str) -> String {
    STANDARD.encode(script.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>())
}

fn hidden(script: &str) -> Command {
    let mut command = Command::new(powershell());
    command.args(["-NoProfile", "-NonInteractive", "-EncodedCommand", &encode(script)]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

pub fn search() -> Result<Found, String> {
    let output = hidden(&SEARCH.replace("__CRITERIA__", CRITERIA)).output().map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err("O Windows Update não respondeu. Tente de novo ou abra o Windows Update".into());
    }
    serde_json::from_slice(&output.stdout).map_err(|_| "O Windows Update respondeu algo inesperado".into())
}

/// Os ids entram no script: só o formato de um GUID passa.
fn script(ids: &[String], file: &Path) -> Result<String, String> {
    let guid = |id: &String| id.len() == 36 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
    if ids.is_empty() || !ids.iter().all(guid) {
        return Err("Lista de atualizações inválida".into());
    }
    let ids: Vec<String> = ids.iter().map(|id| format!("'{id}'")).collect();
    Ok(INSTALL
        .replace("__CRITERIA__", CRITERIA)
        .replace("__IDS__", &ids.join(","))
        .replace("__FILE__", &file.to_string_lossy().replace('\'', "''")))
}

/// O processo de administrador que está instalando.
#[cfg(windows)]
pub struct Running(isize);

#[cfg(windows)]
impl Running {
    pub fn alive(&self) -> bool {
        use windows_sys::Win32::Foundation::WAIT_TIMEOUT;
        use windows_sys::Win32::System::Threading::WaitForSingleObject;
        // SAFETY: o identificador fica aberto enquanto `self` existe.
        unsafe { WaitForSingleObject(self.0 as _, 0) == WAIT_TIMEOUT }
    }
}

#[cfg(windows)]
impl Drop for Running {
    fn drop(&mut self) {
        // SAFETY: fechado uma única vez.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0 as _) };
    }
}

#[cfg(windows)]
pub fn install(ids: &[String], file: &Path) -> Result<Running, String> {
    use windows_sys::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};

    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let parameters =
        format!("-NoProfile -NonInteractive -WindowStyle Hidden -EncodedCommand {}", encode(&script(ids, file)?));
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    }
    let _ = std::fs::remove_file(file);

    let (verb, program, parameters) = (wide("runas"), wide(&powershell().to_string_lossy()), wide(&parameters));
    // SAFETY: a estrutura é zerada e recebe o tamanho; os textos vivem durante a chamada.
    let process = unsafe {
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS;
        info.lpVerb = verb.as_ptr();
        info.lpFile = program.as_ptr();
        info.lpParameters = parameters.as_ptr();
        // 0 = sem janela
        info.nShow = 0;
        (ShellExecuteExW(&mut info) != 0).then_some(info.hProcess)
    };
    match process {
        Some(process) if !process.is_null() => Ok(Running(process as isize)),
        _ => Err("Sem a permissão de administrador, nada foi instalado".into()),
    }
}

/// O andamento; se o processo morreu sem terminar, vira erro.
pub fn status(file: &Path, alive: bool) -> Status {
    let mut status: Status = std::fs::read_to_string(file)
        .ok()
        .and_then(|text| serde_json::from_str(text.trim_start_matches('\u{feff}')).ok())
        .unwrap_or_else(|| Status { state: "running".into(), phase: "Preparando".into(), ..Status::default() });
    if !alive && status.state == "running" {
        status.state = "error".into();
        status.message = "A instalação foi interrompida".into();
    }
    status
}

/// Reinicia na hora; a interface confirma antes.
pub fn reboot() -> Result<(), String> {
    Command::new("shutdown.exe").args(["/r", "/t", "0"]).spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_real_ids_reach_the_script() {
        let file = Path::new(r"C:\Users\O'Brien\status.json");
        let good = "0f8fad5b-d9cb-469f-a165-70867728950e".to_string();
        let text = script(std::slice::from_ref(&good), file).unwrap();
        assert!(text.contains(&format!("$ids = @('{good}')")));
        assert!(text.contains(r"$file = 'C:\Users\O''Brien\status.json'"));
        assert!(script(&["'; Remove-Item C:\\ -Recurse; '".into()], file).is_err());
        assert!(script(&[], file).is_err());
    }

    #[test]
    fn a_dead_installer_is_an_error() {
        let file = std::env::temp_dir().join(format!("status-teste-{}", std::process::id()));
        assert_eq!(status(&file, true).state, "running");
        assert_eq!(status(&file, false).state, "error");
        std::fs::write(&file, "\u{feff}{\"state\":\"done\",\"reboot\":true,\"failed\":[]}").unwrap();
        assert!(status(&file, false).reboot);
        std::fs::remove_file(&file).unwrap();
    }

    /// Procura de verdade neste PC, sem instalar nada: cargo test -- --ignored
    #[test]
    #[ignore]
    fn searches_this_pc() {
        let found = search().unwrap();
        for update in &found.updates {
            println!("{} ({:.0} MB)", update.title, update.size / 1e6);
        }
        println!("{} pendentes, reiniciar: {}", found.updates.len(), found.reboot);
    }
}
