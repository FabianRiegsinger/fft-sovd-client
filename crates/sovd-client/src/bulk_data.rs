//! Bulk data (ISO 17978): files an entity stores, such as uploaded update
//! packages, logs or calibration sets, grouped into categories.
//!
//! | Method | Path | Answer |
//! | --- | --- | --- |
//! | [`SovdClient::bulk_data_categories`] | `GET {entity}/bulk-data` | `{"items": ["updates", ...]}` |
//! | [`SovdClient::list_bulk_data`] | `GET {entity}/bulk-data/{category}` | `{"items": [descriptor]}` |
//! | [`SovdClient::download_bulk_data`] | `GET {entity}/bulk-data/{category}/{id}` | the file |
//! | [`SovdClient::delete_bulk_data`] | `DELETE {entity}/bulk-data/{category}/{id}` | `204` |
//! | [`SovdClient::delete_bulk_data_category`] | `DELETE {entity}/bulk-data/{category}` | deleted ids and errors |
//!
//! Uploading lives in [`crate::updates`], next to the flash flow that uses it.

use std::path::Path;

use futures_util::StreamExt;
use reqwest::Method;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;

use crate::client::SovdClient;
use crate::entity::EntityRef;
use crate::error::{Error, Result};
use crate::models::GenericError;

/// One file in a bulk-data category.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BulkDataDescriptor {
    pub id: String,
    #[serde(default)]
    pub mimetype: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub creation_date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_modified: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash_algorithm: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
}

/// What deleting a whole category did.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DeleteBulkDataResult {
    #[serde(default)]
    pub deleted_ids: Vec<String>,
    #[serde(default)]
    pub errors: Vec<DeleteBulkDataError>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeleteBulkDataError {
    pub id: String,
    pub error: GenericError,
}

/// A category name, as servers write it: a plain string or `{"id": ...}`.
#[derive(Deserialize)]
#[serde(untagged)]
enum CategoryItem {
    Name(String),
    Object { id: String },
}

fn segments<'a>(entity: &'a EntityRef, tail: &[&'a str]) -> Vec<&'a str> {
    let mut s = entity.segments();
    s.push("bulk-data");
    s.extend_from_slice(tail);
    s
}

impl SovdClient {
    /// `GET {entity}/bulk-data`: the categories the entity stores files in.
    ///
    /// # Errors
    /// Request, status or decode errors; 404 when the entity has no bulk data.
    pub async fn bulk_data_categories(&self, entity: &EntityRef) -> Result<Vec<String>> {
        let items: Vec<CategoryItem> = self.list(&segments(entity, &[]), &[]).await?;
        Ok(items
            .into_iter()
            .map(|i| match i {
                CategoryItem::Name(n) | CategoryItem::Object { id: n } => n,
            })
            .collect())
    }

    /// `GET {entity}/bulk-data/{category}`: the files of one category.
    ///
    /// # Errors
    /// Request, status or decode errors.
    pub async fn list_bulk_data(
        &self,
        entity: &EntityRef,
        category: &str,
    ) -> Result<Vec<BulkDataDescriptor>> {
        self.list(&segments(entity, &[category]), &[]).await
    }

    /// `GET {entity}/bulk-data/{category}/{id}`: streams the file to `dest`
    /// and returns how many bytes were written. `on_progress` gets
    /// `(written, total)`, total from `Content-Length` when the server sends
    /// one. A failed download removes the partial file.
    ///
    /// # Errors
    /// Request or status errors, or `dest` cannot be written.
    pub async fn download_bulk_data(
        &self,
        entity: &EntityRef,
        category: &str,
        id: &str,
        dest: &Path,
        on_progress: Option<&(dyn Fn(u64, Option<u64>) + Send + Sync)>,
    ) -> Result<u64> {
        let url = self.url(&segments(entity, &[category, id]))?;
        let resp = self
            .request(Method::GET, url)
            .header(reqwest::header::ACCEPT, "*/*")
            .send()
            .await
            .map_err(Error::Transport)?;
        let status = resp.status();
        if !status.is_success() {
            let bytes = resp.bytes().await.map_err(Error::Transport)?;
            let body = serde_json::from_slice::<GenericError>(&bytes)
                .ok()
                .map(Box::new);
            let raw = body
                .is_none()
                .then(|| String::from_utf8_lossy(&bytes).into_owned());
            return Err(Error::Status { status, body, raw });
        }
        let total = resp.content_length();
        let result = async {
            let mut file = tokio::fs::File::create(dest).await?;
            let mut written: u64 = 0;
            let mut stream = resp.bytes_stream();
            while let Some(chunk) = stream.next().await {
                let chunk = chunk.map_err(std::io::Error::other)?;
                file.write_all(&chunk).await?;
                written = written.saturating_add(chunk.len() as u64);
                if let Some(cb) = on_progress {
                    cb(written, total);
                }
            }
            file.flush().await?;
            Ok::<u64, std::io::Error>(written)
        }
        .await;
        match result {
            Ok(n) => Ok(n),
            Err(e) => {
                let _ = tokio::fs::remove_file(dest).await;
                Err(Error::Io(e))
            }
        }
    }

    /// `DELETE {entity}/bulk-data/{category}/{id}`: deletes one file.
    ///
    /// # Errors
    /// Request or status errors; 404 for an unknown id.
    pub async fn delete_bulk_data(
        &self,
        entity: &EntityRef,
        category: &str,
        id: &str,
    ) -> Result<()> {
        let url = self.url(&segments(entity, &[category, id]))?;
        self.send_empty(self.request(Method::DELETE, url)).await
    }

    /// `DELETE {entity}/bulk-data/{category}`: deletes every file of a
    /// category. Files the server could not delete are listed in `errors`.
    ///
    /// # Errors
    /// Request or status errors.
    pub async fn delete_bulk_data_category(
        &self,
        entity: &EntityRef,
        category: &str,
    ) -> Result<DeleteBulkDataResult> {
        let url = self.url(&segments(entity, &[category]))?;
        let resp = self
            .request(Method::DELETE, url)
            .send()
            .await
            .map_err(Error::Transport)?;
        let status = resp.status();
        let bytes = resp.bytes().await.map_err(Error::Transport)?;
        if !status.is_success() {
            let body = serde_json::from_slice::<GenericError>(&bytes)
                .ok()
                .map(Box::new);
            let raw = body
                .is_none()
                .then(|| String::from_utf8_lossy(&bytes).into_owned());
            return Err(Error::Status { status, body, raw });
        }
        // 204 or an empty body: the server did not say what it deleted.
        Ok(serde_json::from_slice(&bytes).unwrap_or_default())
    }
}
