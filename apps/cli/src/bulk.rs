//! `fft-sovd bulk-data`: the files an entity stores (uploaded packages,
//! logs, ...): list, download, upload and delete them.

use std::io::Write;
use std::path::{Path, PathBuf};

use fft_core::settings::Settings;
use sovd_client::bulk_data::BulkDataDescriptor;
use sovd_client::{EntityRef, SovdClient};

use crate::table::Table;
use crate::{emit_json, BulkCmd, CliError, EntityArg};

/// `--on`, else the `flash.uploadTo` setting (where `flash` uploads to).
fn holder(on: Option<&EntityArg>, settings: &Settings) -> Result<EntityRef, CliError> {
    if let Some(e) = on {
        return Ok(e.0.clone());
    }
    let s = settings.flash.upload_to.trim();
    let s = if s.is_empty() {
        "apps/update-example"
    } else {
        s
    };
    s.parse::<EntityArg>()
        .map(|e| e.0)
        .map_err(|e| CliError::Usage(format!("setting flash.uploadTo: {e}")))
}

/// One row of `bulk-data list --json`: the descriptor plus its category.
#[derive(serde::Serialize)]
struct Row<'a> {
    category: &'a str,
    #[serde(flatten)]
    file: &'a BulkDataDescriptor,
}

/// `4.8 MB`, `293 KB`, `12 B` (1024-based, like the desktop app).
pub fn human_size(n: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let f = n as f64;
    if n < 1024 {
        format!("{n} B")
    } else if n < 1024 * 1024 {
        format!("{:.0} KB", f / 1024.0)
    } else {
        format!("{:.1} MB", f / 1024.0 / 1024.0)
    }
}

pub async fn run(
    client: &SovdClient,
    cmd: &BulkCmd,
    settings: &Settings,
    json: bool,
    out: &mut impl Write,
) -> Result<(), CliError> {
    match cmd {
        BulkCmd::Categories { on } => {
            let on = holder(on.as_ref(), settings)?;
            let cats = client.bulk_data_categories(&on).await?;
            if json {
                return emit_json(out, &cats);
            }
            if cats.is_empty() {
                writeln!(out, "(none)")?;
            }
            for c in cats {
                writeln!(out, "{c}")?;
            }
        }
        BulkCmd::List { category, on } => {
            let on = holder(on.as_ref(), settings)?;
            list(client, &on, category.as_deref(), json, out).await?;
        }
        BulkCmd::Download {
            category,
            id,
            output,
            on,
        } => {
            let on = holder(on.as_ref(), settings)?;
            let dest = download_target(output.as_deref(), id);
            let n = client
                .download_bulk_data(&on, category, id, &dest, None)
                .await?;
            if json {
                return emit_json(out, &serde_json::json!({ "path": dest, "bytes": n }));
            }
            writeln!(out, "Saved {} ({})", dest.display(), human_size(n))?;
        }
        BulkCmd::Upload {
            file,
            category,
            id,
            on,
        } => {
            let on = holder(on.as_ref(), settings)?;
            let category = category
                .clone()
                .unwrap_or_else(|| settings.flash.category.clone());
            let r = client
                .upload_bulk_data_file(&on, &category, file, id.as_deref(), None)
                .await?;
            if json {
                return emit_json(
                    out,
                    &serde_json::json!({ "category": r.category, "id": r.id, "uri": r.uri() }),
                );
            }
            writeln!(out, "Uploaded {} as {}", file.display(), r.uri())?;
        }
        BulkCmd::Delete {
            category,
            ids,
            all,
            on,
        } => {
            let on = holder(on.as_ref(), settings)?;
            delete(client, &on, category, ids, *all, json, out).await?;
        }
    }
    Ok(())
}

async fn list(
    client: &SovdClient,
    on: &EntityRef,
    category: Option<&str>,
    json: bool,
    out: &mut impl Write,
) -> Result<(), CliError> {
    let cats = match category {
        Some(c) => vec![c.to_owned()],
        None => client.bulk_data_categories(on).await?,
    };
    let lists =
        futures_util::future::try_join_all(cats.iter().map(|c| client.list_bulk_data(on, c)))
            .await?;
    let rows: Vec<Row<'_>> = cats
        .iter()
        .zip(&lists)
        .flat_map(|(c, files)| {
            files.iter().map(move |f| Row {
                category: c,
                file: f,
            })
        })
        .collect();
    if json {
        return emit_json(out, &rows);
    }
    let mut t = Table::new(["CATEGORY", "ID", "SIZE", "CREATED", "HASH"]);
    for r in &rows {
        let f = r.file;
        t.row([
            r.category.to_owned(),
            f.id.clone(),
            f.size.map_or_else(String::new, human_size),
            f.creation_date.clone().unwrap_or_default(),
            f.hash.as_deref().map_or_else(String::new, |h| {
                let short: String = h.chars().take(12).collect();
                match &f.hash_algorithm {
                    Some(a) => format!("{a}:{short}…"),
                    None => format!("{short}…"),
                }
            }),
        ]);
    }
    t.write(out)?;
    Ok(())
}

async fn delete(
    client: &SovdClient,
    on: &EntityRef,
    category: &str,
    ids: &[String],
    all: bool,
    json: bool,
    out: &mut impl Write,
) -> Result<(), CliError> {
    if all {
        let r = client.delete_bulk_data_category(on, category).await?;
        if json {
            return emit_json(out, &r);
        }
        for id in &r.deleted_ids {
            writeln!(out, "Deleted {category}/{id}")?;
        }
        for e in &r.errors {
            writeln!(out, "Not deleted {category}/{}: {}", e.id, e.error.message)?;
        }
        if r.deleted_ids.is_empty() && r.errors.is_empty() {
            writeln!(out, "Deleted everything in {category}")?;
        }
        if !r.errors.is_empty() {
            return Err(CliError::Failed(format!(
                "{} of {} files not deleted",
                r.errors.len(),
                r.errors.len().saturating_add(r.deleted_ids.len())
            )));
        }
    } else {
        for id in ids {
            client.delete_bulk_data(on, category, id).await?;
            if !json {
                writeln!(out, "Deleted {category}/{id}")?;
            }
        }
        if json {
            return emit_json(out, &serde_json::json!({ "deleted_ids": ids }));
        }
    }
    Ok(())
}

/// `-o` as given; a directory gets the id as file name; none: `./<id>`.
fn download_target(output: Option<&Path>, id: &str) -> PathBuf {
    let name = Path::new(id)
        .file_name()
        .map_or_else(|| PathBuf::from("bulk-data.bin"), PathBuf::from);
    match output {
        Some(p) if p.is_dir() => p.join(name),
        // `-o new-dir/`: a directory that does not exist yet.
        Some(p) if p.as_os_str().to_string_lossy().ends_with(['/', '\\']) => {
            let _ = std::fs::create_dir_all(p);
            p.join(name)
        }
        Some(p) => p.to_path_buf(),
        None => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_well() {
        assert_eq!(human_size(12), "12 B");
        assert_eq!(human_size(300_000), "293 KB");
        assert_eq!(human_size(5_000_000), "4.8 MB");
    }

    #[test]
    fn download_names_never_escape_the_directory() {
        assert_eq!(download_target(None, "fw.bin"), PathBuf::from("fw.bin"));
        assert_eq!(download_target(None, "../../etc/x"), PathBuf::from("x"));
        let dir = std::env::temp_dir();
        assert_eq!(download_target(Some(&dir), "fw.bin"), dir.join("fw.bin"));
    }
}
