use std::time::Duration;

use serde::Serialize;
use sovd_client::{SovdClient, SovdClientBuilder};
use tauri::State;

use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

#[derive(Serialize)]
pub struct ConnectionInfo {
    /// The versioned base URI the app talks to, e.g. `http://host:7690/sovd/v1/`.
    pub base_url: String,
    /// Raw `version-info` body (ISO 17978-3 §7.4).
    pub version_info: serde_json::Value,
    /// The bearer token travels unencrypted (plain http to another host).
    pub token_in_clear: bool,
    /// What the top-level resource offers (components, apps, updates, ...).
    pub capabilities: serde_json::Value,
}

/// Client settings from the app settings: timeout and bearer token (the
/// saved server's own token when connecting to one).
fn builder(state: &AppState, server: Option<&str>) -> CommandResult<SovdClientBuilder> {
    let settings = state.settings();
    let settings = server
        .and_then(|n| settings.for_server(n).ok())
        .unwrap_or(settings);
    let tls = settings
        .tls()
        .map_err(|e| CommandError::Sovd(e.to_string()))?;
    let c = settings.connection;
    let mut b = SovdClient::builder().timeout(Duration::from_secs(c.timeout_secs.max(1)));
    if !tls.is_default() {
        b = b.http_client(tls.http_client()?);
    }
    Ok(match c.token.filter(|t| !t.is_empty()) {
        Some(t) => b.bearer_token(
            fft_core::secrets::resolve(&t)
                .map_err(|e| CommandError::Sovd(format!("token: {e}")))?,
        ),
        None => b,
    })
}

/// Connects like the CLI does: `url` is the server root (e.g. `.../sovd`) and
/// the SOVD version comes from its `version-info`. If that fails, `url` is
/// taken as the versioned base URI itself (e.g. `.../sovd/v1`). With
/// `server`, that saved server's token is used (`fft-sovd --server NAME`).
#[tauri::command]
pub async fn connect(
    state: State<'_, AppState>,
    base_url: String,
    server: Option<String>,
) -> CommandResult<ConnectionInfo> {
    let target = match &server {
        Some(n) => format!("{} ({n})", base_url.trim()),
        None => base_url.trim().to_owned(),
    };
    state
        .track("connect", &target, connect_inner(&state, base_url, server))
        .await
}

async fn connect_inner(
    state: &AppState,
    base_url: String,
    server: Option<String>,
) -> CommandResult<ConnectionInfo> {
    let url = base_url.trim().trim_end_matches('/').to_owned();
    let server = server.as_deref();
    let client = match SovdClient::discover(&url, builder(state, server)?).await {
        Ok(c) => c,
        Err(discover_err) => {
            let direct = builder(state, server)?.base_url(url.clone()).build()?;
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
    let has_token = {
        let s = state.settings();
        let s = server.and_then(|n| s.for_server(n).ok()).unwrap_or(s);
        s.connection.token.is_some_and(|t| !t.is_empty())
    };
    let result = ConnectionInfo {
        token_in_clear: sovd_client::tls::token_in_clear(client.base_url().as_str(), has_token),
        base_url: client.base_url().to_string(),
        version_info: serde_json::to_value(info).unwrap_or_default(),
        capabilities: serde_json::to_value(caps).unwrap_or_default(),
    };
    state.set_client(Some(client)).await;
    let mut settings = state.settings();
    // A saved server is remembered by name; only remember typed URLs.
    if server.is_none() && settings.connection.remember_last_url && settings.connection.url != url {
        settings.connection.url.clone_from(&url);
        // Not remembering the URL is no reason to fail the connection.
        let _ = settings.save();
        state.set_settings(settings);
    }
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

#[derive(Serialize)]
pub struct ActivityView {
    /// The log file, even when logging is off (older entries may be there).
    pub path: Option<String>,
    /// Whether the app is writing the log right now.
    pub enabled: bool,
    pub entries: Vec<fft_core::log_reader::LogEntry>,
}

/// The last `max` activity log entries matching the filter, oldest first
/// (`fft-sovd log show -n MAX [--source ..] [--category ..] [--grep ..]`).
#[tauri::command]
pub async fn read_activity(
    state: State<'_, AppState>,
    max: usize,
    sources: Vec<String>,
    categories: Vec<String>,
    contains: Option<String>,
) -> CommandResult<ActivityView> {
    let path = state.settings().logging.file();
    let enabled = state.log().is_enabled();
    let filter = fft_core::log_reader::LogFilter {
        sources,
        categories,
        contains: contains.filter(|c| !c.trim().is_empty()),
    };
    let entries = match &path {
        Some(p) => {
            let p = p.clone();
            tokio::task::spawn_blocking(move || {
                fft_core::log_reader::tail(&p, max.clamp(1, 2000), &filter)
            })
            .await
            .map_err(|e| crate::error::CommandError::Sovd(e.to_string()))?
            .map_err(|e| crate::error::CommandError::Sovd(format!("cannot read the log: {e}")))?
        }
        None => Vec::new(),
    };
    Ok(ActivityView {
        path: path.map(|p| p.display().to_string()),
        enabled,
        entries,
    })
}
