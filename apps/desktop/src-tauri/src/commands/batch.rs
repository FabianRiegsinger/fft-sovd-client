//! Batch flashing: open, save and run a plan of [`fft_core::batch`]. A run
//! shares [`FlashState`] with single flashes, so only one runs at a time.
//! Progress goes to the frontend as `sovd://batch` events, each carrying a
//! [`BatchEvent`]; the last one is always `finished`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use fft_core::batch::{run_batch, BatchEvent, BatchPlan};
use serde::Deserialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio_util::sync::CancellationToken;

use crate::commands::flash::FlashState;
use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

pub const BATCH_EVENT: &str = "sovd://batch";

#[allow(clippy::needless_pass_by_value)] // used as map_err(plan_error)
fn plan_error(e: fft_core::batch::BatchError) -> CommandError {
    CommandError::Sovd(e.to_string())
}

/// Reads a plan file; package paths come back absolute.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri hands commands owned arguments
pub fn batch_open(path: PathBuf) -> CommandResult<BatchPlan> {
    BatchPlan::open(&path).map_err(plan_error)
}

/// Writes a plan file; packages next to it are stored relative.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri hands commands owned arguments
pub fn batch_save(path: PathBuf, plan: BatchPlan) -> CommandResult<()> {
    plan.save(&path).map_err(plan_error)
}

/// Where uploads and updates go when neither the step nor the plan says;
/// the frontend passes the active server's targets.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Targets {
    upload_to: Option<String>,
    updates_on: Option<String>,
}

/// Checks every step and starts the run in the background; returns at once.
#[tauri::command]
pub async fn batch_start(
    app: AppHandle,
    state: State<'_, AppState>,
    flash: State<'_, FlashState>,
    plan: BatchPlan,
    targets: Option<Targets>,
) -> CommandResult<()> {
    let mut settings = state.settings();
    if let Some(t) = targets {
        if let Some(u) = t.upload_to {
            settings.flash.upload_to = u;
        }
        if let Some(u) = t.updates_on {
            settings.flash.updates_on = u;
        }
    }
    let plans = plan.resolve(Path::new(""), &settings).map_err(plan_error)?;
    let client = state.client().await?;
    let cancel = {
        let mut running = flash.running.lock().await;
        if running.is_some() {
            return Err(CommandError::Sovd("A flash is already running".into()));
        }
        let token = CancellationToken::new();
        *running = Some(token.clone());
        token
    };

    let expect: Vec<Option<String>> = plan
        .steps
        .iter()
        .map(|s| s.expect_version.clone())
        .collect();
    let log = state.log();
    log.log(
        "usage",
        &format!(
            "batch {} ({} steps)",
            plan.name.as_deref().unwrap_or("unnamed"),
            plans.len()
        ),
    );
    let emitter = app.clone();
    let sink = Arc::new(move |event: BatchEvent| {
        match &event {
            BatchEvent::Progress { event, .. } => log.flash_event(event),
            BatchEvent::StepStarted {
                index,
                total,
                target,
                package,
                ..
            } => log.log(
                "flash",
                &format!(
                    "batch step {}/{total}: {target} <- {package}",
                    index.saturating_add(1)
                ),
            ),
            BatchEvent::StepFinished { result } => log.log(
                "flash",
                &format!(
                    "batch step {} {:?}: {}",
                    result.target,
                    result.status,
                    result.error.as_deref().unwrap_or("")
                ),
            ),
            BatchEvent::Finished { report } => log.log(
                "profile",
                &format!("batch done in {} ms, ok={}", report.elapsed_ms, report.ok()),
            ),
        }
        // Nothing to do if the window is gone.
        let _ = emitter.emit(BATCH_EVENT, event);
    });
    let versions = fft_core::batch::VersionPolicy {
        check: settings.flash.check_version,
        require_change: settings.flash.require_version_change,
    };
    let continue_on_error = plan.continue_on_error;
    tauri::async_runtime::spawn(async move {
        run_batch(
            &client,
            &plans,
            &expect,
            continue_on_error,
            versions,
            cancel,
            sink,
        )
        .await;
        *app.state::<FlashState>().running.lock().await = None;
    });
    Ok(())
}
