//! Data, faults and snapshot commands.

use std::io::Write;

use sovd_client::models::DataCategory;
use sovd_client::{DataQuery, EntityRef, FaultQuery, SovdClient};

use crate::table::Table;
use crate::values;
use crate::{emit_json, CliError, DataCmd, FaultsCmd};

/// `fft-sovd snapshot`: one JSON document about `entity`, to stdout or a file.
pub(crate) async fn run_snapshot(
    client: &SovdClient,
    entity: &EntityRef,
    output: Option<&std::path::Path>,
    json: bool,
    out: &mut impl Write,
) -> Result<(), CliError> {
    let tool = concat!("fft-sovd ", env!("CARGO_PKG_VERSION"));
    let snap = fft_core::snapshot::take(client, entity, tool).await?;
    let Some(p) = output else {
        return emit_json(out, &snap);
    };
    let file = if p.is_dir() {
        p.join(fft_core::snapshot::file_name(&snap))
    } else {
        p.to_path_buf()
    };
    let text = serde_json::to_string_pretty(&snap)?;
    std::fs::write(&file, text + "\n")?;
    if json {
        return emit_json(out, &serde_json::json!({ "file": file }));
    }
    writeln!(
        out,
        "Saved {} ({} data values, {} faults) to {}",
        snap.entity,
        snap.data.len(),
        snap.faults.as_ref().map_or(0, Vec::len),
        file.display()
    )?;
    Ok(())
}

