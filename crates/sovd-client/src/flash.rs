//! The end-to-end flashing flow: upload a package, register it as an update,
//! run prepare and execute, and poll the status until done.
//!
//! [`run_flash`] reports every step as a [`FlashEvent`], which the desktop app
//! forwards to the UI. It does not depend on Tauri.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

use crate::updates::{
    EntityProgress, UpdateManifest, UpdatePhase, UpdateState, UpdateStatus, UpdateTarget,
    UploadError,
};
use crate::{EntityRef, Error, SovdClient};

/// How the server should run the update.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum FlashMode {
    /// `prepare`, wait for it, then `execute`. Works with every package.
    #[default]
    Stepwise,
    /// One `automated` call. Only for packages the server marks `automated`.
    Automated,
}

/// Everything needed to flash one package.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlashPlan {
    /// The package file on this machine.
    pub package: PathBuf,
    /// The entity whose bulk-data store receives the file. In OpenSOVD this is
    /// the app or component that owns the update provider.
    pub upload_to: EntityRef,
    /// Bulk-data category to upload into. OpenSOVD's example uses `updates`.
    #[serde(default = "default_category")]
    pub category: String,
    /// Id for the bulk-data file and the update package. Defaults to the file
    /// name plus a time stamp, so flashing the same file again gets a new id.
    #[serde(default)]
    pub update_id: Option<String>,
    /// Display name for the update. Defaults to the package file name.
    #[serde(default)]
    pub update_name: Option<String>,
    /// The entity the package is flashed to (the target ECU / component id).
    pub target_entity: String,
    /// Where the `updates` collection lives. `None` is vehicle level (`/updates`).
    #[serde(default)]
    pub updates_entity: Option<EntityRef>,
    #[serde(default)]
    pub mode: FlashMode,
    /// Time between status polls, in milliseconds.
    #[serde(default = "default_poll_ms")]
    pub poll_interval_ms: u64,
    /// Give up on a phase after this many seconds without reaching a final state.
    #[serde(default)]
    pub phase_timeout_secs: Option<u64>,
}

fn default_category() -> String {
    "updates".into()
}
fn default_poll_ms() -> u64 {
    1000
}

/// The step the flow is in.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum FlashStage {
    Hashing,
    Uploading,
    Registering,
    Preparing,
    Executing,
    Completed,
    Failed,
    Cancelled,
}

/// One progress report, sent whenever something changes.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FlashEvent {
    pub stage: FlashStage,
    /// Whole flow, 0 to 100. Stage weights are a guess, see [`overall`].
    pub overall_percent: f32,
    /// Progress within the stage, 0 to 100, when known.
    pub stage_percent: Option<f32>,
    /// What the server or the flow says it is doing.
    pub message: Option<String>,
    pub bytes_sent: Option<u64>,
    pub bytes_total: Option<u64>,
    /// Per-ECU progress, when the server reports it.
    #[serde(default)]
    pub entities: Vec<EntityProgress>,
    /// The registered update id, once known.
    pub update_id: Option<String>,
    /// Milliseconds since the flow started.
    #[serde(default)]
    pub elapsed_ms: u64,
    /// A verbose, technical line for logs (requests, hashes, timings, status
    /// changes). Events that carry one only add to the log: their progress
    /// fields repeat the last known values.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// How the flow ended, when it did not succeed.
