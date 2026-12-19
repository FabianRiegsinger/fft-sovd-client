//! Settings window (Cmd+, on macOS, Ctrl+, elsewhere). The same file is read
//! and written by `fft-sovd config`.

use fft_core::settings::{settings_file, Settings};
use serde::Serialize;
use tauri::State;

use crate::error::{CommandError, CommandResult};
use crate::state::{open_log, AppState};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsInfo {
    pub settings: Settings,
    /// Where they are stored.
    pub path: Option<String>,
    /// The activity log file that `logging.path` empty stands for.
    pub default_log_file: Option<String>,
}

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> CommandResult<SettingsInfo> {
    Ok(SettingsInfo {
        settings: state.settings(),
        path: settings_file().map(|p| p.display().to_string()),
        default_log_file: fft_core::paths::default_log_file().map(|p| p.display().to_string()),
    })
}

/// What was saved: tokens moved to the keyring come back as references.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Saved {
    pub settings: Settings,
    /// Tokens that stayed in plain text, and why.
    pub warnings: Vec<String>,
}

/// Saves and applies the settings: tokens move to the keyring, the activity
/// log is reopened at once, connection settings apply to the next connect.
#[tauri::command]
pub async fn save_settings(state: State<'_, AppState>, settings: Settings) -> CommandResult<Saved> {
    // The keyring can block (Secret Service over D-Bus, Keychain prompts).
    let (settings, warnings) = tauri::async_runtime::spawn_blocking(move || {
        let mut settings = settings;
        settings.save_secure().map(|(_, w)| (settings, w))
    })
    .await
    .map_err(|e| CommandError::Sovd(e.to_string()))?
    .map_err(|e| CommandError::Sovd(e.to_string()))?;
    for w in &warnings {
        state.log().log("usage", &format!("settings: {w}"));
    }
    let log_changed = state.settings().logging != settings.logging;
    if log_changed {
        state.set_log(open_log(&settings));
    }
    state.log().log("usage", "settings saved");
    state.set_settings(settings.clone());
    Ok(Saved { settings, warnings })
}

/// Puts every setting back to its default and returns them.
#[tauri::command]
pub async fn reset_settings(state: State<'_, AppState>) -> CommandResult<Settings> {
    // Saved servers are data, not preferences: keep them.
    let defaults = Settings {
        servers: state.settings().servers,
        ..Settings::default()
    };
    Ok(save_settings(state, defaults).await?.settings)
}
