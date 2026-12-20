//! `fft-sovd flash-blocks`: flash one ECU from a folder or `.tar.gz` of hex
//! files, one per block ([`fft_core::blockset`]). Prints the file-to-block
//! mapping, stops on problems, then runs it as a batch.

use std::io::Write;
use std::path::Path;

use fft_core::blockset::{BlockRules, BlockSet};
use fft_core::settings::Settings;
use sovd_client::flash::FlashMode;
use sovd_client::SovdClient;

use crate::batch::{run_plans, RunOptions};
use crate::table::Table;
use crate::{emit_json, BlocksArgs, CliError};

fn rules(args: &BlocksArgs, settings: &Settings) -> BlockRules {
    let mut r = BlockRules::from_settings(&settings.flash);
    if let Some(p) = args.pattern.as_ref().filter(|p| !p.trim().is_empty()) {
        r.pattern = Some(p.clone());
    }
    if !args.expect_blocks.is_empty() {
        r.expected.clone_from(&args.expect_blocks);
    }
    if !args.ext.is_empty() {
        r.extensions.clone_from(&args.ext);
    }
    r
}

/// Opens the set and fills in targets.
fn open(args: &BlocksArgs, settings: &Settings) -> Result<BlockSet, CliError> {
    let mut set = BlockSet::open(&args.source, &rules(args, settings))
        .map_err(|e| CliError::Usage(e.to_string()))?;
    let template = args
        .block_target
        .clone()
        .unwrap_or_else(|| settings.flash.block_target.clone());
    set.assign(&args.target, &template);
    Ok(set)
}

/// Asks on the terminal. `false` without one (scripts must pass `--yes`).
fn confirm(question: &str) -> Result<bool, CliError> {
    use std::io::IsTerminal;
    if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        return Ok(false);
    }
    eprint!("{question}");
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    Ok(matches!(answer.trim(), "y" | "Y" | "yes" | "Yes"))
}

fn kib(bytes: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let k = bytes as f64 / 1024.0;
    format!("{k:.1} KiB")
}

/// The mapping table, ignored files and problems.
fn print_set(set: &BlockSet, out: &mut impl Write) -> Result<(), CliError> {
    writeln!(
        out,
        "{} {}",
        if set.archive { "Archive" } else { "Folder" },
        set.source.display()
    )?;
    let mut t = Table::new(["#", "BLOCK", "FILE", "SIZE", "ADDRESSES", "TARGET", "NOTE"]);
    let mut n = 0usize;
    for f in &set.files {
        let num = if f.block.is_some() {
            n = n.saturating_add(1);
            n.to_string()
        } else {
            "-".into()
        };
        t.row([
            num,
            f.block.clone().unwrap_or_else(|| "?".into()),
            f.name.clone(),
            kib(f.size),
            f.hex
                .as_ref()
                .map_or_else(String::new, sovd_client::intel_hex::HexSummary::span),
            f.target.clone().unwrap_or_default(),
            f.problem
                .clone()
                .or_else(|| f.guessed().then(|| "id guessed from name".into()))
                .unwrap_or_default(),
        ]);
    }
    t.write(out)?;
    for i in &set.ignored {
        writeln!(out, "ignored  {i}")?;
    }
    for m in &set.missing {
        writeln!(out, "missing  block {m}")?;
    }
    Ok(())
}

/// The set as a batch plan, resolved against the settings and flags.
fn resolve(
    args: &BlocksArgs,
    set: &BlockSet,
    settings: &Settings,
) -> Result<
    (
        fft_core::batch::BatchPlan,
        Vec<sovd_client::flash::FlashPlan>,
    ),
    CliError,
> {
    let mut plan = set.plan(&args.target);
    plan.continue_on_error = args.continue_on_error;
    plan.defaults.upload_to.clone_from(&args.upload_to);
    plan.defaults.updates_on.clone_from(&args.updates_on);
    plan.defaults.category.clone_from(&args.category);
    if args.automated {
        plan.defaults.mode = Some(FlashMode::Automated);
    } else if args.stepwise {
        plan.defaults.mode = Some(FlashMode::Stepwise);
    }
    let plans = plan
        .resolve(Path::new(""), settings)
        .map_err(|e| CliError::Usage(e.to_string()))?;
    Ok((plan, plans))
}

fn not_ready(set: &BlockSet) -> CliError {
    CliError::Usage(format!(
        "not flashing: {}. Fix the files, or set the block naming with --pattern \
         (see `fft-sovd flash-blocks --help`).",
        set.problems.join("; ")
    ))
}

/// `--dry-run`: the mapping, without a server. Exit 2 on problems.
pub fn dry_run(
    args: &BlocksArgs,
    settings: &Settings,
    json: bool,
    out: &mut impl Write,
) -> Result<(), CliError> {
    let set = open(args, settings)?;
    if json {
        emit_json(out, &set)?;
    } else {
        print_set(&set, out)?;
    }
    if !set.ready() {
        return Err(not_ready(&set));
    }
    let (_, plans) = resolve(args, &set, settings)?;
    if !json {
        writeln!(
            out,
            "{} blocks would be flashed in this order (dry run, nothing sent).",
            plans.len()
        )?;
    }
    Ok(())
}

pub async fn run(
    client: &SovdClient,
    args: &BlocksArgs,
    settings: &Settings,
    json: bool,
    verbose: bool,
    log: &fft_core::activity::ActivityLog,
    out: &mut impl Write,
) -> Result<(), CliError> {
    let set = open(args, settings)?;
    if !json {
        print_set(&set, out)?;
    }
    let mapping = set
        .files
        .iter()
        .map(|f| format!("{}={}", f.block.as_deref().unwrap_or("?"), f.name))
        .collect::<Vec<_>>()
        .join(", ");
    log.log(
        "flash",
        &format!(
            "blocks from {} for {}: {mapping}",
            set.source.display(),
            args.target
        ),
    );
    if !set.ready() {
        log.log(
            "flash",
            &format!("blocks not flashed: {}", set.problems.join("; ")),
        );
        return Err(not_ready(&set));
    }
    let guessed = set.guessed();
    if !guessed.is_empty() && !args.yes {
        let names = guessed
            .iter()
            .map(|f| format!("{} -> {}", f.name, f.block.as_deref().unwrap_or("?")))
            .collect::<Vec<_>>()
            .join(", ");
        if !confirm(&format!(
            "Block ids were guessed from the file names ({names}). Flash in this order? [y/N] "
        ))? {
            log.log("flash", "blocks not flashed: guessed mapping not confirmed");
            return Err(CliError::Usage(format!(
                "not flashing: block ids were guessed from the file names ({names}). \
                 Check them with --dry-run, then pass --yes, or set the naming with --pattern."
            )));
        }
    }
    let (plan, plans) = resolve(args, &set, settings)?;
    let options = RunOptions {
        continue_on_error: args.continue_on_error,
        versions: fft_core::batch::VersionPolicy {
            check: !args.no_version_check && settings.flash.check_version,
            require_change: settings.flash.require_version_change,
        },
        json,
        verbose,
    };
    // `set` keeps an unpacked archive on disk until the run ends.
    let result = run_plans(client, &plan, &plans, options, log, out).await;
    drop(set);
    result
}
