//! SOVD software updates (ISO 17978-3 `updates` and `bulk-data` resources).
//!
//! Modeled on the Eclipse OpenSOVD reference server (opensovd-core,
//! `opensovd-server/src/routes/updates.rs` and `bulk_data.rs`):
//!
//! | Call                         | Request                                        | Answer                    |
//! |------------------------------|------------------------------------------------|---------------------------|
//! | [`SovdClient::upload_bulk_data`] | `POST {entity}/bulk-data/{category}` (octet-stream) | `201 {"id"}`      |
//! | [`SovdClient::register_update`]  | `POST [entity/]updates` (JSON manifest)    | `201 {"id"}` + Location   |
//! | [`SovdClient::list_updates`]     | `GET [entity/]updates`                     | `{"items": [id, ...]}`    |
//! | [`SovdClient::get_update`]       | `GET [entity/]updates/{id}`                | update details            |
//! | [`SovdClient::prepare_update`]   | `PUT [entity/]updates/{id}/prepare`        | `202` + Location (status) |
//! | [`SovdClient::execute_update`]   | `PUT [entity/]updates/{id}/execute`        | `202` + Location (status) |
//! | [`SovdClient::automated_update`] | `PUT [entity/]updates/{id}/automated`      | `202` + Location (status) |
//! | [`SovdClient::update_status`]    | `GET [entity/]updates/{id}/status`         | phase, status, progress   |
//! | [`SovdClient::delete_update`]    | `DELETE [entity/]updates/{id}`             | `204`                     |
//!
//! `[entity/]` is empty for vehicle-level updates (the common case), or the
//! path of a component/app, e.g. `components/ecu1/`.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use std::time::Duration;

use futures_util::StreamExt;
use reqwest::header::{CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_TYPE};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::{EntityRef, Error, Result, SovdClient};

/// The manifest that registers an update package (`POST /updates`).
///
/// Field names follow ISO 17978-3 as implemented by OpenSOVD. `targets` is
/// accepted on registration but never returned by the server.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UpdateManifest {
    /// Id to register the package under. The server generates one if absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub update_name: String,
    /// Total size of the package in bytes.
    pub size: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub automated: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_components: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<UpdateTarget>,
}

/// One file of an update package and the entity it is flashed to.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UpdateTarget {
    /// The entity the file is for, e.g. an ECU's component id.
    pub entity: String,
    /// Where the server finds the file, usually a [`BulkDataRef`] URI
    /// such as `bulk-data://updates/firmware-v1`.
    pub file: String,
    pub file_signature: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub routine: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub routine_signature: Option<String>,
}

/// Details of a registered update package (`GET /updates/{id}`).
/// One registered update, as [`SovdClient::update_summaries`] returns it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UpdateSummary {
    pub id: String,
    pub detail: Option<UpdateDetail>,
    pub status: Option<UpdateStatus>,
}

impl UpdateSummary {
    /// Completed or failed: nothing will happen to it any more.
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.status.as_ref().is_some_and(|s| {
            matches!(s.status, UpdateState::Completed | UpdateState::Failed)
                && (s.phase == UpdatePhase::Execute || s.status == UpdateState::Failed)
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UpdateDetail {
    #[serde(default)]
    pub id: Option<String>,
    pub update_name: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub automated: Option<bool>,
    #[serde(default)]
    pub origin: Option<Vec<String>>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub user_activity: Option<String>,
    #[serde(default)]
    pub preconditions: Option<String>,
    #[serde(default)]
    pub execution_conditions: Option<String>,
    /// Expected duration in seconds.
    #[serde(default)]
    pub duration: Option<u64>,
    #[serde(default)]
    pub updated_components: Option<Vec<String>>,
    #[serde(default)]
    pub affected_components: Option<Vec<String>>,
}

/// The phase an update is in.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum UpdatePhase {
    Prepare,
    Execute,
}

/// State of the current phase.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum UpdateState {
    #[serde(rename = "pending")]
    Pending,
    #[serde(rename = "inProgress")]
    InProgress,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "completed")]
    Completed,
    /// A value this client does not know yet; treated as still running.
    #[serde(other)]
    Unknown,
}

