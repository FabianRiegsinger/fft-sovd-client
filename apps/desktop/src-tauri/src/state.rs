use std::future::Future;
use std::sync::Arc;
use std::time::Instant;

use fft_core::activity::ActivityLog;
use sovd_client::SovdClient;
use tokio::sync::RwLock;

use crate::error::{CommandError, CommandResult};

pub struct AppState {
    client: RwLock<Option<SovdClient>>,
    log: std::sync::RwLock<Arc<ActivityLog>>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            client: RwLock::default(),
            log: std::sync::RwLock::new(Arc::new(open_default_log())),
        }
    }
}

/// The shared activity log file, or a disabled log if it cannot be opened.
fn open_default_log() -> ActivityLog {
    fft_core::paths::default_log_file()
        .and_then(|p| ActivityLog::open(p, "app").ok())
        .unwrap_or_else(ActivityLog::disabled)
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

    pub async fn is_connected(&self) -> bool {
        self.client.read().await.is_some()
    }

    /// The activity log (usage, flashing, profiles).
    pub fn log(&self) -> Arc<ActivityLog> {
        self.log
            .read()
            .map_or_else(|_| Arc::new(ActivityLog::disabled()), |l| Arc::clone(&l))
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
