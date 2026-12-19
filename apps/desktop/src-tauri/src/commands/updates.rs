//! Updates registered on the server; `fft-sovd updates` in the CLI.

use sovd_client::updates::UpdateSummary;
use sovd_client::EntityRef;
use tauri::State;

use crate::error::CommandResult;
use crate::state::AppState;

fn holder(on: Option<&EntityRef>) -> String {
    on.map_or_else(|| "vehicle".into(), |e| e.segments().join("/"))
}

/// `fft-sovd updates list [--on ENTITY]`
#[tauri::command]
pub async fn list_updates(
    state: State<'_, AppState>,
    on: Option<EntityRef>,
) -> CommandResult<Vec<UpdateSummary>> {
    state
        .track("updates list", &holder(on.as_ref()), async {
            Ok(state.client().await?.update_summaries(on.as_ref()).await?)
        })
        .await
}

/// `fft-sovd updates delete ID`
#[tauri::command]
pub async fn delete_update(
    state: State<'_, AppState>,
    on: Option<EntityRef>,
    id: String,
) -> CommandResult<()> {
    state
        .track("updates delete", &id, async {
            Ok(state
                .client()
                .await?
                .delete_update(on.as_ref(), &id)
                .await?)
        })
        .await
}

/// `fft-sovd updates prune`: deletes every completed or failed update and
/// returns their ids.
#[tauri::command]
pub async fn prune_updates(
    state: State<'_, AppState>,
    on: Option<EntityRef>,
) -> CommandResult<Vec<String>> {
    state
        .track("updates prune", &holder(on.as_ref()), async {
            let client = state.client().await?;
            let mut deleted = Vec::new();
            for u in client.update_summaries(on.as_ref()).await? {
                if u.is_finished() {
                    client.delete_update(on.as_ref(), &u.id).await?;
                    deleted.push(u.id);
                }
            }
            Ok(deleted)
        })
        .await
}
