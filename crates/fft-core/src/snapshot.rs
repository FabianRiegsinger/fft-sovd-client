//! A snapshot of one entity: what it offers, its software version, every
//! data value and every fault, as one JSON document. The app's Export
//! button and `fft-sovd snapshot` write the same format, e.g. to attach to a
//! bug report or to compare an ECU before and after flashing.

use serde::Serialize;
use sovd_client::models::{DataMetadata, Fault};
use sovd_client::{DataQuery, EntityCapabilities, EntityRef, FaultQuery, SovdClient};

use crate::activity::timestamp;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// UTC, e.g. `2026-12-19T00:12:03.123Z`.
    pub taken_at: String,
    /// `fft-sovd-client 0.1.0` or `fft-sovd 0.1.0`.
    pub tool: String,
    pub base_url: String,
    /// `components/bcm`
    pub entity: String,
    pub capabilities: EntityCapabilities,
    pub sw_version: Option<String>,
    pub data: Vec<DataEntry>,
    /// `None` if the entity has no faults resource.
    pub faults: Option<Vec<Fault>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DataEntry {
    #[serde(flatten)]
    pub meta: DataMetadata,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<serde_json::Value>,
    /// Why the value could not be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Reads everything about `entity`. Data values are read in parallel; a
/// value that fails is recorded with its error instead of failing the whole
/// snapshot.
///
/// # Errors
/// The entity itself cannot be read.
pub async fn take(
    client: &SovdClient,
    entity: &EntityRef,
    tool: &str,
) -> sovd_client::Result<Snapshot> {
    let capabilities = client.entity(entity).await?;
    let data = if capabilities.data.is_some() {
        read_values(client, entity, &DataQuery::default())
            .await
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let faults = if capabilities.faults.is_some() {
        client
            .list_faults(entity, &FaultQuery::default())
            .await
            .ok()
    } else {
        None
    };
    let sw_version = sovd_client::flash::software_version(client, entity)
        .await
        .ok()
        .flatten();
    Ok(Snapshot {
        taken_at: timestamp(std::time::SystemTime::now()),
        tool: tool.to_owned(),
        base_url: client.base_url().to_string(),
        entity: entity.segments().join("/"),
        capabilities,
        sw_version,
        data,
        faults,
    })
}

/// Lists the data resources of `entity` that match `query` and reads every
/// value, in parallel. A value that fails is recorded with its error.
/// `fft-sovd data values` and the app's data table use this.
///
/// # Errors
/// The data resources cannot be listed.
pub async fn read_values(
    client: &SovdClient,
    entity: &EntityRef,
    query: &DataQuery,
) -> sovd_client::Result<Vec<DataEntry>> {
    let list = client.list_data(entity, query).await?;
    let reads = list.into_iter().map(|meta| async move {
        match client.read_data(entity, &meta.id).await {
            Ok(v) => DataEntry {
                meta,
                value: Some(v.data),
                error: None,
            },
            Err(e) => DataEntry {
                meta,
                value: None,
                error: Some(e.to_string()),
            },
        }
    });
    Ok(futures_util::future::join_all(reads).await)
}

/// `bcm-2026-12-19T001203Z.json`: a file name for a snapshot.
#[must_use]
pub fn file_name(s: &Snapshot) -> String {
    let id = s.entity.rsplit('/').next().unwrap_or("entity");
    let stamp: String = s
        .taken_at
        .chars()
        .take(19)
        .filter(|c| *c != ':' && *c != '-')
        .collect();
    format!("{id}-{stamp}Z.json")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn file_name_uses_the_id_and_a_compact_time() {
        let snap = Snapshot {
            taken_at: "2026-12-19T00:41:06.617Z".into(),
            tool: "t".into(),
            base_url: "http://x/".into(),
            entity: "components/bcm".into(),
            capabilities: serde_json::from_value(serde_json::json!({"id": "bcm", "name": "BCM"}))
                .unwrap(),
            sw_version: None,
            data: Vec::new(),
            faults: None,
        };
        assert_eq!(file_name(&snap), "bcm-20261219T004106Z.json");
    }
}
