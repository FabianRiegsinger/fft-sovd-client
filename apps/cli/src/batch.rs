//! `fft-sovd batch`: flash several packages in one run, from a plan file
//! ([`fft_core::batch`]).

use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use fft_core::batch::{run_batch, BatchEvent, BatchPlan, StepStatus};
use fft_core::settings::Settings;
use sovd_client::SovdClient;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::flash::Printer;
use crate::table::Table;
use crate::{emit_json, BatchArgs, CliError};

fn secs(ms: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let s = ms as f64 / 1000.0;
    format!("{s:.1} s")
}

/// Reads and checks the plan; the flash plans and expected versions.
fn load(
    args: &BatchArgs,
    settings: &Settings,
) -> Result<(BatchPlan, Vec<sovd_client::flash::FlashPlan>), CliError> {
    let plan = BatchPlan::load(&args.plan).map_err(|e| CliError::Usage(e.to_string()))?;
    let base = args.plan.parent().unwrap_or_else(|| Path::new("."));
    let plans = plan
        .resolve(base, settings)
        .map_err(|e| CliError::Usage(e.to_string()))?;
    Ok((plan, plans))
}

/// `--dry-run`: the plan as it would run, without a server.
pub fn dry_run(
    args: &BatchArgs,
    settings: &Settings,
    json: bool,
    out: &mut impl Write,
) -> Result<(), CliError> {
    let (plan, plans) = load(args, settings)?;
    if json {
        return emit_json(out, &plans);
    }
    if let Some(n) = &plan.name {
        writeln!(out, "{n}")?;
    }
    let mut t = Table::new([
        "#",
        "TARGET",
        "PACKAGE",
        "UPLOAD TO",
        "UPDATES ON",
        "MODE",
        "EXPECT",
    ]);
    for (i, (p, s)) in plans.iter().zip(&plan.steps).enumerate() {
        t.row([
            i.saturating_add(1).to_string(),
            p.target_entity.clone(),
            p.package.display().to_string(),
            p.upload_to.segments().join("/"),
            p.updates_entity
                .as_ref()
                .map_or_else(|| "vehicle".into(), |e| e.segments().join("/")),
            format!("{:?}", p.mode).to_lowercase(),
            s.expect_version.clone().unwrap_or_default(),
        ]);
    }
    t.write(out)?;
    writeln!(
        out,
        "{} steps; {} after a failure.",
        plans.len(),
        if plan.continue_on_error || args.continue_on_error {
            "continue"
        } else {
            "stop"
        }
    )?;
    Ok(())
}

pub async fn run(
    client: &SovdClient,
    args: &BatchArgs,
    settings: &Settings,
    json: bool,
    verbose: bool,
    log: &fft_core::activity::ActivityLog,
    out: &mut impl Write,
) -> Result<(), CliError> {
    let (plan, plans) = load(args, settings)?;
    let options = RunOptions {
        continue_on_error: plan.continue_on_error || args.continue_on_error,
        versions: fft_core::batch::VersionPolicy {
            check: !args.no_version_check && settings.flash.check_version,
            require_change: settings.flash.require_version_change,
        },
        json,
        verbose,
    };
    run_plans(client, &plan, &plans, options, log, out).await
}

/// How [`run_plans`] runs and prints.
#[derive(Debug, Clone, Copy)]
pub struct RunOptions {
    pub continue_on_error: bool,
    pub versions: fft_core::batch::VersionPolicy,
    pub json: bool,
    pub verbose: bool,
}

