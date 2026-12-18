//! `fft-sovd flash`: the same flow as the desktop Flash screen
//! ([`sovd_client::flash::run_flash`]), with progress printed as lines.

use std::io::Write;
use std::sync::Arc;

use sovd_client::flash::{run_flash, FlashEvent, FlashMode, FlashPlan, FlashStage};
use sovd_client::SovdClient;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::{CliError, FlashArgs};

impl FlashArgs {
    fn plan(&self) -> FlashPlan {
        FlashPlan {
            package: self.package.clone(),
            upload_to: self.upload_to.0.clone(),
            category: self.category.clone(),
            update_id: self.id.clone(),
            update_name: self.name.clone(),
            target_entity: self.target.clone(),
            updates_entity: self.updates_on.as_ref().map(|e| e.0.clone()),
            mode: if self.automated {
                FlashMode::Automated
            } else {
                FlashMode::Stepwise
            },
            poll_interval_ms: self.poll_ms,
            phase_timeout_secs: self.phase_timeout,
        }
    }
}

/// Runs one flash. Progress goes to `out`: one line per stage change, message
/// or 10 % step, or every event as a JSON line with `--json`.
pub async fn run(
    client: &SovdClient,
    args: &FlashArgs,
    json: bool,
    out: &mut impl Write,
) -> Result<(), CliError> {
    let plan = args.plan();
    let cancel = CancellationToken::new();
    let on_ctrl_c = cancel.clone();
    let ctrl_c = tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            on_ctrl_c.cancel();
        }
    });

    let (tx, mut rx) = mpsc::unbounded_channel::<FlashEvent>();
    let sink = Arc::new(move |e: FlashEvent| {
        // The receiver lives until the flow ends.
        let _ = tx.send(e);
    });

    let flow = run_flash(client, &plan, cancel, sink);
    let print = async {
        let mut printer = Printer::default();
        while let Some(event) = rx.recv().await {
            printer.print(out, json, &event)?;
        }
        Ok::<(), CliError>(())
    };
    let (result, printed) = tokio::join!(flow, print);
    ctrl_c.abort();
    printed?;
    let id = result?;
    if !json {
        writeln!(out, "Update {id} flashed to {}", args.target)?;
    }
    Ok(())
}

/// Remembers what was printed last, so a line appears only on change.
#[derive(Default)]
struct Printer {
    stage: Option<FlashStage>,
    message: Option<String>,
    decile: Option<u8>,
}

impl Printer {
    fn print(&mut self, out: &mut impl Write, json: bool, e: &FlashEvent) -> Result<(), CliError> {
        if json {
            serde_json::to_writer(&mut *out, e)?;
            writeln!(out)?;
            return Ok(());
        }
        // Whole tens only; the cast cannot overflow after the clamp.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let decile = (e.overall_percent.clamp(0.0, 100.0) / 10.0).floor() as u8;
        let changed =
            self.stage != Some(e.stage) || self.message != e.message || self.decile != Some(decile);
        if !changed {
            return Ok(());
        }
        self.stage = Some(e.stage);
        self.message.clone_from(&e.message);
        self.decile = Some(decile);

        write!(out, "[{:>3.0}%] {:?}", e.overall_percent, e.stage)?;
        if let (Some(sent), Some(total)) = (e.bytes_sent, e.bytes_total) {
            write!(out, " {sent}/{total} bytes")?;
        }
        if let Some(m) = &e.message {
            write!(out, ": {m}")?;
        }
        writeln!(out)?;
        for p in &e.entities {
            let pct = p.progress.map_or_else(String::new, |v| format!(" {v}%"));
            writeln!(out, "        {}: {:?}{pct}", p.entity, p.status)?;
        }
        out.flush()?;
        Ok(())
    }
}
