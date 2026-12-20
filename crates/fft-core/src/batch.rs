//! Flashing several packages in one run, from a plan file. `fft-sovd batch`
//! and the app's Batch card both use this, so a plan behaves the same in
//! either.
//!
//! A plan is JSON. Package paths are relative to the plan file. Every field
//! of a step except `package` and `target` falls back to the plan's
//! `defaults`, then to the settings:
//!
//! ```json
//! {
//!   "name": "Body ECUs to 4.3",
//!   "continueOnError": false,
//!   "defaults": { "uploadTo": "apps/update-example", "mode": "stepwise" },
//!   "steps": [
//!     { "package": "bcm-4.3.0.bin", "target": "bcm", "expectVersion": "4.3.0" },
//!     { "package": "tcu-2.1.0.bin", "target": "tcu" }
//!   ]
//! }
//! ```

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use sovd_client::flash::{software_version, FlashEvent, FlashMode, FlashPlan};
use sovd_client::{EntityKind, EntityRef, SovdClient};
use tokio_util::sync::CancellationToken;

use crate::settings::{FlashModeSetting, Settings};

/// Settings a step may set; missing ones come from `defaults`, then the settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StepOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upload_to: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// `""` = vehicle level.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updates_on: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<FlashMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub poll_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase_timeout_secs: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchStep {
    /// Package file; relative paths are relative to the plan file.
    pub package: PathBuf,
    /// Component id, e.g. `bcm`.
    pub target: String,
    /// Fail the step if the target does not report this `sw.version` afterwards.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect_version: Option<String>,
    /// Name of the update on the server (default: the package file name).
    /// Block sets put the block id here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_name: Option<String>,
    /// File whose text is sent as the manifest's `file_signature` (relative
    /// to the plan file). Default: `sha256:<hex>` of the package.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature_file: Option<PathBuf>,
    #[serde(flatten)]
    pub options: StepOptions,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BatchPlan {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Keep going after a failed step (default: stop, the rest are skipped).
    pub continue_on_error: bool,
    pub defaults: StepOptions,
    pub steps: Vec<BatchStep>,
}

/// Plan errors, worded for people.
#[derive(Debug, thiserror::Error)]
pub enum BatchError {
    #[error("cannot read the plan {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{path} is not a valid plan: {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("cannot write the plan {path}: {source}")]
    Write {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("the plan has no steps")]
    Empty,
    #[error("step {step} ({target}): {message}")]
    Step {
        step: usize,
        target: String,
        message: String,
    },
}

impl BatchPlan {
    /// Reads a plan file.
    ///
    /// # Errors
    /// The file cannot be read or is not a plan.
    pub fn load(path: &Path) -> Result<Self, BatchError> {
        let text = std::fs::read_to_string(path).map_err(|source| BatchError::Read {
            path: path.to_owned(),
            source,
        })?;
        serde_json::from_str(&text).map_err(|source| BatchError::Parse {
            path: path.to_owned(),
            source,
        })
    }

    /// Reads a plan file and makes its package paths absolute, for editing in
    /// the app.
    ///
    /// # Errors
    /// The file cannot be read or is not a plan.
    pub fn open(path: &Path) -> Result<Self, BatchError> {
        let mut plan = Self::load(path)?;
        let base = path.parent().unwrap_or_else(|| Path::new(""));
        for step in &mut plan.steps {
            if step.package.is_relative() {
                step.package = base.join(&step.package);
            }
        }
        Ok(plan)
    }

    /// Writes the plan as pretty JSON. Packages in the plan file's directory
    /// (or below) are stored relative to it, so the folder can be moved.
    ///
    /// # Errors
    /// The file cannot be written.
    pub fn save(&self, path: &Path) -> Result<(), BatchError> {
        let mut plan = self.clone();
        if let Some(base) = path.parent().filter(|b| !b.as_os_str().is_empty()) {
            for step in &mut plan.steps {
                if let Ok(rel) = step.package.strip_prefix(base) {
                    step.package = rel.to_owned();
                }
            }
        }
        let write_err = |source| BatchError::Write {
            path: path.to_owned(),
            source,
        };
        let mut text =
            serde_json::to_string_pretty(&plan).map_err(|e| write_err(std::io::Error::other(e)))?;
        text.push('\n');
        std::fs::write(path, text).map_err(write_err)
    }

