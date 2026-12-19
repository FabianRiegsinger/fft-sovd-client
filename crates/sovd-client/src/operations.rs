//! Operations (ISO 17978): routines an entity can run, such as a self test
//! or an ECU reset.
//!
//! - `GET /{entity}/operations`: what the entity offers;
//! - `POST /{entity}/operations/{id}/executions`: start one. A synchronous
//!   operation answers `200` with its result; an asynchronous one answers
//!   `202` with an execution id to poll;
//! - `GET /{entity}/operations/{id}/executions/{exec}`: status and result;
//! - `DELETE` the same path: stop it.
//!
//! OpenSOVD does not serve operations yet; the shapes here follow ISO 17978
//! as far as published and are tested against the fft-sovd test server.

use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::client::SovdClient;
use crate::entity::EntityRef;
use crate::error::Result;

/// One entry of `GET /{entity}/operations`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperationSummary {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub proximity_proof_required: bool,
    /// `true`: [`SovdClient::start_operation`] returns an execution to poll.
    #[serde(default)]
    pub asynchronous_execution: bool,
}

/// What `POST .../executions` answered.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Started {
    /// `200`: the operation already ran; its output parameters.
    Done { parameters: Option<Value> },
    /// `202`: running; poll [`SovdClient::execution_status`] with this id.
    Running { id: String },
}

/// `GET .../executions/{exec}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecutionStatus {
    /// `running`, `completed` or `failed`.
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capability: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parameters: Option<Value>,
    /// Errors, each `{path, error: {message, ...}}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<Vec<Value>>,
}

impl ExecutionStatus {
    #[must_use]
    pub fn is_running(&self) -> bool {
        self.status == "running"
    }

    /// The error messages, joined with `; `.
    #[must_use]
    pub fn error_text(&self) -> Option<String> {
        let errs = self.error.as_ref()?;
        let msgs: Vec<String> = errs
            .iter()
            .map(|e| {
                e.pointer("/error/message")
                    .or_else(|| e.get("message"))
                    .and_then(Value::as_str)
                    .map_or_else(|| e.to_string(), str::to_owned)
            })
            .collect();
        (!msgs.is_empty()).then(|| msgs.join("; "))
    }
}

#[derive(Deserialize)]
struct StartedBody {
    id: Option<String>,
    parameters: Option<Value>,
}

fn with<'a>(entity: &'a EntityRef, tail: &[&'a str]) -> Vec<&'a str> {
    let mut v = entity.segments();
    v.extend_from_slice(tail);
    v
}

impl SovdClient {
    /// `GET /{entity}/operations`.
    ///
    /// # Errors
    /// Request, status or decode errors; 404 when the entity has no operations.
    pub async fn list_operations(&self, entity: &EntityRef) -> Result<Vec<OperationSummary>> {
        self.list(&with(entity, &["operations"]), &[]).await
    }

    /// `GET /{entity}/operations/{id}`, as the server sends it.
    ///
    /// # Errors
    /// Request, status or decode errors.
    pub async fn get_operation(&self, entity: &EntityRef, id: &str) -> Result<Value> {
        self.get_json(&with(entity, &["operations", id]), &[]).await
    }

    /// `POST /{entity}/operations/{id}/executions` with `{"parameters": ...}`.
    ///
    /// # Errors
    /// Request, status or decode errors (e.g. 400 for invalid parameters).
    pub async fn start_operation(
        &self,
        entity: &EntityRef,
        id: &str,
        parameters: Option<&Value>,
    ) -> Result<Started> {
        let url = self.url(&with(entity, &["operations", id, "executions"]))?;
        let mut body = serde_json::Map::new();
        if let Some(p) = parameters {
            body.insert("parameters".into(), p.clone());
        }
        let req = self.request(Method::POST, url).json(&body);
        let (status, b): (StatusCode, StartedBody) = self.send_json_status(req).await?;
        Ok(match (status, b.id) {
            (StatusCode::ACCEPTED, Some(id)) => Started::Running { id },
            _ => Started::Done {
                parameters: b.parameters,
            },
        })
    }

    /// `GET /{entity}/operations/{id}/executions/{exec}`.
    ///
    /// # Errors
    /// Request, status or decode errors.
    pub async fn execution_status(
        &self,
        entity: &EntityRef,
        id: &str,
        exec: &str,
    ) -> Result<ExecutionStatus> {
        self.get_json(&with(entity, &["operations", id, "executions", exec]), &[])
            .await
    }

    /// `DELETE /{entity}/operations/{id}/executions/{exec}`: stop it.
    ///
    /// # Errors
    /// Request or status errors.
    pub async fn stop_execution(&self, entity: &EntityRef, id: &str, exec: &str) -> Result<()> {
        let url = self.url(&with(entity, &["operations", id, "executions", exec]))?;
        self.send_empty(self.request(Method::DELETE, url)).await
    }
}