impl UpdateState {
    #[must_use]
    pub fn is_terminal(self) -> bool {
        matches!(self, UpdateState::Failed | UpdateState::Completed)
    }
}

/// Progress of one entity within an update (`subprogress`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EntityProgress {
    pub entity: String,
    pub status: UpdateState,
    #[serde(default)]
    pub progress: Option<u8>,
    #[serde(default)]
    pub error: Option<serde_json::Value>,
}

/// Answer of `GET /updates/{id}/status`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UpdateStatus {
    pub phase: UpdatePhase,
    pub status: UpdateState,
    /// Percent of the current phase, 0 to 100.
    #[serde(default)]
    pub progress: Option<u8>,
    #[serde(default)]
    pub subprogress: Option<Vec<EntityProgress>>,
    /// Human readable description of the current step.
    #[serde(default)]
    pub step: Option<String>,
    #[serde(default)]
    pub error: Option<serde_json::Value>,
}

impl UpdateStatus {
    /// The error message the server gave for a failed phase, if any.
    #[must_use]
    pub fn error_message(&self) -> Option<String> {
        let e = self.error.as_ref()?;
        Some(
            e.get("message")
                .and_then(|m| m.as_str())
                .map_or_else(|| e.to_string(), str::to_owned),
        )
    }
}

/// Points at a file stored in bulk data, as used in [`UpdateTarget::file`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BulkDataRef {
    pub category: String,
    pub id: String,
}

impl BulkDataRef {
    /// The `bulk-data://{category}/{id}` URI the OpenSOVD update providers resolve.
    #[must_use]
    pub fn uri(&self) -> String {
        format!("bulk-data://{}/{}", self.category, self.id)
    }
}

#[derive(Deserialize)]
struct IdResponse {
    id: String,
}

#[derive(Deserialize)]
struct ItemsResponse {
    items: Vec<String>,
}

/// Reports bytes sent so far and the total, while an upload runs.
pub type UploadProgress = Arc<dyn Fn(u64, u64) + Send + Sync>;

/// Upload requests can take far longer than the client's per-request timeout.
const UPLOAD_TIMEOUT: Duration = Duration::from_hours(1);

impl SovdClient {
    fn updates_url(&self, entity: Option<&EntityRef>, tail: &[&str]) -> Result<Url> {
        let mut segs = entity.map_or_else(Vec::new, EntityRef::segments);
        segs.push("updates");
        segs.extend_from_slice(tail);
        self.url(&segs)
    }

    /// Lists the ids of the update packages known to the server.
    ///
    /// # Errors
    /// Request, status or decode errors.
    pub async fn list_updates(&self, entity: Option<&EntityRef>) -> Result<Vec<String>> {
        let url = self.updates_url(entity, &[])?;
        let items: ItemsResponse = self.send_json(self.request(Method::GET, url)).await?;
        Ok(items.items)
    }

    /// Reads the details of one update package.
    ///
    /// # Errors
    /// Request, status or decode errors.
    pub async fn get_update(&self, entity: Option<&EntityRef>, id: &str) -> Result<UpdateDetail> {
        let url = self.updates_url(entity, &[id])?;
        self.send_json(self.request(Method::GET, url)).await
    }

    /// Registers an update package and answers its id.
    ///
    /// # Errors
    /// Request, status or decode errors.
    pub async fn register_update(
        &self,
        entity: Option<&EntityRef>,
        manifest: &UpdateManifest,
    ) -> Result<String> {
        let url = self.updates_url(entity, &[])?;
        let id: IdResponse = self
            .send_json(self.request(Method::POST, url).json(manifest))
            .await?;
        Ok(id.id)
    }

    /// Removes an update package from the server.
    ///
    /// # Errors
    /// Request or status errors (405 while the update is running).
    pub async fn delete_update(&self, entity: Option<&EntityRef>, id: &str) -> Result<()> {
        let url = self.updates_url(entity, &[id])?;
        self.send_empty(self.request(Method::DELETE, url)).await
    }

