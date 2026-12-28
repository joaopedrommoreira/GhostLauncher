//! Biblioteca completa da conta (inclusive o que não está instalado), pela Web API da Steam.

use std::fs;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::session;

const URL: &str = "https://api.steampowered.com/IPlayerService/GetOwnedGames/v1/";
const CACHE_AGE: Duration = Duration::from_secs(60 * 60);

#[derive(Debug, Serialize, Deserialize)]
pub struct Owned {
    pub appid: u32,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub playtime_forever: u64,
    #[serde(default)]
    pub rtime_last_played: u64,
}

#[derive(Deserialize)]
struct Reply {
    response: Games,
}

#[derive(Deserialize)]
struct Games {
    games: Option<Vec<Owned>>,
}

fn parse(body: &str) -> Result<Vec<Owned>, String> {
    let reply: Reply = serde_json::from_str(body).map_err(|_| "A Steam respondeu algo inesperado")?;
    reply.response.games.ok_or_else(|| "A Steam não devolveu jogos para esta conta".into())
}

fn fetch(token: &str, steam_id: &str) -> Result<Vec<Owned>, String> {
    let result = ureq::get(URL)
        .query("access_token", token)
        .query("steamid", steam_id)
        .query("include_appinfo", "1")
        .query("include_played_free_games", "1")
        .config()
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .call();
    // As mensagens são fixas de propósito: o erro original poderia mostrar o token na tela.
    let mut response = result.map_err(|error| match error {
        ureq::Error::StatusCode(code) => format!("A Steam recusou a lista de jogos (HTTP {code})"),
        _ => "Sem conexão com a Steam".to_string(),
    })?;
    let body = response.body_mut().read_to_string().map_err(|_| "A resposta da Steam veio incompleta")?;
    parse(&body)
}

/// Lista vazia enquanto ninguém entrou na conta. `token` só é pedido se a lista salva envelheceu.
pub fn games(
    session_file: &Path,
    cache: &Path,
    token: impl FnOnce() -> Result<String, String>,
) -> Result<Vec<Owned>, String> {
    let Some(account) = session::load(session_file)? else {
        return Ok(Vec::new());
    };
    let saved = || -> Option<Vec<Owned>> { serde_json::from_slice(&fs::read(cache).ok()?).ok() };
    let fresh = fs::metadata(cache)
        .and_then(|m| m.modified())
        .is_ok_and(|at| at.elapsed().is_ok_and(|age| age < CACHE_AGE));
    if fresh {
        if let Some(games) = saved() {
            return Ok(games);
        }
    }

    match token().and_then(|token| fetch(&token, &account.steam_id)) {
        Ok(games) => {
            if let Ok(json) = serde_json::to_vec(&games) {
                let _ = fs::write(cache, json);
            }
            Ok(games)
        }
        // Sem internet, a última lista salva é melhor que nada.
        Err(error) => saved().ok_or(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_api_reply() {
        let games = parse(r#"{"response":{"game_count":1,"games":[{"appid":10,"name":"Zebra","playtime_forever":90}]}}"#).unwrap();
        assert_eq!((games[0].appid, games[0].playtime_forever, games[0].rtime_last_played), (10, 90, 0));
        assert!(parse(r#"{"response":{}}"#).is_err());
        assert!(parse("<html>").is_err());
    }
}
