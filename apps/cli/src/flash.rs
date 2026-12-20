//! `fft-sovd flash`: the same flow as the desktop Flash panel
//! ([`sovd_client::flash::run_flash`]), with progress printed as lines.

use std::io::Write;
use std::sync::Arc;

use sovd_client::flash::{software_version, FlashEvent, FlashMode, FlashPlan, FlashStage};
use sovd_client::{EntityRef, SovdClient};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use fft_core::settings::{FlashModeSetting, Settings};

use crate::{CliError, EntityArg, FlashArgs};

impl FlashArgs {
    /// The plan from the flags, with the settings filling what is not given.
    ///
    /// # Errors
    /// An entity path in the settings does not parse.
    pub fn plan(&self, settings: &Settings) -> Result<FlashPlan, CliError> {
        let f = &settings.flash;
        let entity = |text: &str, key: &str| {
            text.parse::<EntityArg>()
                .map(|e| e.0)
                .map_err(|e| CliError::Usage(format!("setting flash.{key}: {e}")))
        };
        let upload_to = match &self.upload_to {
            Some(e) => e.0.clone(),
            None => entity(&f.upload_to, "uploadTo")?,
        };
        let updates_entity = match &self.updates_on {
            Some(e) => Some(e.0.clone()),
            None if f.updates_on.trim().is_empty() => None,
            None => Some(entity(&f.updates_on, "updatesOn")?),
        };
        let automated = self.automated || (!self.stepwise && f.mode == FlashModeSetting::Automated);
        Ok(FlashPlan {
            package: self.package.clone(),
            upload_to,
            category: self.category.clone().unwrap_or_else(|| f.category.clone()),
            update_id: self.id.clone(),
            update_name: self.name.clone(),
            target_entity: self.target.clone(),
            updates_entity,
            mode: if automated {
                FlashMode::Automated
            } else {
                FlashMode::Stepwise
            },
            poll_interval_ms: self.poll_ms.unwrap_or(f.poll_ms),
            phase_timeout_secs: Some(self.phase_timeout.unwrap_or(f.phase_timeout_secs))
                .filter(|s| *s > 0),
            lost_contact_secs: self.lost_contact.unwrap_or(f.lost_contact_secs),
            cleanup: !self.no_cleanup && f.cleanup,
            validate_hex: !self.no_hex_check && f.validate_hex,
            file_signature: match &self.signature_file {
                Some(p) => Some(
                    std::fs::read_to_string(p)
                        .map_err(|e| {
                            CliError::Usage(format!("signature file {}: {e}", p.display()))
                        })?
                        .trim()
                        .to_owned(),
                ),
                None => None,
            },
        })
    }
}

