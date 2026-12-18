use std::time::Duration;

use serde::Serialize;
use sovd_client::SovdClient;
use tauri::State;

use crate::{error::CommandResult, state::AppState};

#[derive(Serialize)]
pub struct ConnectionInfo {
    pub base_url: String,
    /// Raw `version-info` body (ISO 17978-3 §7.4).
    pub version_info: serde_json::Value,
}

/// Builds a client for `base_url`, checks it by reading `version-info`,
/// and keeps it for later commands.
#[tauri::command]
pub async fn connect(
    state: State<'_, AppState>,
    base_url: String,
) -> CommandResult<ConnectionInfo> {
    let client = SovdClient::builder()
        .base_url(base_url.clone())
        .timeout(Duration::from_secs(10))
        .build()?;
    let info = client.version_info().await?;
    let version_info = serde_json::to_value(info).unwrap_or_default();
    state.set_client(Some(client)).await;
    Ok(ConnectionInfo {
        base_url,
        version_info,
    })
}

#[tauri::command]
pub async fn disconnect(state: State<'_, AppState>) -> CommandResult<()> {
    state.set_client(None).await;
    Ok(())
}

#[tauri::command]
pub async fn connection_status(state: State<'_, AppState>) -> CommandResult<bool> {
    Ok(state.is_connected().await)
}
