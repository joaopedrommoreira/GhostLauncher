//! Progresso de download em tempo real, perguntando à Steam o que o cliente está fazendo.
//! É a mesma consulta que o app do celular usa; não é documentada pela Valve.

use std::time::Duration;

use serde::Serialize;

const URL: &str = "https://api.steampowered.com/IClientCommService/GetClientAppList/v1/";

#[derive(Debug, Serialize, PartialEq)]
pub struct Progress {
    pub appid: u32,
    pub done: u64,
    pub total: u64,
    pub paused: bool,
}

/// A Steam manda os bytes como texto ("123"), por serem números de 64 bits.
fn number(value: &serde_json::Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

fn parse(reply: &serde_json::Value) -> Vec<Progress> {
    let apps = reply["response"]["apps"].as_array();
    apps.into_iter()
        .flatten()
        .filter_map(|app| {
            Some(Progress {
                appid: u32::try_from(number(&app["appid"])?).ok()?,
                done: number(&app["bytes_downloaded"])?,
                total: number(&app["bytes_to_download"])?,
                paused: app["download_paused"].as_bool().unwrap_or(false),
            })
        })
        .collect()
}

pub fn progress(token: &str) -> Result<Vec<Progress>, String> {
    let mut response = ureq::get(URL)
        .query("access_token", token)
        .query("fields", "games")
        .query("filters", "changing")
        .config()
        .timeout_global(Some(Duration::from_secs(10)))
        .build()
        .call()
        // Mensagem fixa: o erro original poderia mostrar o token.
        .map_err(|error| match error {
            ureq::Error::StatusCode(code) => format!("A Steam recusou a consulta (HTTP {code})"),
            _ => "Sem conexão com a Steam".to_string(),
        })?;
    let body = response.body_mut().read_to_string().map_err(|_| "Resposta incompleta")?;
    let reply = serde_json::from_str(&body).map_err(|_| "A Steam respondeu algo inesperado")?;
    Ok(parse(&reply))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_progress_sent_as_text() {
        let reply = serde_json::json!({ "response": { "apps": [
            { "appid": 10, "bytes_downloaded": "25", "bytes_to_download": "100", "download_paused": true },
            { "appid": 20 }
        ] } });
        assert_eq!(parse(&reply), [Progress { appid: 10, done: 25, total: 100, paused: true }]);
        assert!(parse(&serde_json::json!({ "response": {} })).is_empty());
    }
}