/// Runs one flash. Progress goes to `out`: one line per stage change, message
/// or 10 % step, or every event as a JSON line with `--json`.
pub async fn run(
    client: &SovdClient,
    args: &FlashArgs,
    settings: &Settings,
    json: bool,
    verbose: bool,
    log: &fft_core::activity::ActivityLog,
    out: &mut impl Write,
) -> Result<(), CliError> {
    let plan = args.plan(settings)?;
    let target = EntityRef::component(&args.target);
    let require_change = args.require_version_change || settings.flash.require_version_change;
    // Verifying needs the versions even when they are not printed.
    let verify = !args.no_version_check
        && (args.expect_version.is_some() || require_change || settings.flash.check_version);
    let check_version = verify && !json;
    let before = if verify {
        // A version we cannot read must not stop the flash.
        software_version(client, &target).await.ok().flatten()
    } else {
        None
    };
    if check_version {
        log.log(
            "flash",
            &format!(
                "{} software before: {}",
                args.target,
                before.as_deref().unwrap_or("unknown")
            ),
        );
        writeln!(
            out,
            "{} software before: {}",
            args.target,
            before.as_deref().unwrap_or("unknown")
        )?;
    }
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

    let flow = fft_core::flash_lock::run_flash_locked(client, &plan, cancel, sink);
    let print = async {
        let mut printer = Printer {
            verbose,
            ..Printer::default()
        };
        while let Some(event) = rx.recv().await {
            log.flash_event(&event);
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
    if !verify {
        return Ok(());
    }
    let after = software_version(client, &target).await.ok().flatten();
    if check_version {
        let after_text = after.as_deref().unwrap_or("unknown");
        log.log(
            "flash",
            &format!("{} software after: {after_text}", args.target),
        );
        if after == before {
            writeln!(
                out,
                "{} software after:  {after_text} (unchanged)",
                args.target
            )?;
        } else {
            writeln!(
                out,
                "{} software after:  {after_text} (was {})",
                args.target,
                before.as_deref().unwrap_or("unknown")
            )?;
        }
    }
    if let Some(problem) = fft_core::batch::version_problem(
        &args.target,
        before.as_deref(),
        after.as_deref(),
        args.expect_version.as_deref(),
        require_change,
    ) {
        log.log("flash", &format!("verification failed: {problem}"));
        return Err(CliError::Verify(problem));
    }
    Ok(())
}

/// `flash --dry-run`: what would happen, without uploading. Reads the
/// installed version and checks the updates collection when the server
/// answers; works offline otherwise.
///
/// # Errors
/// Bad arguments or an unreadable package; with `--json` output errors.
pub async fn dry_run(
    cli: &crate::Cli,
    args: &FlashArgs,
    settings: &Settings,
    out: &mut impl Write,
) -> Result<(), CliError> {
    let plan = args.plan(settings)?;
    let info = fft_core::package::inspect(&plan.package)
        .map_err(|e| CliError::Usage(format!("{}: {e}", plan.package.display())))?;
    let updates_on = plan
        .updates_entity
        .as_ref()
        .map_or_else(|| "vehicle level".to_owned(), |e| e.segments().join("/"));
    let (server, installed, collection) = match crate::connect(&cli.conn, settings).await {
        Ok(client) => {
            let installed = software_version(&client, &EntityRef::component(&args.target))
                .await
                .ok()
                .flatten();
            let updates = client.list_updates(plan.updates_entity.as_ref()).await;
            (
                Some(client.base_url().to_string()),
                installed,
                Some(updates.map_err(|e| e.to_string())),
            )
        }
        Err(e) => (None, None, Some(Err(format!("server not reachable: {e}")))),
    };
    let signature = plan
        .file_signature
        .clone()
        .unwrap_or_else(|| format!("sha256:{}", info.sha256));
    if cli.json {
        crate::emit_json(
            out,
            &serde_json::json!({
                "package": info,
                "target": plan.target_entity,
                "installedVersion": installed,
                "server": server,
                "uploadTo": format!("{}/bulk-data/{}", plan.upload_to.segments().join("/"), plan.category),
                "updatesOn": updates_on,
                "updatesCollection": collection.as_ref().map(|r| r.as_ref().map(|_| "ok").map_err(String::as_str)),
                "mode": plan.mode,
                "fileSignature": signature,
            }),
        )?;
    } else {
        writeln!(out, "Package     {} ({} bytes)", info.name, info.size)?;
        writeln!(out, "SHA-256     {}", info.sha256)?;
        if let Some(h) = &info.hex {
            writeln!(
                out,
                "Intel HEX   valid: {} records, {} data bytes at {}",
                h.records,
                h.data_bytes,
                h.span()
            )?;
        }
        if let Some(e) = &info.hex_error {
            writeln!(out, "Intel HEX   INVALID: {e}")?;
        }
        writeln!(
            out,
            "Target      {} (installed: {})",
            plan.target_entity,
            installed.as_deref().unwrap_or("unknown")
        )?;
        writeln!(
            out,
            "Upload to   {}/bulk-data/{}",
            plan.upload_to.segments().join("/"),
            plan.category
        )?;
        let check = match &collection {
            Some(Ok(_)) => "found".to_owned(),
            Some(Err(e)) => format!("not checked or missing: {e}"),
            None => String::new(),
        };
        writeln!(out, "Updates on  {updates_on} ({check})")?;
        writeln!(out, "Mode        {:?}", plan.mode)?;
        writeln!(out, "Signature   {signature}")?;
        writeln!(out, "Dry run: nothing was sent.")?;
    }
    if plan.validate_hex {
        if let Some(e) = info.hex_error {
            return Err(CliError::Flash(
                sovd_client::flash::FlashError::InvalidHex {
                    name: info.name,
                    reason: e,
                },
            ));
        }
    }
    Ok(())
}

/// Remembers what was printed last, so a line appears only on change.
#[derive(Default)]
pub(crate) struct Printer {
    pub(crate) verbose: bool,
    stage: Option<FlashStage>,
    message: Option<String>,
    decile: Option<u8>,
}

impl Printer {
    pub(crate) fn new(verbose: bool) -> Self {
        Self {
            verbose,
            ..Self::default()
        }
    }

    pub(crate) fn print(
        &mut self,
        out: &mut impl Write,
        json: bool,
        e: &FlashEvent,
    ) -> Result<(), CliError> {
        if json {
            serde_json::to_writer(&mut *out, e)?;
            writeln!(out)?;
            return Ok(());
        }
        if let Some(d) = &e.detail {
            if self.verbose {
                #[allow(clippy::cast_precision_loss)]
                let at = e.elapsed_ms as f64 / 1000.0;
                writeln!(out, "        +{at:.3}s {d}")?;
                out.flush()?;
            }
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
