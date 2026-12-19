use std::time::Duration;

use serde::Serialize;
use sovd_client::{SovdClient, SovdClientBuilder};
use tauri::State;

use crate::{error::CommandResult, state::AppState};

#[derive(Serialize)]
pub struct ConnectionInfo {
    /// The versioned base URI the app talks to, e.g. `http://host:7690/sovd/v1/`.
    pub base_url: String,
    /// Raw `version-info` body (ISO 17978-3 §7.4).
    pub version_info: serde_json::Value,
    /// What the top-level resource offers (components, apps, updates, ...).
    pub capabilities: serde_json::Value,
}

fn builder(timeout_secs: u64) -> SovdClientBuilder {
    SovdClient::builder().timeout(Duration::from_secs(timeout_secs))
}

/// Connects like the CLI does: `url` is the server root (e.g. `.../sovd`) and
/// the SOVD version comes from its `version-info`. If that fails, `url` is
/// taken as the versioned base URI itself (e.g. `.../sovd/v1`).
#[tauri::command]
pub async fn connect(
    state: State<'_, AppState>,
    base_url: String,
) -> CommandResult<ConnectionInfo> {
    let url = base_url.trim().trim_end_matches('/').to_owned();
    let client = match SovdClient::discover(&url, builder(10)).await {
        Ok(c) => c,
        Err(discover_err) => {
            let direct = builder(10).base_url(url.clone()).build()?;
            // Keep the discovery error if the direct URL does not work either:
            // it is usually the more telling one.
            if direct.version_info().await.is_err() {
                return Err(discover_err.into());
            }
            direct
        }
    };
    let info = client.version_info().await.ok();
    let caps = client.server_capabilities().await.ok();
    let result = ConnectionInfo {
        base_url: client.base_url().to_string(),
        version_info: serde_json::to_value(info).unwrap_or_default(),
        capabilities: serde_json::to_value(caps).unwrap_or_default(),
    };
    state.set_client(Some(client)).await;
    Ok(result)
}

#[tauri::command]
pub async fn disconnect(state: State<'_, AppState>) -> CommandResult<()> {
    state.set_client(None).await;
    state.log().log("usage", "disconnect");
    Ok(())
}

#[tauri::command]
pub async fn connection_status(state: State<'_, AppState>) -> CommandResult<bool> {
    Ok(state.is_connected().await)
}

/// Where the activity log is written, or `None` if logging is off.
#[tauri::command]
pub async fn log_file_path(state: State<'_, AppState>) -> CommandResult<Option<String>> {
    let log = state.log();
    Ok(log.is_enabled().then(|| log.path().display().to_string()))
}

/// Shows the activity log file in Finder / the file manager.
#[tauri::command]
pub async fn reveal_log_file(state: State<'_, AppState>) -> CommandResult<()> {
    let log = state.log();
    tauri_plugin_opener::reveal_item_in_dir(log.path())
        .map_err(|e| crate::error::CommandError::Sovd(e.to_string()))
}
