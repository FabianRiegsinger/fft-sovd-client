//! `fft-sovd log`: read the activity log the app and the CLI write.

use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use fft_core::log_reader::{self, LogEntry, LogFilter};
use fft_core::settings::Settings;

use crate::{emit_json, Cli, CliError, LogCategory, LogCmd, LogShow, LogSource};

/// How often `--follow` looks for new lines.
const FOLLOW_POLL: Duration = Duration::from_millis(500);

/// The log file to read: `--log-file PATH`, else `logging.path` from the
/// settings, else the default location shared with the desktop app.
fn log_path(cli: &Cli, settings: &Settings) -> Result<PathBuf, CliError> {
    match &cli.log_file {
        Some(p) if !p.as_os_str().is_empty() => Ok(p.clone()),
        _ => settings.logging.file().ok_or_else(|| {
            CliError::Usage("no log directory on this system; pass --log-file PATH".into())
        }),
    }
}

pub async fn run(cli: &Cli, cmd: &LogCmd, out: &mut impl Write) -> Result<(), CliError> {
    let settings = cli.settings()?;
    let path = log_path(cli, &settings)?;
    match cmd {
        LogCmd::Path => {
            if cli.json {
                emit_json(
                    out,
                    &serde_json::json!({ "path": path, "exists": path.exists() }),
                )?;
            } else {
                writeln!(out, "{}", path.display())?;
            }
        }
        LogCmd::Show(args) => show(&path, args, cli.json, out).await?,
    }
    Ok(())
}

fn filter(args: &LogShow) -> LogFilter {
    LogFilter {
        sources: args.source.iter().map(|s| s.as_str().to_owned()).collect(),
        categories: args
            .category
            .iter()
            .map(|c| c.as_str().to_owned())
            .collect(),
        contains: args.grep.clone(),
    }
}

fn print(entry: &LogEntry, json: bool, out: &mut impl Write) -> Result<(), CliError> {
    if json {
        serde_json::to_writer(&mut *out, entry)?;
        writeln!(out)?;
    } else if entry.category.is_empty() {
        writeln!(out, "{}", entry.text)?;
    } else {
        writeln!(
            out,
            "{} {:<3} {:<7} {}",
            entry.time, entry.source, entry.category, entry.text
        )?;
    }
    Ok(())
}

async fn show(
    path: &std::path::Path,
    args: &LogShow,
    json: bool,
    out: &mut impl Write,
) -> Result<(), CliError> {
    let filter = filter(args);
    let entries = log_reader::tail(path, args.lines, &filter)?;
    if !json && entries.is_empty() && !args.follow {
        if path.exists() {
            writeln!(out, "No matching log entries in {}", path.display())?;
        } else {
            writeln!(
                out,
                "No log yet at {}. The desktop app writes it while logging is on; the CLI \
                 writes it with --log-file or `fft-sovd config set logging.cli true`.",
                path.display()
            )?;
        }
        return Ok(());
    }
    for e in &entries {
        print(e, json, out)?;
    }
    if !args.follow {
        return Ok(());
    }
    out.flush()?;
    let mut offset = std::fs::metadata(path).map_or(0, |m| m.len());
    let ctrl_c = tokio::signal::ctrl_c();
    tokio::pin!(ctrl_c);
    loop {
        tokio::select! {
            _ = &mut ctrl_c => return Ok(()),
            () = tokio::time::sleep(FOLLOW_POLL) => {}
        }
        let (more, next) = log_reader::read_from(path, offset)?;
        offset = next;
        for e in more.iter().filter(|e| filter.matches(e)) {
            print(e, json, out)?;
        }
        out.flush()?;
    }
}

impl LogSource {
    fn as_str(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::Cli => "cli",
        }
    }
}

impl LogCategory {
    fn as_str(self) -> &'static str {
        match self {
            Self::Usage => "usage",
            Self::Flash => "flash",
            Self::Detail => "detail",
            Self::Profile => "profile",
        }
    }
}
