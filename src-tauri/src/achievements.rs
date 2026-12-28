//! Conquistas de um jogo: a lista completa do jogo, marcada com as que a conta já tem.

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

const ALL: &str = "https://api.steampowered.com/IPlayerService/GetGameAchievements/v1/";
const MINE: &str = "https://api.steampowered.com/IPlayerService/GetTopAchievementsForGames/v1/";

/// Por este tempo vale a cópia do disco, sem perguntar à Steam.
const FRESH: Duration = Duration::from_secs(10 * 60);

/// A cópia recente do disco; senão busca e guarda. Sem internet, serve a cópia antiga.
pub fn cached(
    file: &Path,
    fetch: impl FnOnce() -> Result<Achievements, String>,
) -> Result<Achievements, String> {
    let saved = || -> Option<Achievements> { serde_json::from_slice(&fs::read(file).ok()?).ok() };
    let fresh = fs::metadata(file)
        .and_then(|m| m.modified())
        .is_ok_and(|at| at.elapsed().is_ok_and(|age| age < FRESH));
    if let Some(found) = fresh.then(saved).flatten() {
        return Ok(found);
    }
    match fetch() {
        Ok(found) => {
            // Falhar em guardar não pode esconder o que veio da Steam.
            if let (Some(folder), Ok(json)) = (file.parent(), serde_json::to_vec(&found)) {
                let _ = fs::create_dir_all(folder).and_then(|()| fs::write(file, json));
            }
            Ok(found)
        }
        Err(error) => saved().ok_or(error),
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Achievement {
    pub name: String,
    pub description: String,
    pub icon: String,
    pub unlocked: bool,
    /// Porcentagem dos jogadores que têm esta conquista.
    pub rarity: f64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Achievements {
    pub unlocked: usize,
    pub list: Vec<Achievement>,
}

fn get(url: &str, query: &[(&str, &str)]) -> Result<Value, String> {
    let mut request = ureq::get(url);
    for (key, value) in query {
        request = request.query(*key, *value);
    }
    let mut response = request
        .config()
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .call()
        // Mensagem fixa: o erro original poderia mostrar o token.
        .map_err(|error| match error {
            ureq::Error::StatusCode(code) => format!("A Steam recusou as conquistas (HTTP {code})"),
            _ => "Sem conexão com a Steam".to_string(),
        })?;
    let body = response.body_mut().read_to_string().map_err(|_| "Resposta incompleta")?;
    serde_json::from_str(&body).map_err(|_| "A Steam respondeu algo inesperado".into())
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

/// `all` é a lista do jogo; `mine`, só as desbloqueadas. O nome do ícone liga as duas.
fn merge(appid: u32, all: &Value, mine: &Value) -> Achievements {
    let owned: HashSet<&str> = mine["response"]["games"][0]["achievements"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| a["icon"].as_str())
        .collect();
    let images = format!("https://cdn.steamstatic.com/steamcommunity/public/images/apps/{appid}");
    let mut list: Vec<Achievement> = all["response"]["achievements"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|a| {
            let unlocked = a["icon"].as_str().is_some_and(|icon| owned.contains(icon));
            // Não estraga a surpresa das conquistas ocultas que faltam.
            let secret = !unlocked && a["hidden"].as_bool().unwrap_or(false);
            let icon = text(&a[if unlocked { "icon" } else { "icon_gray" }]);
            let rarity = &a["player_percent_unlocked"];
            Achievement {
                name: if secret { "Conquista oculta".into() } else { text(&a["localized_name"]) },
                description: if secret { String::new() } else { text(&a["localized_desc"]) },
                icon: format!("{images}/{icon}"),
                unlocked,
                // Vem como texto ("12.3") em algumas respostas.
                rarity: rarity.as_f64().or_else(|| rarity.as_str()?.parse().ok()).unwrap_or(0.0),
            }
        })
        .collect();
    // Primeiro as suas; depois as que faltam, das mais comuns para as mais raras.
    list.sort_by(|a, b| b.unlocked.cmp(&a.unlocked).then(b.rarity.total_cmp(&a.rarity)));
    Achievements { unlocked: list.iter().filter(|a| a.unlocked).count(), list }
}

pub fn of_game(access_token: &str, steam_id: &str, appid: u32) -> Result<Achievements, String> {
    let id = appid.to_string();
    let all = get(ALL, &[("appid", &id), ("language", "brazilian")])?;
    let mine = get(
        MINE,
        &[
            ("access_token", access_token),
            ("steamid", steam_id),
            ("appids[0]", &id),
            ("max_achievements", "5000"),
            ("language", "brazilian"),
        ],
    )?;
    Ok(merge(appid, &all, &mine))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_mine_and_hides_secrets() {
        let all = serde_json::json!({ "response": { "achievements": [
            { "localized_name": "Comum", "icon": "a.jpg", "icon_gray": "ag.jpg", "player_percent_unlocked": "80.5" },
            { "localized_name": "Segredo", "localized_desc": "spoiler", "icon": "b.jpg", "icon_gray": "bg.jpg", "hidden": true },
            { "localized_name": "Minha", "icon": "c.jpg", "icon_gray": "cg.jpg", "player_percent_unlocked": 1.0 }
        ] } });
        let mine = serde_json::json!({ "response": { "games": [ { "achievements": [ { "icon": "c.jpg" } ] } ] } });
        let result = merge(10, &all, &mine);
        let names: Vec<&str> = result.list.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Minha", "Comum", "Conquista oculta"]);
        assert_eq!(result.unlocked, 1);
        assert!(result.list[0].icon.ends_with("/10/c.jpg"));
        assert!(result.list[2].description.is_empty());
    }
}