#[derive(Debug, thiserror::Error)]
pub enum FlashError {
    #[error("{stage:?} failed: {source}")]
    Request {
        stage: FlashStage,
        #[source]
        source: Error,
    },
    #[error("the server reported the {phase:?} phase as failed: {message}")]
    PhaseFailed { phase: UpdatePhase, message: String },
    #[error("the {phase:?} phase did not finish within {secs} s")]
    Timeout { phase: UpdatePhase, secs: u64 },
    #[error("an update with id {0:?} is already registered on the server; use another update id")]
    UpdateExists(String),
    #[error("cancelled; the server may still be running the update")]
    Cancelled,
    #[error("could not read the package: {0}")]
    Package(#[from] std::io::Error),
}

pub type EventSink = Arc<dyn Fn(FlashEvent) + Send + Sync>;

// GUESS: share of the whole flow each stage gets in the overall bar. The
// spec says nothing about this; tune once we flash real packages.
const W_UPLOAD: (f32, f32) = (0.0, 30.0);
const W_REGISTER: (f32, f32) = (30.0, 32.0);
const W_PREPARE: (f32, f32) = (32.0, 60.0);
const W_EXECUTE: (f32, f32) = (60.0, 100.0);

/// Maps a stage-local percent into the overall 0 to 100 range.
#[must_use]
pub fn overall(range: (f32, f32), stage_percent: f32) -> f32 {
    let p = stage_percent.clamp(0.0, 100.0);
    range.0 + (range.1 - range.0) * p / 100.0
}

struct Reporter {
    sink: EventSink,
    update_id: Option<String>,
    started: Instant,
}

fn millis(since: Instant) -> u64 {
    u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// `1.234 s`
fn secs(d: Duration) -> String {
    format!("{:.3} s", d.as_secs_f64())
}

impl Reporter {
    /// A log-only event: `text` in `detail`, progress as given.
    fn detail(&self, stage: FlashStage, overall_percent: f32, text: impl Into<String>) {
        (self.sink)(FlashEvent {
            stage,
            overall_percent,
            stage_percent: None,
            message: None,
            bytes_sent: None,
            bytes_total: None,
            entities: Vec::new(),
            update_id: self.update_id.clone(),
            elapsed_ms: millis(self.started),
            detail: Some(text.into()),
        });
    }

    fn emit(
        &self,
        stage: FlashStage,
        overall_percent: f32,
        stage_percent: Option<f32>,
        message: Option<String>,
    ) {
        (self.sink)(FlashEvent {
            stage,
            overall_percent,
            stage_percent,
            message,
            bytes_sent: None,
            bytes_total: None,
            entities: Vec::new(),
            update_id: self.update_id.clone(),
            elapsed_ms: millis(self.started),
            detail: None,
        });
    }
}

/// Runs the whole flow. Every step is reported to `on_event`; the last event is
/// always `Completed`, `Failed` or `Cancelled`.
///
/// # Errors
/// The [`FlashError`] that ended the flow; it was also sent as the last event.
pub async fn run_flash(
    client: &SovdClient,
    plan: &FlashPlan,
    cancel: CancellationToken,
    on_event: EventSink,
) -> Result<String, FlashError> {
    let mut rep = Reporter {
        sink: on_event,
        update_id: None,
        started: Instant::now(),
    };
    let result = run_inner(client, plan, &cancel, &mut rep).await;
    let total = secs(rep.started.elapsed());
    match &result {
        Ok(_) => rep.detail(
            FlashStage::Executing,
            100.0,
            format!("Flow finished after {total}"),
        ),
        Err(e) => rep.detail(
            FlashStage::Executing,
            0.0,
            format!("Flow stopped after {total}: {e}"),
        ),
    }
    match &result {
        Ok(_) => rep.emit(
            FlashStage::Completed,
            100.0,
            Some(100.0),
            Some("Update completed".into()),
        ),
        Err(FlashError::Cancelled) => rep.emit(
            FlashStage::Cancelled,
            0.0,
            None,
            Some(FlashError::Cancelled.to_string()),
        ),
        Err(e) => rep.emit(FlashStage::Failed, 0.0, None, Some(e.to_string())),
    }
    result
}

#[allow(
    clippy::too_many_lines,
    reason = "one linear flow reads best in one place"
)]
async fn run_inner(
    client: &SovdClient,
    plan: &FlashPlan,
    cancel: &CancellationToken,
    rep: &mut Reporter,
) -> Result<String, FlashError> {
    let upload_to = &plan.upload_to;
    let updates_entity = plan.updates_entity.clone();
    let file_name = plan
        .package
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("package.bin")
        .to_owned();
    let id = plan
        .update_id
        .clone()
        .unwrap_or_else(|| unique_id(&file_name));

    // 1. Hash the package for the manifest's file_signature.
    rep.emit(
        FlashStage::Hashing,
        0.0,
        None,
        Some(format!("Checking {file_name}")),
    );
    rep.detail(
        FlashStage::Hashing,
        0.0,
        format!(
            "Plan: package {}, target {}, upload to {}/bulk-data/{}, updates on {}, mode {:?}, update id {id}",
            plan.package.display(),
            plan.target_entity,
            upload_to.segments().join("/"),
            plan.category,
            updates_entity
                .as_ref()
                .map_or_else(|| "vehicle level".to_owned(), |e| e.segments().join("/")),
            plan.mode,
        ),
    );
    rep.detail(
        FlashStage::Hashing,
        0.0,
        format!("Server base URI {}", client.base_url()),
    );
    let t = Instant::now();
    let (size, digest) = sha256_file(&plan.package).await?;
    rep.detail(
        FlashStage::Hashing,
        0.0,
        format!(
            "Package is {size} bytes, SHA-256 {digest} (hashed in {})",
            secs(t.elapsed())
        ),
    );
    check_cancel(cancel)?;

    // 2. Upload to bulk data, with byte progress.
    let sink = Arc::clone(&rep.sink);
    let started = rep.started;
    let progress: crate::updates::UploadProgress = Arc::new(move |sent, total| {
        // Precision loss is fine: this only drives a progress bar.
        #[allow(clippy::cast_precision_loss)]
        let pct = if total == 0 {
            100.0
        } else {
            sent as f32 * 100.0 / total as f32
        };
        sink(FlashEvent {
            stage: FlashStage::Uploading,
            overall_percent: overall(W_UPLOAD, pct),
            stage_percent: Some(pct),
            message: Some("Uploading package".into()),
            bytes_sent: Some(sent),
            bytes_total: Some(total),
            entities: Vec::new(),
            update_id: None,
            elapsed_ms: millis(started),
            detail: None,
        });
    });
    rep.emit(
        FlashStage::Uploading,
        0.0,
        Some(0.0),
        Some("Uploading package".into()),
    );
    rep.detail(
        FlashStage::Uploading,
        0.0,
        format!(
            "POST {}{}/bulk-data/{} ({size} bytes, application/octet-stream)",
            client.base_url(),
            upload_to.segments().join("/"),
            plan.category
        ),
    );
    let t = Instant::now();
    let upload = client.upload_bulk_data_file(
        upload_to,
        &plan.category,
        &plan.package,
        Some(&id),
        Some(progress),
    );
    let bulk = tokio::select! {
        r = upload => r.map_err(|e| match e {
            UploadError::Io(e) => FlashError::Package(e),
            UploadError::Sovd(source) => FlashError::Request { stage: FlashStage::Uploading, source },
        })?,
        () = cancel.cancelled() => return Err(FlashError::Cancelled),
    };
    let took = t.elapsed();
    // Precision loss is fine for a throughput figure.
    #[allow(clippy::cast_precision_loss)]
    let rate = size as f64 / took.as_secs_f64().max(0.001) / 1_000_000.0;
    rep.detail(
        FlashStage::Uploading,
        overall(W_UPLOAD, 100.0),
        format!(
            "Uploaded in {} ({rate:.2} MB/s), stored as {}",
            secs(took),
            bulk.uri()
        ),
    );

    // 3. Register the update package.
    rep.emit(
        FlashStage::Registering,
        overall(W_REGISTER, 0.0),
        None,
        Some("Registering update".into()),
    );
    let manifest = UpdateManifest {
        id: Some(id.clone()),
        update_name: plan
            .update_name
            .clone()
            .unwrap_or_else(|| file_name.clone()),
        size,
        automated: (plan.mode == FlashMode::Automated).then_some(true),
        notes: None,
        updated_components: Some(vec![plan.target_entity.clone()]),
        targets: vec![UpdateTarget {
            entity: plan.target_entity.clone(),
            file: bulk.uri(),
            // GUESS: "sha256:<hex>" mirrors the OpenSOVD example manifest
            // ("sha256:..."). Real ECUs need a vendor signature here.
            file_signature: format!("sha256:{digest}"),
            routine: None,
            routine_signature: None,
        }],
    };
    let updates_path = updates_entity
        .as_ref()
        .map_or_else(String::new, |e| format!("{}/", e.segments().join("/")));
    rep.detail(
        FlashStage::Registering,
        overall(W_REGISTER, 0.0),
        format!(
            "POST {}{updates_path}updates manifest {}",
            client.base_url(),
            serde_json::to_string(&manifest).unwrap_or_default()
        ),
    );
    let t = Instant::now();
    let update_id = client
        .register_update(updates_entity.as_ref(), &manifest)
        .await
        .map_err(|source| {
            if source.status() == Some(reqwest::StatusCode::CONFLICT) {
                FlashError::UpdateExists(id.clone())
            } else {
                FlashError::Request {
                    stage: FlashStage::Registering,
                    source,
                }
            }
        })?;
    rep.update_id = Some(update_id.clone());
    rep.detail(
        FlashStage::Registering,
        overall(W_REGISTER, 0.0),
        format!("Registered as {update_id} in {}", secs(t.elapsed())),
    );
    rep.emit(
        FlashStage::Registering,
        overall(W_REGISTER, 100.0),
        None,
        Some(format!("Registered as {update_id}")),
    );
    check_cancel(cancel)?;

    // 4. Prepare and execute, or one automated run.
    let poll = Duration::from_millis(plan.poll_interval_ms.max(100));
    let timeout = plan.phase_timeout_secs;
    match plan.mode {
        FlashMode::Stepwise => {
            rep.detail(
                FlashStage::Preparing,
                overall(W_PREPARE, 0.0),
                format!(
                    "PUT {}{updates_path}updates/{update_id}/prepare",
                    client.base_url()
                ),
            );
            let t = Instant::now();
            client
                .prepare_update(updates_entity.as_ref(), &update_id)
                .await
                .map_err(|source| FlashError::Request {
                    stage: FlashStage::Preparing,
                    source,
                })?;
            wait_for_phase(
                client,
                updates_entity.as_ref(),
                &update_id,
                UpdatePhase::Prepare,
                poll,
                timeout,
                cancel,
                rep,
            )
            .await?;
            rep.detail(
                FlashStage::Preparing,
                overall(W_PREPARE, 100.0),
                format!("Prepare phase took {}", secs(t.elapsed())),
            );
            rep.detail(
                FlashStage::Executing,
                overall(W_EXECUTE, 0.0),
                format!(
                    "PUT {}{updates_path}updates/{update_id}/execute",
                    client.base_url()
                ),
            );
            let t = Instant::now();
            client
                .execute_update(updates_entity.as_ref(), &update_id)
                .await
                .map_err(|source| FlashError::Request {
                    stage: FlashStage::Executing,
                    source,
                })?;
            wait_for_phase(
                client,
                updates_entity.as_ref(),
                &update_id,
                UpdatePhase::Execute,
                poll,
                timeout,
                cancel,
                rep,
            )
            .await?;
            rep.detail(
                FlashStage::Executing,
                100.0,
                format!("Execute phase took {}", secs(t.elapsed())),
            );
        }
        FlashMode::Automated => {
            rep.detail(
                FlashStage::Preparing,
                overall(W_PREPARE, 0.0),
                format!(
                    "PUT {}{updates_path}updates/{update_id}/automated",
                    client.base_url()
                ),
            );
            let t = Instant::now();
            client
                .automated_update(updates_entity.as_ref(), &update_id)
                .await
                .map_err(|source| FlashError::Request {
                    stage: FlashStage::Preparing,
                    source,
                })?;
            // The server reports prepare, then execute, under one status resource.
            wait_for_phase(
                client,
                updates_entity.as_ref(),
                &update_id,
                UpdatePhase::Execute,
                poll,
                timeout,
                cancel,
                rep,
            )
            .await?;
            rep.detail(
                FlashStage::Executing,
                100.0,
                format!("Automated update took {}", secs(t.elapsed())),
            );
        }
    }
    Ok(update_id)
}

