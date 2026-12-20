use std::future::Future;
use std::sync::Arc;
use std::time::Instant;

use fft_core::activity::ActivityLog;
use fft_core::settings::{Settings, SettingsError};
use sovd_client::SovdClient;
use tokio::sync::RwLock;

use crate::error::{CommandError, CommandResult};

pub struct AppState {
    client: RwLock<Option<SovdClient>>,
    log: std::sync::RwLock<Arc<ActivityLog>>,
    settings: std::sync::RwLock<Settings>,
}

impl Default for AppState {
    fn default() -> Self {
        // A broken settings file must not keep the app from starting. Move it
        // aside first, so the next save does not overwrite the user's servers.
        let mut moved = None;
        let settings = Settings::load().unwrap_or_else(|e| {
            if let SettingsError::Parse { path, .. } = &e {
                let mut aside = path.clone().into_os_string();
                aside.push(".broken");
                if std::fs::rename(path, &aside).is_ok() {
                    moved = Some(format!("{e}; moved it to {}", aside.to_string_lossy()));
                }
            }
            Settings::default()
        });
        let log = open_log(&settings);
        if let Some(m) = moved {
            log.log("settings", &m);
        }
        Self {
            client: RwLock::default(),
            log: std::sync::RwLock::new(Arc::new(log)),
            settings: std::sync::RwLock::new(settings),
        }
    }
}

/// The activity log the settings ask for, or a disabled log if logging is
/// off or the file cannot be opened.
pub fn open_log(settings: &Settings) -> ActivityLog {
    let l = &settings.logging;
    if !l.enabled {
        return ActivityLog::disabled();
    }
    l.file()
        .and_then(|p| ActivityLog::open(p, "app").ok())
        .map_or_else(ActivityLog::disabled, |log| log.with_details(l.details))
}

impl AppState {
    pub async fn set_client(&self, client: Option<SovdClient>) {
        *self.client.write().await = client;
    }

    /// Clone of the connected client; cheap because `SovdClient` is a handle.
    pub async fn client(&self) -> CommandResult<SovdClient> {
        self.client
            .read()
            .await
            .clone()
            .ok_or(CommandError::NotConnected)
    }

    /// The activity log (usage, flashing, profiles).
    pub fn log(&self) -> Arc<ActivityLog> {
        self.log
            .read()
            .map_or_else(|_| Arc::new(ActivityLog::disabled()), |l| Arc::clone(&l))
    }

    /// Swaps the activity log, e.g. when the settings change.
    pub fn set_log(&self, log: ActivityLog) {
        if let Ok(mut l) = self.log.write() {
            *l = Arc::new(log);
        }
    }

    pub fn settings(&self) -> Settings {
        self.settings
            .read()
            .map_or_else(|_| Settings::default(), |s| s.clone())
    }

    pub fn set_settings(&self, settings: Settings) {
        if let Ok(mut s) = self.settings.write() {
            *s = settings;
        }
    }

    /// Runs `f` and writes one usage line: action, target, time, result.
    pub async fn track<T>(
        &self,
        action: &str,
        target: &str,
        f: impl Future<Output = CommandResult<T>>,
    ) -> CommandResult<T> {
        let started = Instant::now();
        let result = f.await;
        let error = result.as_ref().err().map(ToString::to_string);
        self.log().usage(
            action,
            target,
            started.elapsed(),
            error.as_deref().map_or(Ok(()), Err),
        );
        result
    }
}
