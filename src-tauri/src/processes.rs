//! Lista de processos e o fechamento de um jogo.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, HWND, INVALID_HANDLE_VALUE, LPARAM};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, PostMessageW, WM_CLOSE};
use windows_sys::core::BOOL;

pub struct Process {
    pub id: u32,
    pub parent: u32,
    /// Vazio quando o Windows não deixa ler.
    pub path: PathBuf,
}

/// Onde estão os arquivos do jogo, para saber quais processos são dele.
#[derive(Clone, Debug)]
pub enum Game {
    /// Jogo da Steam: tudo que roda de dentro da pasta.
    Folder(PathBuf),
    /// Jogo adicionado à mão: só esse programa (a pasta pode ter outras coisas).
    Program(PathBuf),
    Unknown,
}

fn path_of(id: u32) -> PathBuf {
    // SAFETY: o identificador aberto é fechado logo depois; o tamanho do buffer é informado.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
        if process.is_null() {
            return PathBuf::new();
        }
        let mut path = [0u16; 1024];
        let mut length = path.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut length);
        CloseHandle(process);
        if ok == 0 { PathBuf::new() } else { String::from_utf16_lossy(&path[..length as usize]).into() }
    }
}

pub fn list() -> Vec<Process> {
    let mut found = Vec::new();
    // SAFETY: a estrutura recebe o tamanho antes do uso e o instantâneo é fechado no fim.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return found;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry) != 0;
        while more {
            found.push(Process {
                id: entry.th32ProcessID,
                parent: entry.th32ParentProcessID,
                path: path_of(entry.th32ProcessID),
            });
            more = Process32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
    }
    found
}

pub fn is_running(name: &str) -> bool {
    list().iter().any(|p| p.path.file_name().is_some_and(|f| f.eq_ignore_ascii_case(name)))
}

fn lower(path: &Path) -> String {
    path.to_string_lossy().replace('/', "\\").to_lowercase()
}

/// Os processos do jogo e os que eles abriram. Nunca o próprio launcher.
fn of_game(all: &[Process], game: &Game, own: u32) -> HashSet<u32> {
    let belongs = |path: &Path| match game {
        Game::Folder(folder) => !folder.as_os_str().is_empty() && lower(path).starts_with(&(lower(folder) + "\\")),
        Game::Program(program) => lower(path) == lower(program),
        Game::Unknown => false,
    };
    let mut found: HashSet<u32> = all.iter().filter(|p| p.id != own && belongs(&p.path)).map(|p| p.id).collect();
    loop {
        let children: Vec<u32> = all
            .iter()
            .filter(|p| p.id != own && !found.contains(&p.id) && found.contains(&p.parent) && !p.path.as_os_str().is_empty())
            .map(|p| p.id)
            .collect();
        if children.is_empty() {
            return found;
        }
        found.extend(children);
    }
}

/// Este processo faz parte do jogo?
pub fn includes(game: &Game, id: u32) -> bool {
    of_game(&list(), game, std::process::id()).contains(&id)
}

unsafe extern "system" fn ask_to_close(window: HWND, wanted: LPARAM) -> BOOL {
    // SAFETY: `wanted` é o ponteiro para o conjunto passado a EnumWindows, vivo durante a chamada.
    unsafe {
        let wanted = &*(wanted as *const HashSet<u32>);
        let mut id = 0;
        GetWindowThreadProcessId(window, &mut id);
        if wanted.contains(&id) {
            PostMessageW(window, WM_CLOSE, 0, 0);
        }
    }
    1
}

/// Pede para o jogo fechar; o que continuar aberto depois de 5 segundos é encerrado.
pub fn close(game: &Game) -> Result<(), String> {
    let running = || of_game(&list(), game, std::process::id());
    let wanted = running();
    if wanted.is_empty() {
        return Err("Não achei o processo do jogo".into());
    }
    // SAFETY: `wanted` vive até o fim de EnumWindows, que chama a função só durante a chamada.
    unsafe { EnumWindows(Some(ask_to_close), &raw const wanted as LPARAM) };
    let asked = Instant::now();
    while asked.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(500));
        if running().is_empty() {
            return Ok(());
        }
    }
    for id in running() {
        // SAFETY: o identificador aberto é fechado em seguida.
        unsafe {
            let process = OpenProcess(PROCESS_TERMINATE, 0, id);
            if !process.is_null() {
                TerminateProcess(process, 1);
                CloseHandle(process);
            }
        }
    }
    std::thread::sleep(Duration::from_millis(500));
    if running().is_empty() { Ok(()) } else { Err("O Windows não deixou fechar o jogo".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(id: u32, parent: u32, path: &str) -> Process {
        Process { id, parent, path: path.into() }
    }

    #[test]
    fn only_the_game_and_its_children() {
        let all = [
            process(1, 0, r"C:\Steam\steam.exe"),
            process(2, 1, r"C:\Steam\steamapps\common\Jogo\jogo.exe"),
            process(3, 2, r"C:\Outro\ajudante.exe"),
            process(4, 1, r"C:\Steam\steamapps\common\Jogo 2\outro.exe"),
            process(5, 0, r"C:\Downloads\solto.exe"),
            process(6, 0, r"C:\Downloads\vizinho.exe"),
        ];
        let folder = Game::Folder(r"C:\steam\steamapps\common\jogo".into());
        assert_eq!(of_game(&all, &folder, 99), HashSet::from([2, 3]));
        assert_eq!(of_game(&all, &Game::Program(r"C:\Downloads\solto.exe".into()), 99), HashSet::from([5]));
        assert!(of_game(&all, &Game::Folder(PathBuf::new()), 99).is_empty());
        assert!(of_game(&all, &Game::Unknown, 99).is_empty());
        assert_eq!(of_game(&all, &folder, 2), HashSet::new());
    }
}