/// Polls the status until `until` completes. A prepare that completes while
/// waiting for execute (automated mode) is reported and polling continues.
#[allow(clippy::too_many_arguments)]
async fn wait_for_phase(
    client: &SovdClient,
    entity: Option<&EntityRef>,
    id: &str,
    until: UpdatePhase,
    poll: Duration,
    timeout_secs: Option<u64>,
    cancel: &CancellationToken,
    rep: &Reporter,
) -> Result<(), FlashError> {
    let started = Instant::now();
    let mut last_seen: Option<String> = None;
    let mut polls: u32 = 0;
    loop {
        polls = polls.saturating_add(1);
        let stage = if until == UpdatePhase::Prepare {
            FlashStage::Preparing
        } else {
            FlashStage::Executing
        };
        match client.update_status(entity, id).await {
            Ok(status) => {
                report_status(rep, &status);
                let seen = status_line(&status);
                if last_seen.as_deref() != Some(seen.as_str()) {
                    let (_, range) = phase_range(status.phase);
                    let pct = status.progress.map_or(0.0, f32::from);
                    rep.detail(
                        stage,
                        overall(
                            range,
                            if status.status == UpdateState::Completed {
                                100.0
                            } else {
                                pct
                            },
                        ),
                        format!(
                            "GET status (poll {polls}, {}): {seen}",
                            secs(started.elapsed())
                        ),
                    );
                    last_seen = Some(seen);
                }
                match status.status {
                    UpdateState::Failed => {
                        return Err(FlashError::PhaseFailed {
                            phase: status.phase,
                            message: status
                                .error_message()
                                .unwrap_or_else(|| "no details given".into()),
                        })
                    }
                    UpdateState::Completed if status.phase == until => return Ok(()),
                    _ => {}
                }
            }
            // Right after the PUT the status resource can briefly be missing.
            Err(e) if e.is_not_found() => {}
            Err(source) => return Err(FlashError::Request { stage, source }),
        }
        if let Some(secs) = timeout_secs {
            if started.elapsed() > Duration::from_secs(secs) {
                return Err(FlashError::Timeout { phase: until, secs });
            }
        }
        tokio::select! {
            () = tokio::time::sleep(poll) => {}
            () = cancel.cancelled() => return Err(FlashError::Cancelled),
        }
    }
}

