//! `fft-sovd overview`: every component with its software version and fault
//! count, like the desktop app's component list.

use std::io::Write;

use serde::Serialize;
use sovd_client::{EntityRef, FaultQuery, SovdClient};

use crate::table::Table;
use crate::CliError;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    id: String,
    name: String,
    /// `None`: the component reports no `sw.version`.
    sw_version: Option<String>,
    /// `None`: no faults resource (or it could not be read).
    faults: Option<usize>,
}

pub(crate) async fn run(
    client: &SovdClient,
    json: bool,
    out: &mut impl Write,
) -> Result<(), CliError> {
    let components = client.list_components().await?;
    let reads = components.into_iter().map(|c| async move {
        let entity = EntityRef::component(&c.id);
        let all = FaultQuery::default();
        let (version, faults) = tokio::join!(
            sovd_client::flash::software_version(client, &entity),
            client.list_faults(&entity, &all),
        );
        Row {
            id: c.id,
            name: c.name,
            sw_version: version.ok().flatten(),
            faults: faults.ok().map(|f| f.len()),
        }
    });
    let rows = futures_util::future::join_all(reads).await;
    if json {
        serde_json::to_writer_pretty(&mut *out, &rows)?;
        writeln!(out)?;
        return Ok(());
    }
    let mut t = Table::new(["ID", "NAME", "SOFTWARE", "FAULTS"]);
    for r in &rows {
        t.row([
            r.id.clone(),
            r.name.clone(),
            r.sw_version.clone().unwrap_or_else(|| "unknown".to_owned()),
            r.faults.map_or_else(|| "-".to_owned(), |n| n.to_string()),
        ]);
    }
    t.write(out)?;
    let total: usize = rows.iter().filter_map(|r| r.faults).sum();
    let with = rows
        .iter()
        .filter(|r| r.faults.is_some_and(|n| n > 0))
        .count();
    writeln!(
        out,
        "\n{} components, {total} faults on {with} of them",
        rows.len()
    )?;
    Ok(())
}
