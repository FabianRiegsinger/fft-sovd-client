use sovd_client::EntityReference;
use tauri::State;

use crate::{error::CommandResult, state::AppState};

#[tauri::command]
pub async fn list_components(state: State<'_, AppState>) -> CommandResult<Vec<EntityReference>> {
    Ok(state.client().await?.list_components().await?)
}
