//! Where the app and the CLI keep their files. The directories match what
//! Tauri uses for the app identifier, so both find the same files.

use std::path::PathBuf;

/// The desktop app's bundle identifier (`tauri.conf.json`).
pub const APP_IDENTIFIER: &str = "dev.fft.sovd-client";

/// Name of the activity log file inside [`log_dir`].
pub const LOG_FILE_NAME: &str = "fft-sovd-client.log";

/// Settings directory: `~/.config/dev.fft.sovd-client` on Linux,
/// `~/Library/Application Support/dev.fft.sovd-client` on macOS,
/// `%APPDATA%\dev.fft.sovd-client` on Windows.
#[must_use]
pub fn config_dir() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join(APP_IDENTIFIER))
}

/// Log directory: `~/Library/Logs/dev.fft.sovd-client` on macOS,
/// `~/.local/share/dev.fft.sovd-client/logs` on Linux,
/// `%LOCALAPPDATA%\dev.fft.sovd-client\logs` on Windows.
#[must_use]
pub fn log_dir() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        dirs::home_dir().map(|h| h.join("Library/Logs").join(APP_IDENTIFIER))
    } else {
        dirs::data_local_dir().map(|d| d.join(APP_IDENTIFIER).join("logs"))
    }
}

/// The default activity log file.
#[must_use]
pub fn default_log_file() -> Option<PathBuf> {
    log_dir().map(|d| d.join(LOG_FILE_NAME))
}