    /// Starts the prepare phase (e.g. fetch and check the package). Returns at once.
    ///
    /// # Errors
    /// Request or status errors, e.g. 409 when another update is running.
    pub async fn prepare_update(&self, entity: Option<&EntityRef>, id: &str) -> Result<()> {
        self.start_phase(entity, id, "prepare").await
    }

    /// Starts the execute phase (the actual flashing). Returns at once.
    ///
    /// # Errors
    /// Request or status errors, e.g. 409 when another update is running.
    pub async fn execute_update(&self, entity: Option<&EntityRef>, id: &str) -> Result<()> {
        self.start_phase(entity, id, "execute").await
    }

    /// Runs prepare and execute in one go, for packages marked `automated`.
    ///
    /// # Errors
    /// Request or status errors; the server refuses packages not marked `automated`.
    pub async fn automated_update(&self, entity: Option<&EntityRef>, id: &str) -> Result<()> {
        self.start_phase(entity, id, "automated").await
    }

    async fn start_phase(&self, entity: Option<&EntityRef>, id: &str, phase: &str) -> Result<()> {
        let url = self.updates_url(entity, &[id, phase])?;
        self.send_empty(self.request(Method::PUT, url)).await
    }

    /// Reads the status of the update's current phase.
    ///
    /// # Errors
    /// Request, status or decode errors; 404 before any phase was started.
    pub async fn update_status(
        &self,
        entity: Option<&EntityRef>,
        id: &str,
    ) -> Result<UpdateStatus> {
        let url = self.updates_url(entity, &[id, "status"])?;
        self.send_json(self.request(Method::GET, url)).await
    }

    /// Every registered update with its details and status, read in
    /// parallel. Details or status that cannot be read are `None` (a status
    /// is missing until a phase was started).
    ///
    /// # Errors
    /// The list itself cannot be read.
    pub async fn update_summaries(&self, entity: Option<&EntityRef>) -> Result<Vec<UpdateSummary>> {
        let ids = self.list_updates(entity).await?;
        let reads = ids.into_iter().map(|id| async move {
            let (detail, status) = tokio::join!(
                self.get_update(entity, &id),
                self.update_status(entity, &id)
            );
            UpdateSummary {
                id,
                detail: detail.ok(),
                status: status.ok(),
            }
        });
        Ok(futures_util::future::join_all(reads).await)
    }

    /// Uploads bytes to `{entity}/bulk-data/{category}` under `filename`.
    ///
    /// # Errors
    /// Request, status or decode errors.
    pub async fn upload_bulk_data(
        &self,
        entity: &EntityRef,
        category: &str,
        filename: &str,
        data: impl Into<bytes::Bytes>,
    ) -> Result<BulkDataRef> {
        let data: bytes::Bytes = data.into();
        let len = data.len() as u64;
        self.upload_body(entity, category, filename, len, reqwest::Body::from(data))
            .await
    }

    /// Streams a file to `{entity}/bulk-data/{category}`, reporting progress.
    ///
    /// `filename` defaults to the file's name. It becomes the bulk-data id.
    ///
    /// # Errors
    /// The file cannot be read, or request, status or decode errors.
    pub async fn upload_bulk_data_file(
        &self,
        entity: &EntityRef,
        category: &str,
        path: &Path,
        filename: Option<&str>,
        on_progress: Option<UploadProgress>,
    ) -> std::result::Result<BulkDataRef, UploadError> {
        self.upload_bulk_data_file_digest(entity, category, path, filename, on_progress)
            .await
            .map(|(r, _)| r)
    }