fn phase_range(phase: UpdatePhase) -> (FlashStage, (f32, f32)) {
    match phase {
        UpdatePhase::Prepare => (FlashStage::Preparing, W_PREPARE),
        UpdatePhase::Execute => (FlashStage::Executing, W_EXECUTE),
    }
}

/// One line describing a status answer, e.g.
/// `execute inProgress 40% "writing block 3/8"; bcm inProgress 40%`.
fn status_line(s: &UpdateStatus) -> String {
    use std::fmt::Write as _;
    let mut line = format!("{} {}", wire_name(&s.phase), wire_name(&s.status));
    if let Some(p) = s.progress {
        let _ = write!(line, " {p}%");
    }
    if let Some(step) = &s.step {
        let _ = write!(line, " \"{step}\"");
    }
    for e in s.subprogress.iter().flatten() {
        let _ = write!(line, "; {} {}", e.entity, wire_name(&e.status));
        if let Some(p) = e.progress {
            let _ = write!(line, " {p}%");
        }
    }
    if let Some(m) = s.error_message() {
        let _ = write!(line, "; error: {m}");
    }
    line
}

/// How a unit enum is spelled on the wire, e.g. `inProgress`.
fn wire_name(v: &impl Serialize) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn report_status(rep: &Reporter, s: &UpdateStatus) {
    let (stage, range) = phase_range(s.phase);
    let pct = match s.status {
        UpdateState::Completed => Some(100.0),
        _ => s.progress.map(f32::from),
    };
    (rep.sink)(FlashEvent {
        stage,
        overall_percent: overall(range, pct.unwrap_or(0.0)),
        stage_percent: pct,
        message: s
            .step
            .clone()
            .or_else(|| Some(state_label(s.phase, s.status).into())),
        bytes_sent: None,
        bytes_total: None,
        entities: s.subprogress.clone().unwrap_or_default(),
        update_id: rep.update_id.clone(),
        elapsed_ms: millis(rep.started),
        detail: None,
    });
}

