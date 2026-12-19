//! Running an operation to its end: start it and, when it runs
//! asynchronously, poll until it is no longer `running`.
//! `fft-sovd operations run` uses this; the app polls the same way.

use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;
use sovd_client::operations::{ExecutionStatus, Started};
use sovd_client::{EntityRef, SovdClient};

/// How an operation run ended.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    /// `completed`, `failed`, or `running` when not waited for.
    pub status: String,
    /// Execution id of an asynchronous run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub execution: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parameters: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub elapsed_ms: u64,
}

impl Outcome {
    #[must_use]
    pub fn failed(&self) -> bool {
        self.status == "failed"
    }
}

fn millis(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

/// Starts `id` on `entity`. With `wait`, polls an asynchronous run every
/// `poll` until it ends, calling `on_status` for each status read.
///
/// # Errors
/// Request, status or decode errors while starting or polling.
pub async fn run(
    client: &SovdClient,
    entity: &EntityRef,
    id: &str,
    parameters: Option<&Value>,
    wait: bool,
    poll: Duration,
    mut on_status: impl FnMut(&str, &ExecutionStatus),
) -> sovd_client::Result<Outcome> {
    let started = Instant::now();
    let exec = match client.start_operation(entity, id, parameters).await? {
        Started::Done { parameters } => {
            return Ok(Outcome {
                status: "completed".into(),
                execution: None,
                parameters,
                error: None,
                elapsed_ms: millis(started.elapsed()),
            });
        }
        Started::Running { id } => id,
    };
    let mut last = ExecutionStatus {
        status: "running".into(),
        capability: None,
        parameters: None,
        error: None,
    };
    if wait {
        loop {
            tokio::time::sleep(poll).await;
            last = client.execution_status(entity, id, &exec).await?;
            on_status(&exec, &last);
            if !last.is_running() {
                break;
            }
        }
    }
    Ok(Outcome {
        error: last.error_text(),
        status: last.status,
        execution: Some(exec),
        parameters: last.parameters,
        elapsed_ms: millis(started.elapsed()),
    })
}

/// `key=value` pairs to a parameters object. A value that parses as JSON
/// (`true`, `3`, `{"a":1}`) is used as such, anything else as a string.
#[must_use]
pub fn parameters_from_pairs(pairs: &[(String, String)]) -> Value {
    let map = pairs
        .iter()
        .map(|(k, v)| {
            let value = serde_json::from_str(v).unwrap_or_else(|_| Value::String(v.clone()));
            (k.clone(), value)
        })
        .collect();
    Value::Object(map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pairs_become_typed_parameters() {
        let p = parameters_from_pairs(&[
            ("resetType".into(), "hard".into()),
            ("fail".into(), "true".into()),
            ("n".into(), "3".into()),
        ]);
        assert_eq!(p, json!({ "resetType": "hard", "fail": true, "n": 3 }));
    }
}