    /// Like [`Self::upload_bulk_data_file`], and also returns the SHA-256
    /// (lowercase hex) of exactly the bytes that were sent.
    ///
    /// # Errors
    /// The file cannot be read, or request, status or decode errors.
    pub async fn upload_bulk_data_file_digest(
        &self,
        entity: &EntityRef,
        category: &str,
        path: &Path,
        filename: Option<&str>,
        on_progress: Option<UploadProgress>,
    ) -> std::result::Result<(BulkDataRef, String), UploadError> {
        use sha2::Digest as _;
        let file = tokio::fs::File::open(path).await?;
        let total = file.metadata().await?.len();
        let name = match filename {
            Some(n) => n.to_owned(),
            None => path
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::InvalidInput, "file has no usable name")
                })?
                .to_owned(),
        };
        let sent = Arc::new(AtomicU64::new(0));
        let hasher = Arc::new(std::sync::Mutex::new(sha2::Sha256::new()));
        let h2 = Arc::clone(&hasher);
        let stream =
            tokio_util::io::ReaderStream::with_capacity(file, 64 * 1024).map(move |chunk| {
                if let Ok(c) = &chunk {
                    if let Ok(mut h) = h2.lock() {
                        h.update(c);
                    }
                    if let Some(cb) = &on_progress {
                        let n = c.len() as u64;
                        let now = sent.fetch_add(n, Ordering::Relaxed).saturating_add(n);
                        cb(now, total);
                    }
                }
                chunk
            });
        let r = self
            .upload_body(
                entity,
                category,
                &name,
                total,
                reqwest::Body::wrap_stream(stream),
            )
            .await?;
        let digest = match hasher.lock() {
            Ok(h) => hex_lower(&h.clone().finalize()),
            Err(_) => String::new(),
        };
        Ok((r, digest))
    }

    async fn upload_body(
        &self,
        entity: &EntityRef,
        category: &str,
        filename: &str,
        len: u64,
        body: reqwest::Body,
    ) -> Result<BulkDataRef> {
        let mut segs = entity.segments();
        segs.extend_from_slice(&["bulk-data", category]);
        let url = self.url(&segs)?;
        let disposition = format!("attachment; filename=\"{}\"", filename.replace('"', "_"));
        let req = self
            .request(Method::POST, url)
            .timeout(UPLOAD_TIMEOUT)
            .header(CONTENT_TYPE, "application/octet-stream")
            .header(CONTENT_DISPOSITION, disposition)
            .header(CONTENT_LENGTH, len)
            .body(body);
        let id: IdResponse = self.send_json(req).await?;
        Ok(BulkDataRef {
            category: category.to_owned(),
            id: id.id,
        })
    }
}

/// Lowercase hex of `bytes`.
#[must_use]
pub fn hex_lower(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(
        String::with_capacity(bytes.len().saturating_mul(2)),
        |mut acc, b| {
            let _ = write!(acc, "{b:02x}");
            acc
        },
    )
}

/// Why a file upload failed.
#[derive(Debug, thiserror::Error)]
pub enum UploadError {
    #[error("could not read the package: {0}")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Sovd(#[from] Error),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_parses_reference_server_shape() {
        let json = r#"{"phase":"execute","status":"inProgress","progress":42,
            "step":"writing block 3","schema":{}}"#;
        let s: UpdateStatus = serde_json::from_str(json).unwrap();
        assert_eq!(s.phase, UpdatePhase::Execute);
        assert_eq!(s.status, UpdateState::InProgress);
        assert_eq!(s.progress, Some(42));
        assert!(!s.status.is_terminal());
    }

    #[test]
    fn unknown_state_is_not_terminal() {
        let s: UpdateStatus =
            serde_json::from_str(r#"{"phase":"prepare","status":"paused"}"#).unwrap();
        assert_eq!(s.status, UpdateState::Unknown);
        assert!(!s.status.is_terminal());
    }

    #[test]
    fn manifest_matches_reference_example() {
        let m = UpdateManifest {
            id: Some("firmware-v1".into()),
            update_name: "Firmware v1".into(),
            size: 101,
            automated: None,
            notes: None,
            updated_components: None,
            targets: vec![UpdateTarget {
                entity: "firmware".into(),
                file: BulkDataRef {
                    category: "updates".into(),
                    id: "firmware-v1".into(),
                }
                .uri(),
                file_signature: "sha256:...".into(),
                routine: None,
                routine_signature: None,
            }],
        };
        let v = serde_json::to_value(&m).unwrap();
        assert_eq!(
            v,
            serde_json::json!({
                "id": "firmware-v1", "update_name": "Firmware v1", "size": 101,
                "targets": [{"entity": "firmware", "file": "bulk-data://updates/firmware-v1",
                             "file_signature": "sha256:..."}]
            })
        );
    }
}