fn state_label(phase: UpdatePhase, s: UpdateState) -> &'static str {
    match (phase, s) {
        (UpdatePhase::Prepare, UpdateState::Pending) => "Waiting to prepare",
        (UpdatePhase::Prepare, UpdateState::InProgress | UpdateState::Unknown) => "Preparing",
        (UpdatePhase::Prepare, UpdateState::Completed) => "Preparation complete",
        (UpdatePhase::Prepare, UpdateState::Failed) => "Preparation failed",
        (UpdatePhase::Execute, UpdateState::Pending) => "Waiting to flash",
        (UpdatePhase::Execute, UpdateState::InProgress | UpdateState::Unknown) => "Flashing",
        (UpdatePhase::Execute, UpdateState::Completed) => "Flashing complete",
        (UpdatePhase::Execute, UpdateState::Failed) => "Flashing failed",
    }
}

/// Data id ECUs use for their installed software version (ISO 17978 `identData`).
pub const SW_VERSION_DATA_ID: &str = "sw.version";

/// Reads the software version an entity reports in its `sw.version` data
/// resource. `None` if the entity has no such resource.
///
/// # Errors
/// Request, status (other than 404) or decode errors.
pub async fn software_version(
    client: &SovdClient,
    entity: &EntityRef,
) -> crate::Result<Option<String>> {
    match client.read_data(entity, SW_VERSION_DATA_ID).await {
        Ok(v) => Ok(Some(version_text(&v.data))),
        Err(e) if e.is_not_found() => Ok(None),
        Err(e) => Err(e),
    }
}