pub(crate) async fn run_data(
    client: &SovdClient,
    cmd: &DataCmd,
    json: bool,
    out: &mut impl Write,
) -> Result<(), CliError> {
    match cmd {
        DataCmd::List {
            entity,
            category,
            group,
            tag,
        } => {
            let q = data_query(category, group, tag);
            let items = client.list_data(&entity.0, &q).await?;
            if json {
                return emit_json(out, &items);
            }
            let mut t = Table::new(["ID", "NAME", "CATEGORY", "GROUPS"]);
            for d in &items {
                t.row([
                    d.id.clone(),
                    d.name.clone(),
                    d.category.as_str().to_owned(),
                    d.groups.as_deref().unwrap_or_default().join(","),
                ]);
            }
            t.write(out)?;
        }
        DataCmd::Values {
            entity,
            category,
            group,
            tag,
            watch,
        } => {
            let q = data_query(category, group, tag);
            values::run(client, &entity.0, &q, *watch, json, out).await?;
        }
        DataCmd::Read { entity, id, schema } => {
            let v = if *schema {
                client.read_data_with_schema(&entity.0, id).await?
            } else {
                client.read_data(&entity.0, id).await?
            };
            // A value has no fixed shape, so it is always printed as JSON;
            // without --json only the value itself.
            if json {
                emit_json(out, &v)?;
            } else {
                emit_json(out, &v.data)?;
                for e in v.errors.iter().flatten() {
                    let msg = e.error.as_ref().map_or("", |g| g.message.as_str());
                    writeln!(out, "error at {}: {msg}", e.path)?;
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn data_query(category: &[String], group: &[String], tag: &[String]) -> DataQuery {
    let mut q = DataQuery::default();
    for c in category {
        q = q.category(parse_category(c));
    }
    for g in group {
        q = q.group(g);
    }
    for t in tag {
        q = q.tag(t);
    }
    q
}

pub(crate) async fn run_faults(
    client: &SovdClient,
    cmd: &FaultsCmd,
    json: bool,
    out: &mut impl Write,
) -> Result<(), CliError> {
    match cmd {
        FaultsCmd::List {
            entity,
            severity,
            scope,
            tag,
            status,
        } => {
            let mut q = FaultQuery::default();
            if let Some(s) = severity {
                q = q.severity(*s);
            }
            if let Some(s) = scope {
                q = q.scope(s);
            }
            for t in tag {
                q = q.tag(t);
            }
            for (k, v) in status {
                q = q.status(k, v);
            }
            let items = client.list_faults(&entity.0, &q).await?;
            if json {
                return emit_json(out, &items);
            }
            let mut t = Table::new(["CODE", "NAME", "SEVERITY", "SCOPE"]);
            for f in &items {
                t.row([
                    f.display_code.clone().unwrap_or_else(|| f.code.clone()),
                    f.fault_name.clone(),
                    f.severity.map_or_else(String::new, |s| s.to_string()),
                    f.scope.clone().unwrap_or_default(),
                ]);
            }
            t.write(out)?;
        }
        FaultsCmd::Get { entity, code } => {
            let f = client.get_fault(&entity.0, code).await?;
            if json {
                return emit_json(out, &f);
            }
            let i = &f.item;
            writeln!(
                out,
                "{}  {}",
                i.display_code.as_deref().unwrap_or(&i.code),
                i.fault_name
            )?;
            if let Some(s) = i.severity {
                writeln!(out, "severity: {s}")?;
            }
            if let Some(status) = &i.status {
                writeln!(
                    out,
                    "status:   {}",
                    serde_json::Value::Object(status.clone())
                )?;
            }
            if let Some(env) = &f.environment_data {
                writeln!(out, "environment data:")?;
                emit_json(out, env)?;
            }
        }
        FaultsCmd::Clear {
            entity,
            codes,
            all,
            scope,
        } => {
            let only: &[String] = if *all { &[] } else { codes };
            let cleared =
                fft_core::faults::clear(client, &entity.0, only, scope.as_deref()).await?;
            if json {
                return emit_json(out, &serde_json::json!({ "cleared": cleared }));
            }
            let where_ = entity.0.segments().join("/");
            match cleared.len() {
                0 => writeln!(out, "No faults to clear on {where_}.")?,
                n => writeln!(
                    out,
                    "Cleared {n} fault{} on {}: {}",
                    if n == 1 { "" } else { "s" },
                    where_,
                    cleared.join(", ")
                )?,
            }
        }
    }
    Ok(())
}

pub(crate) fn parse_category(s: &str) -> DataCategory {
    serde_json::from_value(serde_json::Value::String(s.to_owned()))
        .unwrap_or_else(|_| DataCategory::Custom(s.to_owned()))
}

pub(crate) fn write_entities(
    out: &mut impl Write,
    json: bool,
    items: &[sovd_client::EntityReference],
) -> Result<(), CliError> {
    if json {
        return emit_json(out, &items);
    }
    let mut t = Table::new(["ID", "NAME", "TAGS"]);
    for e in items {
        t.row([
            e.id.clone(),
            e.name.clone(),
            e.tags.as_deref().unwrap_or_default().join(","),
        ]);
    }
    t.write(out)?;
    Ok(())
}

pub(crate) fn write_capabilities(
    out: &mut impl Write,
    caps: &sovd_client::EntityCapabilities,
) -> Result<(), CliError> {
    let offered: Vec<&str> = [
        ("components", &caps.components),
        ("apps", &caps.apps),
        ("areas", &caps.areas),
        ("functions", &caps.functions),
        ("data", &caps.data),
        ("data-lists", &caps.data_lists),
        ("faults", &caps.faults),
        ("operations", &caps.operations),
        ("configurations", &caps.configurations),
        ("bulk-data", &caps.bulk_data),
        ("updates", &caps.updates),
        ("modes", &caps.modes),
        ("locks", &caps.locks),
        ("logs", &caps.logs),
        ("subcomponents", &caps.subcomponents),
        ("subareas", &caps.subareas),
        ("hosts", &caps.hosts),
        ("contains", &caps.contains),
    ]
    .into_iter()
    .filter_map(|(name, link)| link.as_ref().map(|_| name))
    .collect();
    writeln!(out, "Offers: {}", offered.join(", "))?;
    Ok(())
}
