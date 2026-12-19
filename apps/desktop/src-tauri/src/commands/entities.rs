//! Read-only browsing: entities, their data and faults. Each command matches
//! an `fft-sovd` CLI command (noted per function).

use fft_core::snapshot::DataEntry;
use sovd_client::models::{DataMetadata, DataValue, Fault, FaultDetail};
use sovd_client::{
    DataQuery, EntityCapabilities, EntityKind, EntityRef, EntityReference, FaultQuery,
};
use tauri::State;

fn path(e: &EntityRef) -> String {
    e.segments().join("/")
}

use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

/// `fft-sovd list components`
#[tauri::command]
pub async fn list_components(state: State<'_, AppState>) -> CommandResult<Vec<EntityReference>> {
    state
        .track("list components", "", async {
            Ok(state.client().await?.list_components().await?)
        })
        .await
}

/// `fft-sovd list components|apps|areas`
#[tauri::command]
pub async fn list_entities(
    state: State<'_, AppState>,
    kind: EntityKind,
) -> CommandResult<Vec<EntityReference>> {
    state
        .track("list", kind.collection(), async {
            let client = state.client().await?;
            Ok(match kind {
                EntityKind::App => client.list_apps().await?,
                EntityKind::Area => client.list_areas().await?,
                _ => client.list_components().await?,
            })
        })
        .await
}

/// `fft-sovd entity ENTITY`
#[tauri::command]
pub async fn entity_details(
    state: State<'_, AppState>,
    entity: EntityRef,
) -> CommandResult<EntityCapabilities> {
    state
        .track("entity", &path(&entity), async {
            Ok(state.client().await?.entity(&entity).await?)
        })
        .await
}

/// `fft-sovd data list ENTITY`
#[tauri::command]
pub async fn list_data(
    state: State<'_, AppState>,
    entity: EntityRef,
) -> CommandResult<Vec<DataMetadata>> {
    state
        .track("data list", &path(&entity), async {
            Ok(state
                .client()
                .await?
                .list_data(&entity, &DataQuery::default())
                .await?)
        })
        .await
}

/// `fft-sovd data read ENTITY ID`
#[tauri::command]
pub async fn read_data(
    state: State<'_, AppState>,
    entity: EntityRef,
    id: String,
) -> CommandResult<DataValue> {
    state
        .track("data read", &format!("{} {id}", path(&entity)), async {
            Ok(state.client().await?.read_data(&entity, &id).await?)
        })
        .await
}

/// `fft-sovd data values ENTITY [--watch]`: every value, read in parallel.
/// `live` reads (the Live switch, every few seconds) are not written to the
/// activity log, so it is not flooded.
#[tauri::command]
pub async fn read_values(
    state: State<'_, AppState>,
    entity: EntityRef,
    live: bool,
) -> CommandResult<Vec<DataEntry>> {
    let read = async {
        let client = state.client().await?;
        Ok(fft_core::snapshot::read_values(&client, &entity, &DataQuery::default()).await?)
    };
    if live {
        read.await
    } else {
        state.track("data values", &path(&entity), read).await
    }
}

/// `fft-sovd faults clear ENTITY CODE...`, or `--all` when `codes` is
/// empty. Returns the cleared codes.
#[tauri::command]
pub async fn clear_faults(
    state: State<'_, AppState>,
    entity: EntityRef,
    codes: Vec<String>,
) -> CommandResult<Vec<String>> {
    let target = format!(
        "{} {}",
        path(&entity),
        if codes.is_empty() {
            "--all".to_owned()
        } else {
            codes.join(" ")
        }
    );
    state
        .track("faults clear", &target, async {
            let client = state.client().await?;
            Ok(fft_core::faults::clear(&client, &entity, &codes, None).await?)
        })
        .await
}

/// `fft-sovd faults list ENTITY`
#[tauri::command]
pub async fn list_faults(
    state: State<'_, AppState>,
    entity: EntityRef,
) -> CommandResult<Vec<Fault>> {
    state
        .track("faults list", &path(&entity), async {
            Ok(state
                .client()
                .await?
                .list_faults(&entity, &FaultQuery::default())
                .await?)
        })
        .await
}

/// `fft-sovd faults get ENTITY CODE`
#[tauri::command]
pub async fn get_fault(
    state: State<'_, AppState>,
    entity: EntityRef,
    code: String,
) -> CommandResult<FaultDetail> {
    state
        .track("faults get", &format!("{} {code}", path(&entity)), async {
            Ok(state.client().await?.get_fault(&entity, &code).await?)
        })
        .await
}

/// `fft-sovd snapshot ENTITY -o PATH`: writes everything about the entity
/// as one JSON document and returns the path.
#[tauri::command]
pub async fn save_snapshot(
    state: State<'_, AppState>,
    entity: EntityRef,
    path: String,
) -> CommandResult<String> {
    state
        .track(
            "snapshot",
            &format!("{} -> {path}", self::path(&entity)),
            async {
                let client = state.client().await?;
                let tool = concat!("fft-sovd-client ", env!("CARGO_PKG_VERSION"));
                let snap = fft_core::snapshot::take(&client, &entity, tool).await?;
                let text = serde_json::to_string_pretty(&snap).unwrap_or_default();
                std::fs::write(&path, text + "\n")
                    .map_err(|e| CommandError::Sovd(format!("cannot write {path}: {e}")))?;
                Ok(path.clone())
            },
        )
        .await
}

/// `fft-sovd diff PATH --entity ENTITY`: what changed since the snapshot
/// at `path` was taken, comparing it with the entity now.
#[tauri::command]
pub async fn compare_snapshot(
    state: State<'_, AppState>,
    entity: EntityRef,
    path: String,
) -> CommandResult<fft_core::snapshot_diff::SnapshotDiff> {
    state
        .track(
            "diff",
            &format!("{path} -> {}", self::path(&entity)),
            async {
                let text = std::fs::read_to_string(&path)
                    .map_err(|e| CommandError::Sovd(format!("cannot read {path}: {e}")))?;
                let before: serde_json::Value = serde_json::from_str(&text)
                    .map_err(|e| CommandError::Sovd(format!("not a snapshot: {e}")))?;
                let client = state.client().await?;
                let tool = concat!("fft-sovd-client ", env!("CARGO_PKG_VERSION"));
                let now = fft_core::snapshot::take(&client, &entity, tool).await?;
                let after =
                    serde_json::to_value(&now).map_err(|e| CommandError::Sovd(e.to_string()))?;
                Ok(fft_core::snapshot_diff::diff(&before, &after))
            },
        )
        .await
}

/// `fft-sovd children ENTITY subcomponents|hosts|contains`
#[tauri::command]
pub async fn list_children(
    state: State<'_, AppState>,
    entity: EntityRef,
    relation: String,
) -> CommandResult<Vec<EntityReference>> {
    state
        .track(
            "children",
            &format!("{} {relation}", path(&entity)),
            async {
                let client = state.client().await?;
                Ok(match relation.as_str() {
                    "hosts" => client.hosts(&entity).await?,
                    "contains" => client.contains(&entity).await?,
                    "subcomponents" => client.subcomponents(&entity).await?,
                    other => return Err(CommandError::Sovd(format!("unknown relation {other:?}"))),
                })
            },
        )
        .await
}