/// Runs resolved steps, printing progress and logging it; Ctrl+C stops.
/// Shared by `batch` and `flash-blocks`.
pub async fn run_plans(
    client: &SovdClient,
    plan: &BatchPlan,
    plans: &[sovd_client::flash::FlashPlan],
    options: RunOptions,
    log: &fft_core::activity::ActivityLog,
    out: &mut impl Write,
) -> Result<(), CliError> {
    let expect: Vec<Option<String>> = plan
        .steps
        .iter()
        .map(|s| s.expect_version.clone())
        .collect();

    let cancel = CancellationToken::new();
    let on_ctrl_c = cancel.clone();
    let ctrl_c = tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            on_ctrl_c.cancel();
        }
    });
    let (tx, mut rx) = mpsc::unbounded_channel::<BatchEvent>();
    let sink = Arc::new(move |e: BatchEvent| {
        let _ = tx.send(e);
    });
    let flow = run_batch(
        client,
        plans,
        &expect,
        options.continue_on_error,
        options.versions,
        cancel,
        sink,
    );
    let print = async {
        let mut printer = BatchPrinter {
            json: options.json,
            verbose: options.verbose,
            log,
            flash: Printer::new(options.verbose),
        };
        while let Some(event) = rx.recv().await {
            printer.handle(out, &event)?;
        }
        Ok::<(), CliError>(())
    };
    let (report, printed) = tokio::join!(flow, print);
    ctrl_c.abort();
    printed?;
    if report.ok() {
        Ok(())
    } else if report.count(StepStatus::Cancelled) > 0 {
        Err(CliError::Cancelled(format!(
            "stopped; {} of {} steps completed",
            report.count(StepStatus::Completed),
            report.steps.len()
        )))
    } else {
        Err(CliError::StepsFailed(format!(
            "{} of {} steps did not complete",
            report
                .steps
                .len()
                .saturating_sub(report.count(StepStatus::Completed)),
            report.steps.len()
        )))
    }
}

/// Turns batch events into terminal lines and activity-log entries.
struct BatchPrinter<'a> {
    json: bool,
    verbose: bool,
    log: &'a fft_core::activity::ActivityLog,
    flash: Printer,
}

impl BatchPrinter<'_> {
    fn handle(&mut self, out: &mut impl Write, event: &BatchEvent) -> Result<(), CliError> {
        if self.json {
            serde_json::to_writer(&mut *out, event)?;
            writeln!(out)?;
            out.flush()?;
        }
        let line = match event {
            BatchEvent::StepStarted {
                index,
                total,
                target,
                package,
                before,
            } => {
                self.flash = Printer::new(self.verbose);
                let line = format!(
                    "[{}/{total}] {target} <- {package} (software {})",
                    index.saturating_add(1),
                    before.as_deref().unwrap_or("unknown")
                );
                self.log.log("flash", &format!("batch step {line}"));
                line
            }
            BatchEvent::Progress { event, .. } => {
                self.log.flash_event(event);
                if !self.json {
                    self.flash.print(out, false, event)?;
                }
                return Ok(());
            }
            BatchEvent::StepFinished { result } => {
                let line = step_line(result);
                self.log.log("flash", &format!("batch {line}"));
                format!("{line}\n")
            }
            BatchEvent::Finished { report } => {
                let summary = format!(
                    "Batch done in {}: {} completed, {} failed, {} skipped",
                    secs(report.elapsed_ms),
                    report.count(StepStatus::Completed),
                    report
                        .count(StepStatus::Failed)
                        .saturating_add(report.count(StepStatus::Cancelled)),
                    report.count(StepStatus::Skipped)
                );
                self.log.log("profile", &summary);
                summary
            }
        };
        if !self.json {
            writeln!(out, "{line}")?;
        }
        Ok(())
    }
}

fn step_line(result: &fft_core::batch::StepResult) -> String {
    match result.status {
        StepStatus::Completed => format!(
            "ok      {} {} -> {} ({})",
            result.target,
            result.before.as_deref().unwrap_or("?"),
            result.after.as_deref().unwrap_or("?"),
            secs(result.elapsed_ms)
        ),
        StepStatus::Skipped => format!("skipped {} ({})", result.target, result.package),
        StepStatus::Failed | StepStatus::Cancelled => format!(
            "{:<7} {}: {}",
            format!("{:?}", result.status).to_lowercase(),
            result.target,
            result.error.as_deref().unwrap_or("")
        ),
    }
}
