//! Operations: list, start, poll and stop. Each command matches an
//! `fft-sovd operations` command; the frontend polls `operation_status`
//! like `fft-sovd operations run` does.

use serde_json::Value;
use sovd_client::operations::{ExecutionStatus, OperationSummary, Started};
use sovd_client::EntityRef;
use tauri::State;

use crate::error::CommandResult;
use crate::state::AppState;

fn path(e: &EntityRef) -> String {
    e.segments().join("/")
}

/// `fft-sovd operations list ENTITY`
#[tauri::command]
pub async fn list_operations(
    state: State<'_, AppState>,
    entity: EntityRef,
) -> CommandResult<Vec<OperationSummary>> {
    state
        .track("operations list", &path(&entity), async {
            Ok(state.client().await?.list_operations(&entity).await?)
        })
        .await
}

/// `fft-sovd operations run ENTITY ID --no-wait`: starts it.
#[tauri::command]
pub async fn start_operation(
    state: State<'_, AppState>,
    entity: EntityRef,
    id: String,
    parameters: Option<Value>,
) -> CommandResult<Started> {
    let target = match &parameters {
        Some(p) => format!("{} {id} {p}", path(&entity)),
        None => format!("{} {id}", path(&entity)),
    };
    state
        .track("operations run", &target, async {
            Ok(state
                .client()
                .await?
                .start_operation(&entity, &id, parameters.as_ref())
                .await?)
        })
        .await
}

/// `fft-sovd operations status ENTITY ID EXEC`. Polled, so not logged
/// until it ends.
#[tauri::command]
pub async fn operation_status(
    state: State<'_, AppState>,
    entity: EntityRef,
    id: String,
    execution: String,
) -> CommandResult<ExecutionStatus> {
    let st = state
        .client()
        .await?
        .execution_status(&entity, &id, &execution)
        .await?;
    if !st.is_running() {
        let error = st.error_text();
        state.log().log(
            "operation",
            &format!(
                "{} {id} {execution} {}{}",
                path(&entity),
                st.status,
                error.map_or_else(String::new, |e| format!(": {e}"))
            ),
        );
    }
    Ok(st)
}

/// `fft-sovd operations stop ENTITY ID EXEC`
#[tauri::command]
pub async fn stop_operation(
    state: State<'_, AppState>,
    entity: EntityRef,
    id: String,
    execution: String,
) -> CommandResult<()> {
    state
        .track(
            "operations stop",
            &format!("{} {id} {execution}", path(&entity)),
            async {
                Ok(state
                    .client()
                    .await?
                    .stop_execution(&entity, &id, &execution)
                    .await?)
            },
        )
        .await
}
