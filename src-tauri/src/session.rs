//! O acesso à conta Steam que a página oficial entregou, guardado cifrado com a conta do Windows.
//! Quem entra e renova é o `steam_web`; a senha nunca passa pelo launcher.

use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};

/// Renova um pouco antes de vencer, para não vencer no meio de uma consulta.
const MARGIN: Duration = Duration::from_secs(5 * 60);

#[derive(Serialize, Deserialize)]
pub struct Session {
    pub steam_id: String,
    /// Nome para mostrar; vazio quando não deu para descobrir.
    pub account: String,
    pub access_token: String,
    /// Segundos desde 1970.
    expires: u64,
}

impl Session {
    /// Lê o cookie `steamLoginSecure` da Steam: "<SteamID>||<token>".
    pub fn from_cookie(value: &str) -> Option<Session> {
        let (steam_id, token) = value.split_once("%7C%7C").or_else(|| value.split_once("||"))?;
        // O token é um JWT: o conteúdo diz de quem é e até quando vale.
        let payload = URL_SAFE_NO_PAD.decode(token.split('.').nth(1)?.trim_end_matches('=')).ok()?;
        let json: serde_json::Value = serde_json::from_slice(&payload).ok()?;
        (json.get("sub")?.as_str()? == steam_id).then(|| Session {
            steam_id: steam_id.to_string(),
            account: String::new(),
            access_token: token.to_string(),
            expires: json["exp"].as_u64().unwrap_or(0),
        })
    }

    pub fn is_fresh(&self) -> bool {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        self.expires > (now + MARGIN).as_secs()
    }
}

// ---------- Arquivo cifrado ----------

#[cfg(windows)]
pub(crate) fn crypt(data: &[u8], protect: bool) -> Option<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    let input = CRYPT_INTEGER_BLOB { cbData: data.len().try_into().ok()?, pbData: data.as_ptr().cast_mut() };
    let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
    // SAFETY: `input` aponta para `data` durante a chamada; `output` é alocado pelo
    // Windows, copiado e liberado aqui mesmo.
    unsafe {
        let ok = if protect {
            CryptProtectData(&input, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output)
        } else {
            CryptUnprotectData(&input, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output)
        };
        if ok == 0 {
            return None;
        }
        let result = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Some(result)
    }
}

#[cfg(not(windows))]
pub(crate) fn crypt(_data: &[u8], _protect: bool) -> Option<Vec<u8>> {
    None
}

pub fn save(file: &Path, session: &Session) -> Result<(), String> {
    let json = serde_json::to_vec(session).map_err(|e| e.to_string())?;
    let sealed = crypt(&json, true).ok_or("O Windows não conseguiu proteger a sessão")?;
    file.parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| fs::write(file, sealed))
        .map_err(|e| e.to_string())
}

/// None quando ninguém entrou ainda.
pub fn load(file: &Path) -> Result<Option<Session>, String> {
    let Ok(sealed) = fs::read(file) else {
        return Ok(None);
    };
    let unreadable = "Não consegui ler a sessão salva: entre na Steam de novo";
    let json: serde_json::Value = crypt(&sealed, false)
        .and_then(|json| serde_json::from_slice(&json).ok())
        .ok_or(unreadable)?;
    // Login do método antigo, que se passava pelo app do celular: nunca mais é usado.
    if json.get("refresh_token").is_some() {
        let _ = fs::remove_file(file);
        return Ok(None);
    }
    serde_json::from_value(json).map(Some).map_err(|_| unreadable.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cookie(owner: &str, exp: u64) -> String {
        let payload = URL_SAFE_NO_PAD.encode(format!(r#"{{"sub":"76561190000000000","exp":{exp}}}"#));
        format!("{owner}%7C%7Cx.{payload}.y")
    }

    #[test]
    fn reads_the_steam_cookie() {
        let session = Session::from_cookie(&cookie("76561190000000000", 4_000_000_000)).unwrap();
        assert_eq!(session.steam_id, "76561190000000000");
        assert!(session.access_token.starts_with("x.") && session.is_fresh());
        assert!(!Session::from_cookie(&cookie("76561190000000000", 1_000)).unwrap().is_fresh());
        assert!(Session::from_cookie(&cookie("1", 4_000_000_000)).is_none());
        assert!(Session::from_cookie("qualquer coisa").is_none());
    }

    #[test]
    fn session_is_saved_encrypted_and_the_old_login_is_dropped() {
        let file = std::env::temp_dir().join(format!("sessao-teste-{}", std::process::id()));
        let session =
            Session { steam_id: "1".into(), account: "teste".into(), access_token: "segredo".into(), expires: 0 };
        save(&file, &session).unwrap();
        assert!(!fs::read(&file).unwrap().windows(7).any(|w| w == b"segredo"));
        assert_eq!(load(&file).unwrap().unwrap().access_token, "segredo");

        let old = br#"{"steam_id":"1","account":"teste","refresh_token":"antigo"}"#;
        fs::write(&file, crypt(old, true).unwrap()).unwrap();
        assert!(load(&file).unwrap().is_none());
        assert!(!file.exists());
    }
}
