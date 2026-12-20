//! One flash per ECU across processes: the app, the CLI and scripts take an
//! exclusive lock file per server and target before flashing. The operating
//! system drops the lock when the process ends, so a crash leaves none behind.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;

use sovd_client::flash::{FlashError, FlashEvent, FlashStage};

use crate::paths::APP_IDENTIFIER;

/// Why a lock was not taken.
#[derive(Debug, thiserror::Error)]
pub enum LockError {
    #[error("{target} on {server} is already being flashed by another fft-sovd process{}", holder.as_ref().map_or_else(String::new, |h| format!(" ({h})")))]
    Busy {
        server: String,
        target: String,
        holder: Option<String>,
    },
    #[error("cannot create the flash lock {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

/// Held while flashing; dropping it releases the lock.
#[derive(Debug)]
pub struct FlashLock {
    _file: File,
    path: PathBuf,
}

impl FlashLock {
    /// Where the lock file is.
    #[must_use]
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }
}

/// Folder for lock files: `FFT_SOVD_LOCK_DIR`, else the user's local data
/// folder, else the temp folder.
#[must_use]
pub fn lock_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("FFT_SOVD_LOCK_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(d);
    }
    dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join(APP_IDENTIFIER)
        .join("locks")
}

/// `host_port` of a URL, or the whole text when it does not parse.
fn server_key(base_url: &str) -> String {
    url::Url::parse(base_url.trim()).map_or_else(
        |_| base_url.trim().to_owned(),
        |u| {
            format!(
                "{}_{}",
                u.host_str().unwrap_or("local"),
                u.port_or_known_default().unwrap_or(0)
            )
        },
    )
}

fn safe(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Takes the lock for flashing `target` on the server at `base_url`.
///
/// # Errors
/// [`LockError::Busy`] when another process holds it, [`LockError::Io`]
/// when the lock file cannot be created.
pub fn acquire(base_url: &str, target: &str) -> Result<FlashLock, LockError> {
    acquire_in(&lock_dir(), base_url, target)
}

/// [`acquire`] with the lock files in `dir`.
///
/// # Errors
/// See [`acquire`].
pub fn acquire_in(
    dir: &std::path::Path,
    base_url: &str,
    target: &str,
) -> Result<FlashLock, LockError> {
    let server = server_key(base_url);
    let path = dir.join(format!("{}--{}.lock", safe(&server), safe(target.trim())));
    let io = |source| LockError::Io {
        path: path.clone(),
        source,
    };
    std::fs::create_dir_all(dir).map_err(io)?;
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(io)?;
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            let mut holder = String::new();
            // Best effort: Windows does not let others read a locked file.
            let _ = file.read_to_string(&mut holder);
            return Err(LockError::Busy {
                server: base_url.trim().to_owned(),
                target: target.trim().to_owned(),
                holder: Some(holder.trim().to_owned()).filter(|h| !h.is_empty()),
            });
        }
        Err(TryLockError::Error(e)) => return Err(io(e)),
    }
    // Who holds it, for the message another process shows.
    let _ = file.set_len(0);
    let _ = file.seek(SeekFrom::Start(0));
    let _ = write!(
        file,
        "process {} since {}",
        std::process::id(),
        crate::activity::timestamp(std::time::SystemTime::now())
    );
    let _ = file.flush();
    Ok(FlashLock { _file: file, path })
}

/// [`sovd_client::flash::run_flash`] holding the lock for the plan's
/// target. When another process holds it, nothing is sent and the flow ends
/// with [`FlashError::Busy`], reported as a `failed` event like any failure.
///
/// # Errors
/// See [`sovd_client::flash::run_flash`].
pub async fn run_flash_locked(
    client: &sovd_client::SovdClient,
    plan: &sovd_client::flash::FlashPlan,
    cancel: tokio_util::sync::CancellationToken,
    on_event: sovd_client::flash::EventSink,
) -> Result<String, FlashError> {
    let lock = match acquire(client.base_url().as_str(), &plan.target_entity) {
        Ok(l) => l,
        Err(e) => {
            let err = match e {
                LockError::Busy { .. } => FlashError::Busy(e.to_string()),
                LockError::Io { source, .. } => FlashError::Package(source),
            };
            on_event(FlashEvent {
                stage: FlashStage::Failed,
                overall_percent: 0.0,
                stage_percent: None,
                message: Some(err.to_string()),
                bytes_sent: None,
                bytes_total: None,
                entities: Vec::new(),
                update_id: None,
                elapsed_ms: 0,
                detail: None,
            });
            return Err(err);
        }
    };
    let r = sovd_client::flash::run_flash(client, plan, cancel, on_event).await;
    drop(lock);
    r
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn second_lock_on_the_same_target_is_refused_until_released() {
        let dir = tempfile::tempdir().unwrap();
        let a = acquire_in(dir.path(), "http://10.0.0.5:7690/sovd/v1/", "bcm").unwrap();
        let e = acquire_in(dir.path(), "http://10.0.0.5:7690/sovd", "bcm").unwrap_err();
        assert!(matches!(e, LockError::Busy { .. }), "{e}");
        assert!(e.to_string().contains("already being flashed"), "{e}");
        // Other target or other server: fine.
        let _b = acquire_in(dir.path(), "http://10.0.0.5:7690/sovd", "tcu").unwrap();
        let _c = acquire_in(dir.path(), "http://10.0.0.6:7690/sovd", "bcm").unwrap();
        drop(a);
        let _again = acquire_in(dir.path(), "http://10.0.0.5:7690/sovd", "bcm").unwrap();
    }
}