    /// The flash plan of every step, with package paths made absolute against
    /// `base` (the plan file's directory) and gaps filled from `defaults` and
    /// `settings`. Checks that every package exists before anything runs.
    ///
    /// # Errors
    /// No steps, a missing package, or an entity path that does not parse.
    pub fn resolve(&self, base: &Path, settings: &Settings) -> Result<Vec<FlashPlan>, BatchError> {
        if self.steps.is_empty() {
            return Err(BatchError::Empty);
        }
        self.steps
            .iter()
            .enumerate()
            .map(|(i, s)| self.resolve_step(i.saturating_add(1), s, base, settings))
            .collect()
    }

    fn resolve_step(
        &self,
        index: usize,
        step: &BatchStep,
        base: &Path,
        settings: &Settings,
    ) -> Result<FlashPlan, BatchError> {
        let err = |message: String| BatchError::Step {
            step: index,
            target: step.target.clone(),
            message,
        };
        let (own, dflt, fallback) = (&step.options, &self.defaults, &settings.flash);
        let package = if step.package.is_absolute() {
            step.package.clone()
        } else {
            base.join(&step.package)
        };
        if !package.is_file() {
            return Err(err(format!("package {} not found", package.display())));
        }
        if step.target.trim().is_empty() {
            return Err(err("no target".into()));
        }
        let upload_to = own
            .upload_to
            .as_ref()
            .or(dflt.upload_to.as_ref())
            .unwrap_or(&fallback.upload_to);
        let upload_to = parse_entity(upload_to)
            .ok_or_else(|| err(format!("uploadTo {upload_to:?} is not kind/id")))?;
        let updates_on = own
            .updates_on
            .as_ref()
            .or(dflt.updates_on.as_ref())
            .unwrap_or(&fallback.updates_on);
        let updates_entity = if updates_on.trim().is_empty() {
            None
        } else {
            Some(
                parse_entity(updates_on)
                    .ok_or_else(|| err(format!("updatesOn {updates_on:?} is not kind/id")))?,
            )
        };
        let mode = own.mode.or(dflt.mode).unwrap_or(match fallback.mode {
            FlashModeSetting::Automated => FlashMode::Automated,
            FlashModeSetting::Stepwise => FlashMode::Stepwise,
        });
        let timeout = own
            .phase_timeout_secs
            .or(dflt.phase_timeout_secs)
            .unwrap_or(fallback.phase_timeout_secs);
        Ok(FlashPlan {
            package,
            upload_to,
            category: own
                .category
                .clone()
                .or_else(|| dflt.category.clone())
                .unwrap_or_else(|| fallback.category.clone()),
            update_id: None,
            update_name: step.update_name.clone(),
            target_entity: step.target.trim().to_owned(),
            updates_entity,
            mode,
            poll_interval_ms: own.poll_ms.or(dflt.poll_ms).unwrap_or(fallback.poll_ms),
            phase_timeout_secs: (timeout > 0).then_some(timeout),
            lost_contact_secs: fallback.lost_contact_secs,
            cleanup: fallback.cleanup,
            validate_hex: fallback.validate_hex,
            file_signature: match &step.signature_file {
                Some(p) => {
                    let p = if p.is_absolute() {
                        p.clone()
                    } else {
                        base.join(p)
                    };
                    Some(
                        std::fs::read_to_string(&p)
                            .map_err(|e| err(format!("signature file {}: {e}", p.display())))?
                            .trim()
                            .to_owned(),
                    )
                }
                None => None,
            },
        })
    }
}

/// `apps/update-example` -> app `update-example`.
#[must_use]
pub fn parse_entity(text: &str) -> Option<EntityRef> {
    let mut parts = text.split('/').filter(|p| !p.is_empty());
    let kind = match parts.next()?.to_ascii_lowercase().as_str() {
        "component" | "components" | "c" => EntityKind::Component,
        "app" | "apps" | "a" => EntityKind::App,
        "area" | "areas" => EntityKind::Area,
        "function" | "functions" | "f" => EntityKind::Function,
        _ => return None,
    };
    let id = parts.next()?;
    let mut e = EntityRef::new(kind, id);
    for sub in parts {
        e = e.child(sub);
    }
    Some(e)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StepStatus {
    Completed,
    Failed,
    Cancelled,
    /// Not run, because an earlier step failed or the run was cancelled.
    Skipped,
}

/// How one step went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepResult {
    pub index: usize,
    pub target: String,
    pub package: String,
    pub status: StepStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub elapsed_ms: u64,
}

