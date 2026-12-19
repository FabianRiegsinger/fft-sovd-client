//! Files an entity stores (bulk data); `fft-sovd bulk-data` in the CLI.

use serde::Serialize;
use sovd_client::bulk_data::{BulkDataDescriptor, DeleteBulkDataResult};
use sovd_client::EntityRef;
use tauri::State;

use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

fn path(e: &EntityRef) -> String {
    e.segments().join("/")
}

#[derive(Serialize)]
pub struct BulkCategory {
    pub category: String,
    pub files: Vec<BulkDataDescriptor>,
    /// Why this category could not be listed, if it could not.
    pub error: Option<String>,
}

/// `fft-sovd bulk-data list --on ENTITY`: every category with its files.
#[tauri::command]
pub async fn list_bulk_data(
    state: State<'_, AppState>,
    entity: EntityRef,
) -> CommandResult<Vec<BulkCategory>> {
    state
        .track("bulk-data list", &path(&entity), async {
            let client = state.client().await?;
            let cats = client.bulk_data_categories(&entity).await?;
            let lists = futures_util::future::join_all(
                cats.iter().map(|c| client.list_bulk_data(&entity, c)),
            )
            .await;
            Ok(cats
                .into_iter()
                .zip(lists)
                .map(|(category, r)| match r {
                    Ok(files) => BulkCategory {
                        category,
                        files,
                        error: None,
                    },
                    Err(e) => BulkCategory {
                        category,
                        files: Vec::new(),
                        error: Some(e.to_string()),
                    },
                })
                .collect())
        })
        .await
}

/// `fft-sovd bulk-data download CATEGORY ID -o PATH --on ENTITY`; returns the
/// bytes written.
#[tauri::command]
pub async fn download_bulk_data(
    state: State<'_, AppState>,
    entity: EntityRef,
    category: String,
    id: String,
    path: String,
) -> CommandResult<u64> {
    state
        .track(
            "bulk-data download",
            &format!("{category}/{id} -> {path}"),
            async {
                Ok(state
                    .client()
                    .await?
                    .download_bulk_data(&entity, &category, &id, std::path::Path::new(&path), None)
                    .await?)
            },
        )
        .await
}

/// `fft-sovd bulk-data upload FILE --category CATEGORY --on ENTITY`;
/// returns the `bulk-data://` URI.
#[tauri::command]
pub async fn upload_bulk_data(
    state: State<'_, AppState>,
    entity: EntityRef,
    category: String,
    path: String,
) -> CommandResult<String> {
    state
        .track(
            "bulk-data upload",
            &format!("{path} -> {category}"),
            async {
                let r = state
                    .client()
                    .await?
                    .upload_bulk_data_file(
                        &entity,
                        &category,
                        std::path::Path::new(&path),
                        None,
                        None,
                    )
                    .await
                    .map_err(|e| CommandError::Sovd(e.to_string()))?;
                Ok(r.uri())
            },
        )
        .await
}

/// `fft-sovd bulk-data delete CATEGORY ID --on ENTITY`
#[tauri::command]
pub async fn delete_bulk_data(
    state: State<'_, AppState>,
    entity: EntityRef,
    category: String,
    id: String,
) -> CommandResult<()> {
    state
        .track("bulk-data delete", &format!("{category}/{id}"), async {
            Ok(state
                .client()
                .await?
                .delete_bulk_data(&entity, &category, &id)
                .await?)
        })
        .await
}

/// `fft-sovd bulk-data delete CATEGORY --all --on ENTITY`
#[tauri::command]
pub async fn delete_bulk_data_category(
    state: State<'_, AppState>,
    entity: EntityRef,
    category: String,
) -> CommandResult<DeleteBulkDataResult> {
    state
        .track("bulk-data delete", &format!("{category} --all"), async {
            Ok(state
                .client()
                .await?
                .delete_bulk_data_category(&entity, &category)
                .await?)
        })
        .await
}