/// `{"value": "4.2.0"}` and `"4.2.0"` both read as `4.2.0`; anything else as JSON.
fn version_text(data: &serde_json::Value) -> String {
    let v = data.get("value").unwrap_or(data);
    v.as_str().map_or_else(|| v.to_string(), str::to_owned)
}

/// `{file name}-{unix millis}`: unique per run, still recognisable on the server.
fn unique_id(file_name: &str) -> String {
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    format!("{file_name}-{millis}")
}

fn check_cancel(cancel: &CancellationToken) -> Result<(), FlashError> {
    if cancel.is_cancelled() {
        Err(FlashError::Cancelled)
    } else {
        Ok(())
    }
}

async fn sha256_file(path: &std::path::Path) -> std::io::Result<(u64, String)> {
    let mut file = tokio::fs::File::open(path).await?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut size = 0u64;
    loop {
        let n = file.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        size = size.saturating_add(n as u64);
        hasher.update(buf.get(..n).unwrap_or_default());
    }
    let hex = hasher
        .finalize()
        .iter()
        .fold(String::with_capacity(64), |mut acc, b| {
            use std::fmt::Write as _;
            let _ = write!(acc, "{b:02x}");
            acc
        });
    Ok((size, hex))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_text_accepts_wrapped_and_plain_values() {
        assert_eq!(
            version_text(&serde_json::json!({"value": "4.2.0"})),
            "4.2.0"
        );
        assert_eq!(version_text(&serde_json::json!("1.0")), "1.0");
        assert_eq!(
            version_text(&serde_json::json!({"major": 1})),
            r#"{"major":1}"#
        );
    }

    #[test]
    #[allow(clippy::float_cmp)]
    fn overall_maps_stage_ranges() {
        assert_eq!(overall(W_UPLOAD, 0.0), 0.0);
        assert_eq!(overall(W_UPLOAD, 100.0), 30.0);
        assert_eq!(overall(W_EXECUTE, 50.0), 80.0);
        assert_eq!(overall(W_EXECUTE, 250.0), 100.0);
    }

    #[test]
    fn plan_deserializes_from_ui_json_with_defaults() {
        let plan: FlashPlan = serde_json::from_str(
            r#"{"package":"/tmp/fw.bin","uploadTo":{"kind":"app","id":"update-example"},
                "targetEntity":"firmware"}"#,
        )
        .unwrap();
        assert_eq!(plan.category, "updates");
        assert_eq!(plan.mode, FlashMode::Stepwise);
        assert_eq!(plan.poll_interval_ms, 1000);
        assert_eq!(plan.upload_to, EntityRef::app("update-example"));
    }
}
