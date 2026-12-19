//! Read-only browsing: entities, their data and faults. Each command matches
//! an `fft-sovd` CLI command (noted per function).

use sovd_client::models::{DataMetadata, DataValue, Fault, FaultDetail};
use sovd_client::{
    DataQuery, EntityCapabilities, EntityKind, EntityRef, EntityReference, FaultQuery,
};
use tauri::State;

use crate::{error::CommandResult, state::AppState};

/// `fft-sovd list components`
#[tauri::command]
pub async fn list_components(state: State<'_, AppState>) -> CommandResult<Vec<EntityReference>> {
    Ok(state.client().await?.list_components().await?)
}

/// `fft-sovd list components|apps|areas`
#[tauri::command]
pub async fn list_entities(
    state: State<'_, AppState>,
    kind: EntityKind,
) -> CommandResult<Vec<EntityReference>> {
    let client = state.client().await?;
    Ok(match kind {
        EntityKind::App => client.list_apps().await?,
        EntityKind::Area => client.list_areas().await?,
        _ => client.list_components().await?,
    })
}

/// `fft-sovd entity ENTITY`
#[tauri::command]
pub async fn entity_details(
    state: State<'_, AppState>,
    entity: EntityRef,
) -> CommandResult<EntityCapabilities> {
    Ok(state.client().await?.entity(&entity).await?)
}

/// `fft-sovd data list ENTITY`
#[tauri::command]
pub async fn list_data(
    state: State<'_, AppState>,
    entity: EntityRef,
) -> CommandResult<Vec<DataMetadata>> {
    Ok(state
        .client()
        .await?
        .list_data(&entity, &DataQuery::default())
        .await?)
}

/// `fft-sovd data read ENTITY ID`
#[tauri::command]
pub async fn read_data(
    state: State<'_, AppState>,
    entity: EntityRef,
    id: String,
) -> CommandResult<DataValue> {
    Ok(state.client().await?.read_data(&entity, &id).await?)
}

/// `fft-sovd faults list ENTITY`
#[tauri::command]
pub async fn list_faults(
    state: State<'_, AppState>,
    entity: EntityRef,
) -> CommandResult<Vec<Fault>> {
    Ok(state
        .client()
        .await?
        .list_faults(&entity, &FaultQuery::default())
        .await?)
}

/// `fft-sovd faults get ENTITY CODE`
#[tauri::command]
pub async fn get_fault(
    state: State<'_, AppState>,
    entity: EntityRef,
    code: String,
) -> CommandResult<FaultDetail> {
    Ok(state.client().await?.get_fault(&entity, &code).await?)
}
