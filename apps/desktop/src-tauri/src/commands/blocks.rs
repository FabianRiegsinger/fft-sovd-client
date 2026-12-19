//! Block sets: a folder or `.tar.gz` of hex files, one per flash block
//! ([`fft_core::blockset`]). `blocks_open` maps the files to blocks and
//! returns the mapping and the batch plan the Batch card runs with
//! `batch_start`. The open set is kept here so an unpacked archive stays on
//! disk until another set is opened or the app quits.

use std::path::PathBuf;
use std::sync::Mutex;

use fft_core::batch::BatchPlan;
use fft_core::blockset::{BlockRules, BlockSet};
use serde::Serialize;
use tauri::State;

use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

/// The open block set, if any.
#[derive(Default)]
pub struct BlockSetState(Mutex<Option<BlockSet>>);

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct OpenedBlocks<'a> {
    set: &'a BlockSet,
    /// One step per recognized block, in block order. Only run it when
    /// `set.problems` is empty.
    plan: &'a BatchPlan,
}

/// Opens a folder or archive for `target` and maps its files to blocks.
/// `pattern` overrides the `flash.blockPattern` setting when not empty.
#[tauri::command]
pub async fn blocks_open(
    state: State<'_, AppState>,
    blocks: State<'_, BlockSetState>,
    path: PathBuf,
    target: String,
    pattern: Option<String>,
) -> CommandResult<serde_json::Value> {
    let settings = state.settings();
    let mut rules = BlockRules::from_settings(&settings.flash);
    if let Some(p) = pattern.filter(|p| !p.trim().is_empty()) {
        rules.pattern = Some(p);
    }
    let template = settings.flash.block_target.clone();
    // Unpacking can take a moment; keep it off the main thread.
    let opened = tauri::async_runtime::spawn_blocking(move || {
        let mut set = BlockSet::open(&path, &rules)?;
        set.assign(&target, &template);
        let plan = set.plan(&target);
        Ok::<_, fft_core::blockset::BlockSetError>((set, plan))
    })
    .await
    .map_err(|e| CommandError::Sovd(e.to_string()))?
    .map_err(|e| CommandError::Sovd(e.to_string()))?;
    let (set, plan) = opened;
    let log = state.log();
    log.log(
        "usage",
        &format!(
            "opened blocks {} ({} files, {} problems)",
            set.source.display(),
            set.files.len(),
            set.problems.len()
        ),
    );
    log.log(
        "flash",
        &format!(
            "block mapping: {}",
            set.files
                .iter()
                .map(|f| format!("{}={}", f.block.as_deref().unwrap_or("?"), f.name))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    );
    let view = serde_json::to_value(OpenedBlocks {
        set: &set,
        plan: &plan,
    })
    .map_err(|e| CommandError::Sovd(e.to_string()))?;
    // Keep the set (and its unpacked files) for the run; the old one goes.
    if let Ok(mut open) = blocks.0.lock() {
        *open = Some(set);
    }
    Ok(view)
}

/// `"dir"`, `"file"` or `"missing"`, so a dropped path can be routed.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri hands commands owned arguments
pub fn path_kind(path: PathBuf) -> &'static str {
    match std::fs::metadata(&path) {
        Ok(m) if m.is_dir() => "dir",
        Ok(_) => "file",
        Err(_) => "missing",
    }
}