/// What a batch run reports while it goes. Serialized with a `kind` tag.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum BatchEvent {
    /// Step `index` (0-based) of `total` starts.
    StepStarted {
        index: usize,
        total: usize,
        target: String,
        package: String,
        before: Option<String>,
    },
    /// Progress of the running step.
    Progress { index: usize, event: FlashEvent },
    /// Step `index` ended (or was skipped).
    StepFinished { result: StepResult },
    /// The whole run ended.
    Finished { report: BatchReport },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchReport {
    pub steps: Vec<StepResult>,
    pub elapsed_ms: u64,
}

impl BatchReport {
    #[must_use]
    pub fn ok(&self) -> bool {
        self.steps.iter().all(|s| s.status == StepStatus::Completed)
    }

    #[must_use]
    pub fn count(&self, status: StepStatus) -> usize {
        self.steps.iter().filter(|s| s.status == status).count()
    }
}

fn file_name(p: &Path) -> String {
    p.file_name().map_or_else(
        || p.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

fn ms(t: Instant) -> u64 {
    u64::try_from(t.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// How a flash checks the target's `sw.version`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VersionPolicy {
    /// Read `sw.version` before and after.
    pub check: bool,
    /// Fail when the version after equals the one before.
    pub require_change: bool,
}

/// Why a flash that the server completed still counts as failed, judged by
/// the versions read before and after. `None` = fine.
#[must_use]
pub fn version_problem(
    target: &str,
    before: Option<&str>,
    after: Option<&str>,
    expect: Option<&str>,
    require_change: bool,
) -> Option<String> {
    if let Some(want) = expect {
        if after != Some(want) {
            return Some(format!(
                "expected version {want}, {target} reports {}",
                after.unwrap_or("none")
            ));
        }
    }
    if require_change && after == before {
        return Some(format!(
            "{target} still reports version {} after flashing",
            after.unwrap_or("none")
        ));
    }
    None
}

/// Runs `plans` one after the other. Each step reads `sw.version` before and
/// after (when `check_version`), and then fails if it does not match the step's
/// `expect`. After a failure the rest are skipped unless `continue_on_error`.
/// Cancelling stops the running step and skips the rest.
#[allow(clippy::too_many_lines, reason = "one loop over the steps")]
pub async fn run_batch(
    client: &SovdClient,
    plans: &[FlashPlan],
    expect: &[Option<String>],
    continue_on_error: bool,
    versions: VersionPolicy,
    cancel: CancellationToken,
    on_event: Arc<dyn Fn(BatchEvent) + Send + Sync>,
) -> BatchReport {
    let started = Instant::now();
    let total = plans.len();
    let mut results = Vec::with_capacity(total);
    let mut stop = false;
    for (index, plan) in plans.iter().enumerate() {
        let package = file_name(&plan.package);
        let target = plan.target_entity.clone();
        if stop || cancel.is_cancelled() {
            let result = StepResult {
                index,
                target,
                package,
                status: StepStatus::Skipped,
                update_id: None,
                before: None,
                after: None,
                error: None,
                elapsed_ms: 0,
            };
            on_event(BatchEvent::StepFinished {
                result: result.clone(),
            });
            results.push(result);
            continue;
        }
        let step_started = Instant::now();
        let ecu = EntityRef::component(&target);
        let read = || async {
            if versions.check {
                software_version(client, &ecu).await.ok().flatten()
            } else {
                None
            }
        };
        let before = read().await;
        on_event(BatchEvent::StepStarted {
            index,
            total,
            target: target.clone(),
            package: package.clone(),
            before: before.clone(),
        });
        let sink_events = Arc::clone(&on_event);
        let sink = Arc::new(move |event: FlashEvent| {
            sink_events(BatchEvent::Progress { index, event });
        });
        let outcome =
            crate::flash_lock::run_flash_locked(client, plan, cancel.child_token(), sink).await;
        let after = match &outcome {
            Ok(_) => read().await,
            Err(_) => None,
        };
        let (status, update_id, error) = match outcome {
            Ok(id) if versions.check => match version_problem(
                &target,
                before.as_deref(),
                after.as_deref(),
                expect.get(index).and_then(Option::as_deref),
                versions.require_change,
            ) {
                Some(problem) => (StepStatus::Failed, Some(id), Some(problem)),
                None => (StepStatus::Completed, Some(id), None),
            },
            Ok(id) => (StepStatus::Completed, Some(id), None),
            Err(sovd_client::flash::FlashError::Cancelled) => {
                (StepStatus::Cancelled, None, Some("cancelled".into()))
            }
            Err(e @ sovd_client::flash::FlashError::Detached { .. }) => {
                (StepStatus::Cancelled, None, Some(e.to_string()))
            }
            Err(e) => (StepStatus::Failed, None, Some(e.to_string())),
        };
        if status != StepStatus::Completed
            && (!continue_on_error || status == StepStatus::Cancelled)
        {
            stop = true;
        }
        let result = StepResult {
            index,
            target,
            package,
            status,
            update_id,
            before,
            after,
            error,
            elapsed_ms: ms(step_started),
        };
        on_event(BatchEvent::StepFinished {
            result: result.clone(),
        });
        results.push(result);
    }
    let report = BatchReport {
        steps: results,
        elapsed_ms: ms(started),
    };
    on_event(BatchEvent::Finished {
        report: report.clone(),
    });
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_paths_defaults_and_settings() {
        let dir = tempfile::tempdir().unwrap_or_else(|_| unreachable!());
        let base = dir.path();
        std::fs::write(base.join("a.bin"), b"a").unwrap_or_default();
        std::fs::write(base.join("b.bin"), b"b").unwrap_or_default();
        let plan: BatchPlan = serde_json::from_str(
            r#"{
              "defaults": { "uploadTo": "apps/ota_manager", "mode": "automated" },
              "steps": [
                { "package": "a.bin", "target": "bcm", "expectVersion": "2.0" },
                { "package": "b.bin", "target": "tcu", "uploadTo": "components/tcu", "updatesOn": "apps/ota_manager", "pollMs": 200 }
              ]
            }"#,
        )
        .unwrap_or_default();
        let settings = Settings::default();
        let plans = plan.resolve(base, &settings).unwrap_or_default();
        assert_eq!(plans.len(), 2);
        assert_eq!(plans[0].package, base.join("a.bin"));
        assert_eq!(plans[0].upload_to, EntityRef::app("ota_manager"));
        assert_eq!(plans[0].mode, FlashMode::Automated);
        assert_eq!(plans[0].updates_entity, None);
        assert_eq!(plans[0].category, "updates");
        assert_eq!(plans[0].poll_interval_ms, settings.flash.poll_ms);
        assert_eq!(plans[1].upload_to, EntityRef::component("tcu"));
        assert_eq!(plans[1].updates_entity, Some(EntityRef::app("ota_manager")));
        assert_eq!(plans[1].poll_interval_ms, 200);
        assert_eq!(plan.steps[0].expect_version.as_deref(), Some("2.0"));
    }

    #[test]
    fn rejects_missing_packages_and_empty_plans() {
        let dir = tempfile::tempdir().unwrap_or_else(|_| unreachable!());
        let plan: BatchPlan =
            serde_json::from_str(r#"{ "steps": [ { "package": "nope.bin", "target": "bcm" } ] }"#)
                .unwrap_or_default();
        let e = plan
            .resolve(dir.path(), &Settings::default())
            .err()
            .map(|e| e.to_string());
        assert!(e.unwrap_or_default().starts_with("step 1 (bcm): package"));
        assert!(matches!(
            BatchPlan::default().resolve(dir.path(), &Settings::default()),
            Err(BatchError::Empty)
        ));
    }

    #[test]
    fn report_counts() {
        let r = |status| StepResult {
            index: 0,
            target: "bcm".into(),
            package: "a.bin".into(),
            status,
            update_id: None,
            before: None,
            after: None,
            error: None,
            elapsed_ms: 1,
        };
        let report = BatchReport {
            steps: vec![
                r(StepStatus::Completed),
                r(StepStatus::Failed),
                r(StepStatus::Skipped),
            ],
            elapsed_ms: 3,
        };
        assert!(!report.ok());
        assert_eq!(report.count(StepStatus::Completed), 1);
        assert_eq!(report.count(StepStatus::Skipped), 1);
    }

    #[test]
    fn save_and_open_keep_packages_next_to_the_plan() {
        let dir = std::env::temp_dir().join(format!("fft-batch-save-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("pkgs")).unwrap();
        let plan = BatchPlan {
            name: Some("x".into()),
            steps: vec![BatchStep {
                package: dir.join("pkgs/bcm.bin"),
                target: "bcm".into(),
                expect_version: None,
                update_name: None,
                signature_file: None,
                options: StepOptions::default(),
            }],
            ..BatchPlan::default()
        };
        let file = dir.join("plan.json");
        plan.save(&file).unwrap();
        let raw = BatchPlan::load(&file).unwrap();
        assert_eq!(raw.steps[0].package, PathBuf::from("pkgs/bcm.bin"));
        assert_eq!(BatchPlan::open(&file).unwrap(), plan);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
