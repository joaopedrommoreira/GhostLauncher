//! Atualização do próprio launcher, a partir dos releases do GitHub. Cada versão é assinada,
//! e o plugin recusa um instalador cuja assinatura não bata com a chave do tauri.conf.json.

use tauri::AppHandle;
use tauri_plugin_updater::UpdaterExt;

#[derive(serde::Serialize)]
pub struct Version {
    current: String,
    /// A versão nova, se houver.
    available: Option<String>,
}

#[tauri::command]
pub async fn app_update_check(app: AppHandle) -> Result<Version, String> {
    let current = app.package_info().version.to_string();
    // A versão de desenvolvimento não se atualiza.
    if cfg!(debug_assertions) {
        return Ok(Version { current, available: None });
    }
    let found = app.updater().map_err(|e| e.to_string())?.check().await;
    let found = found.map_err(|e| format!("Não consegui procurar atualizações: {e}"))?;
    Ok(Version { current, available: found.map(|update| update.version) })
}

/// Baixa, confere a assinatura e instala. O instalador fecha e reabre o launcher.
#[tauri::command]
pub async fn app_update_install(app: AppHandle) -> Result<(), String> {
    let text = |e: tauri_plugin_updater::Error| format!("Não consegui atualizar: {e}");
    let update = app.updater().map_err(text)?.check().await.map_err(text)?;
    let update = update.ok_or("Você já está na versão mais nova")?;
    update.download_and_install(|_, _| {}, || {}).await.map_err(text)?;
    app.restart()
}
