//! `fft-sovd diff`: what changed between two snapshots, or between a saved
//! snapshot and the entity right now.

use std::io::Write;
use std::path::Path;

use fft_core::snapshot_diff::{diff, short, Item, SnapshotDiff};
use serde_json::Value;

use sovd_client::SovdClient;

use crate::{emit_json, CliError, DiffArgs, EntityArg};

fn read(path: &Path) -> Result<Value, CliError> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| CliError::Usage(format!("cannot read {}: {e}", path.display())))?;
    serde_json::from_str(&text)
        .map_err(|e| CliError::Usage(format!("{} is not a snapshot: {e}", path.display())))
}

/// `client` is needed only without AFTER (to read the entity now).
pub async fn run(
    client: Option<&SovdClient>,
    args: &DiffArgs,
    json: bool,
    out: &mut impl Write,
) -> Result<(), CliError> {
    let before = read(&args.before)?;
    let after = if let Some(p) = &args.after {
        read(p)?
    } else {
        // Live: the entity the snapshot is of, unless --entity says otherwise.
        let entity = match &args.entity {
            Some(e) => e.0.clone(),
            None => {
                before
                    .get("entity")
                    .and_then(Value::as_str)
                    .ok_or_else(|| {
                        CliError::Usage("the snapshot names no entity; pass --entity".into())
                    })?
                    .parse::<EntityArg>()
                    .map_err(CliError::Usage)?
                    .0
            }
        };
        let client = client.ok_or_else(|| {
            CliError::Usage("comparing with the live entity needs a server".into())
        })?;
        let tool = concat!("fft-sovd ", env!("CARGO_PKG_VERSION"));
        serde_json::to_value(fft_core::snapshot::take(client, &entity, tool).await?)?
    };
    let d = diff(&before, &after);
    if json {
        emit_json(out, &d)?;
    } else {
        write_text(&d, out)?;
    }
    if args.exit_code && !d.is_empty() {
        return Err(CliError::Failed(format!("{} differences", d.len())));
    }
    Ok(())
}

fn write_text(d: &SnapshotDiff, out: &mut impl Write) -> Result<(), CliError> {
    let (ea, eb) = &d.entity;
    let target = if ea == eb {
        ea.clone()
    } else {
        format!("{ea} -> {eb}")
    };
    writeln!(out, "{target}: {} -> {}", d.taken_at.0, d.taken_at.1)?;
    if d.is_empty() {
        writeln!(out, "No differences.")?;
        return Ok(());
    }
    if let Some((a, b)) = &d.sw_version {
        writeln!(
            out,
            "~ software   {} -> {}",
            a.as_deref().unwrap_or("unknown"),
            b.as_deref().unwrap_or("unknown")
        )?;
    }
    section(out, "data", &d.data)?;
    section(out, "fault", &d.faults)?;
    section(out, "offers", &d.offers)?;
    writeln!(out, "{} differences", d.len())?;
    Ok(())
}

fn section(out: &mut impl Write, what: &str, items: &[Item]) -> Result<(), CliError> {
    for i in items {
        let label = match &i.name {
            Some(n) if n != &i.id => format!("{} ({n})", i.id),
            _ => i.id.clone(),
        };
        let values = match (&i.before, &i.after) {
            (Some(Value::Object(a)), Some(Value::Object(b))) if what == "fault" => {
                // Only the fields that changed, e.g. `status: {..} -> {..}`.
                let mut keys: Vec<&String> = a.keys().chain(b.keys()).collect();
                keys.sort();
                keys.dedup();
                keys.into_iter()
                    .filter(|k| a.get(*k) != b.get(*k))
                    .map(|k| format!("{k}: {} -> {}", short(a.get(k)), short(b.get(k))))
                    .collect::<Vec<_>>()
                    .join("; ")
            }
            (Some(a), Some(b)) => format!("{} -> {}", short(Some(a)), short(Some(b))),
            (None, Some(b)) if what == "data" => short(Some(b)),
            (Some(a), None) if what == "data" => short(Some(a)),
            _ => String::new(),
        };
        let line = format!("{} {what:<8} {label}  {values}", i.change.sign());
        writeln!(out, "{}", line.trim_end())?;
    }
    Ok(())
}
