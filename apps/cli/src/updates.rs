//! `fft-sovd updates`: the updates registered on the server.

use std::io::Write;

use fft_core::settings::Settings;
use sovd_client::updates::{UpdateState, UpdateSummary};
use sovd_client::{EntityRef, SovdClient};

use crate::table::Table;
use crate::{emit_json, CliError, EntityArg, UpdatesCmd};

/// `--on`, else the `flash.updatesOn` setting, else vehicle level.
fn holder(on: Option<&EntityArg>, settings: &Settings) -> Result<Option<EntityRef>, CliError> {
    if let Some(e) = on {
        return Ok(Some(e.0.clone()));
    }
    let s = settings.flash.updates_on.trim();
    if s.is_empty() {
        return Ok(None);
    }
    s.parse::<EntityArg>()
        .map(|e| Some(e.0))
        .map_err(|e| CliError::Usage(format!("setting flash.updatesOn: {e}")))
}

/// `execute completed`, `execute inProgress 40%`, or `registered` before
/// any phase ran.
pub fn status_text(u: &UpdateSummary) -> String {
    let Some(s) = &u.status else {
        return "registered".into();
    };
    let mut t = format!("{} {}", wire(&s.phase), wire(&s.status));
    if let (Some(p), UpdateState::InProgress) = (s.progress, s.status) {
        t = format!("{t} {p}%");
    }
    t
}

/// How a unit enum is spelled on the wire, e.g. `inProgress`.
fn wire(v: &impl serde::Serialize) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

pub async fn run(
    client: &SovdClient,
    cmd: &UpdatesCmd,
    settings: &Settings,
    json: bool,
    out: &mut impl Write,
) -> Result<(), CliError> {
    match cmd {
        UpdatesCmd::List { on } => {
            let on = holder(on.as_ref(), settings)?;
            let items = client.update_summaries(on.as_ref()).await?;
            if json {
                return emit_json(out, &items);
            }
            let mut t = Table::new(["ID", "NAME", "SIZE", "TARGETS", "STATUS"]);
            for u in &items {
                let d = u.detail.as_ref();
                t.row([
                    u.id.clone(),
                    d.map(|d| d.update_name.clone()).unwrap_or_default(),
                    d.map_or_else(String::new, |d| d.size.to_string()),
                    d.and_then(|d| d.updated_components.as_ref())
                        .map(|c| c.join(","))
                        .unwrap_or_default(),
                    status_text(u),
                ]);
            }
            t.write(out)?;
        }
        UpdatesCmd::Show { id, on } => {
            let on = holder(on.as_ref(), settings)?;
            let detail = client.get_update(on.as_ref(), id).await?;
            let status = client.update_status(on.as_ref(), id).await.ok();
            let u = UpdateSummary {
                id: id.clone(),
                detail: Some(detail),
                status,
            };
            if json {
                return emit_json(out, &u);
            }
            writeln!(out, "{}  {}", u.id, status_text(&u))?;
            if let Some(serde_json::Value::Object(d)) =
                u.detail.as_ref().and_then(|d| serde_json::to_value(d).ok())
            {
                for (k, v) in d.iter().filter(|(_, v)| !v.is_null()) {
                    let v = v.as_str().map_or_else(|| v.to_string(), str::to_owned);
                    writeln!(out, "  {k}: {v}")?;
                }
            }
            if let Some(m) = u
                .status
                .as_ref()
                .and_then(sovd_client::updates::UpdateStatus::error_message)
            {
                writeln!(out, "error: {m}")?;
            }
        }
        UpdatesCmd::Delete { ids, on } => {
            let on = holder(on.as_ref(), settings)?;
            for id in ids {
                client.delete_update(on.as_ref(), id).await?;
                if !json {
                    writeln!(out, "Deleted {id}")?;
                }
            }
            if json {
                emit_json(out, &serde_json::json!({ "deleted": ids }))?;
            }
        }
        UpdatesCmd::Prune { on } => {
            let on = holder(on.as_ref(), settings)?;
            let items = client.update_summaries(on.as_ref()).await?;
            let mut deleted = Vec::new();
            for u in items.iter().filter(|u| u.is_finished()) {
                client.delete_update(on.as_ref(), &u.id).await?;
                deleted.push(u.id.clone());
            }
            if json {
                return emit_json(out, &serde_json::json!({ "deleted": deleted }));
            }
            writeln!(
                out,
                "Deleted {} finished update{}, {} left",
                deleted.len(),
                if deleted.len() == 1 { "" } else { "s" },
                items.len().saturating_sub(deleted.len())
            )?;
        }
    }
    Ok(())
}
