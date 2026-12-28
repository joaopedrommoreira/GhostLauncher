//! Jogos adicionados à mão: o arquivo jogos.json e o navegador de pastas.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    pub title: String,
    pub path: PathBuf,
    #[serde(default)]
    pub seconds: u64,
    #[serde(default)]
    pub last_played: Option<u64>,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn is_exe(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"))
}

pub fn load(file: &Path) -> Result<Vec<Entry>, String> {
    match fs::read(file) {
        // Um arquivo ilegível vira erro, para nunca ser sobrescrito por uma lista vazia.
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("jogos.json inválido: {e}")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.to_string()),
    }
}

fn save(file: &Path, entries: &[Entry]) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(entries).map_err(|e| e.to_string())?;
    let temporary = file.with_extension("tmp");
    file.parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| fs::write(&temporary, json))
        .and_then(|()| fs::rename(&temporary, file))
        .map_err(|e| e.to_string())
}

pub fn update(file: &Path, change: impl FnOnce(&mut Vec<Entry>)) -> Result<(), String> {
    let mut entries = load(file)?;
    change(&mut entries);
    save(file, &entries)
}

/// Devolve o id do jogo; o mesmo .exe não entra duas vezes.
pub fn add(file: &Path, exe: &Path) -> Result<String, String> {
    if !exe.is_file() || !is_exe(exe) {
        return Err("Escolha um arquivo .exe".into());
    }
    let mut entries = load(file)?;
    if let Some(existing) = entries.iter().find(|e| e.path == exe) {
        return Ok(existing.id.clone());
    }
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let id = format!("exe:{nanos}");
    let title = exe.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    entries.push(Entry {
        id: id.clone(),
        title,
        path: exe.to_path_buf(),
        seconds: 0,
        last_played: None,
    });
    save(file, &entries)?;
    Ok(id)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub name: String,
    pub path: PathBuf,
    pub is_folder: bool,
}

#[derive(Debug, Serialize)]
pub struct Listing {
    /// None = a tela inicial, com os discos.
    pub path: Option<PathBuf>,
    pub parent: Option<PathBuf>,
    pub items: Vec<Item>,
}

fn hidden(entry: &fs::DirEntry) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const HIDDEN_OR_SYSTEM: u32 = 0x2 | 0x4;
        entry.metadata().is_ok_and(|m| m.file_attributes() & HIDDEN_OR_SYSTEM != 0)
    }
    #[cfg(not(windows))]
    {
        entry.file_name().to_string_lossy().starts_with('.')
    }
}

fn start(home: Option<PathBuf>) -> Listing {
    let drives = ('A'..='Z')
        .map(|letter| PathBuf::from(format!("{letter}:\\")))
        .filter(|drive| drive.is_dir())
        .map(|path| (format!("Disco {}", path.display()), path));
    let personal = home.map(|path| ("Sua pasta de usuário".to_string(), path));
    let items = drives
        .chain(personal)
        .map(|(name, path)| Item { name, path, is_folder: true })
        .collect();
    Listing { path: None, parent: None, items }
}

/// Só pastas e arquivos .exe, com as pastas primeiro.
pub fn browse(path: Option<PathBuf>, home: Option<PathBuf>) -> Result<Listing, String> {
    let Some(path) = path else {
        return Ok(start(home));
    };
    let mut items: Vec<Item> = fs::read_dir(&path)
        .map_err(|e| e.to_string())?
        .flatten()
        .filter(|entry| !hidden(entry))
        .filter_map(|entry| {
            let full = entry.path();
            let is_folder = full.is_dir();
            (is_folder || is_exe(&full)).then(|| Item {
                name: entry.file_name().to_string_lossy().into_owned(),
                path: full,
                is_folder,
            })
        })
        .collect();
    items.sort_by_key(|item| (!item.is_folder, item.name.to_lowercase()));
    let parent = path.parent().map(Path::to_path_buf);
    Ok(Listing { path: Some(path), parent, items })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browses_adds_and_protects_the_list() {
        let base = std::env::temp_dir().join(format!("manual-teste-{}", std::process::id()));
        let folder = base.join("Jogos");
        fs::create_dir_all(folder.join("Sub")).unwrap();
        fs::write(folder.join("Meu Jogo.EXE"), "x").unwrap();
        fs::write(folder.join("leiame.txt"), "x").unwrap();

        let listing = browse(Some(folder.clone()), None).unwrap();
        let names: Vec<&str> = listing.items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["Sub", "Meu Jogo.EXE"]);

        let file = base.join("dados").join("jogos.json");
        let id = add(&file, &folder.join("Meu Jogo.EXE")).unwrap();
        assert_eq!(add(&file, &folder.join("Meu Jogo.EXE")).unwrap(), id);
        assert!(add(&file, &folder.join("leiame.txt")).is_err());
        assert_eq!(load(&file).unwrap()[0].title, "Meu Jogo");

        update(&file, |list| list.retain(|e| e.id != id)).unwrap();
        assert!(load(&file).unwrap().is_empty());

        fs::write(&file, "quebrado").unwrap();
        assert!(add(&file, &folder.join("Meu Jogo.EXE")).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "quebrado");
        fs::remove_dir_all(&base).unwrap();
    }
}
