//! Flashing: start and cancel a run of [`sovd_client::flash::run_flash`].
//! Progress goes to the frontend as `sovd://updates/progress` events, each
//! carrying a [`FlashEvent`]. The last event of a run is always `completed`,
//! `failed` or `cancelled`.

use std::sync::Arc;

use sovd_client::flash::{software_version, FlashEvent, FlashPlan};
use sovd_client::EntityRef;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

pub const FLASH_PROGRESS_EVENT: &str = "sovd://updates/progress";

/// The running flash, if any. One at a time: SOVD servers reject a second
/// active update anyway.
#[derive(Default)]
pub struct FlashState {
    pub(crate) running: Mutex<Option<CancellationToken>>,
}

impl FlashState {
    /// Claims the one run; an error while another is going.
    pub(crate) async fn begin(&self) -> CommandResult<CancellationToken> {
        let mut running = self.running.lock().await;
        if running.is_some() {
            return Err(CommandError::Sovd("A flash is already running".into()));
        }
        Ok(running.insert(CancellationToken::new()).clone())
    }
}

/// Starts flashing `plan` in the background and returns at once.
#[tauri::command]
pub async fn flash_start(
    app: AppHandle,
    state: State<'_, AppState>,
    flash: State<'_, FlashState>,
    plan: FlashPlan,
) -> CommandResult<()> {
    let client = state.client().await?;

    let cancel = flash.begin().await?;

    let emitter = app.clone();
    let log = state.log();
    log.log(
        "usage",
        &format!(
            "flash {} -> {} ({:?})",
            plan.package.display(),
            plan.target_entity,
            plan.mode
        ),
    );
    let sink = Arc::new(move |event: FlashEvent| {
        log.flash_event(&event);
        // Nothing to do if the window is gone.
        let _ = emitter.emit(FLASH_PROGRESS_EVENT, event);
    });

    tauri::async_runtime::spawn(async move {
        // run_flash reports its own outcome as the final event.
        let _ = fft_core::flash_lock::run_flash_locked(&client, &plan, cancel, sink).await;
        *app.state::<FlashState>().running.lock().await = None;
    });
    Ok(())
}

/// Stops polling the running flash. The server may still finish the update:
/// SOVD has no call to abort one that is executing.
#[tauri::command]
pub async fn flash_cancel(flash: State<'_, FlashState>) -> CommandResult<()> {
    // The entry stays until the run ends, so no second flash starts while
    // this one winds down.
    if let Some(token) = flash.running.lock().await.as_ref() {
        token.cancel();
    }
    Ok(())
}

/// The software version a component reports (`sw.version`), or `None` if it
/// does not expose one. Shown before and after flashing.
#[tauri::command]
pub async fn component_software_version(
    state: State<'_, AppState>,
    component: String,
) -> CommandResult<Option<String>> {
    state
        .track("sw-version", &format!("components/{component}"), async {
            let client = state.client().await?;
            Ok(software_version(&client, &EntityRef::component(&component)).await?)
        })
        .await
}

/// Size, SHA-256 and Intel HEX check of a package, shown before flashing
/// (`fft-sovd flash --dry-run`).
#[tauri::command]
pub async fn package_info(path: String) -> CommandResult<fft_core::package::PackageInfo> {
    tokio::task::spawn_blocking(move || fft_core::package::inspect(std::path::Path::new(&path)))
        .await
        .map_err(|e| CommandError::Sovd(e.to_string()))?
        .map_err(|e| CommandError::Sovd(format!("cannot read the package: {e}")))
}
