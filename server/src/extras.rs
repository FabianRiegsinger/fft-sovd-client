//! Resources the OpenSOVD server does not serve yet (it answers 501 or 404),
//! added for the demo ECUs `bcm` and `tcu` so the client can be tested:
//!
//! - clearing faults: `DELETE {ecu}/faults` and `DELETE {ecu}/faults/{code}`.
//!   Cleared faults disappear from the list until the `restoreDemoFaults`
//!   operation (or a restart) brings them back;
//! - operations (ISO 17978 shape): `GET {ecu}/operations[/{id}]`,
//!   `POST {ecu}/operations/{id}/executions`,
//!   `GET|DELETE {ecu}/operations/{id}/executions/{exec}`:
//!   - `selfTest`: asynchronous, runs a few seconds; `{"fail": true}` makes it fail;
//!   - `ecuReset`: synchronous, parameter `resetType` = `soft` (default) or `hard`;
//!   - `restoreDemoFaults`: synchronous, brings cleared faults back.
//!
//! A tower middleware in front of the OpenSOVD router answers these paths
//! and adds the `operations` link to the ECU's entity response.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use axum::body::{Body, to_bytes};
use axum::extract::{Request, State};
use axum::http::{Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use opensovd_core::{FaultDetail, FaultError, FaultFilter, FaultProvider};
use opensovd_providers::faults::BuiltFaultProvider;
use serde_json::{Value, json};

/// A fault provider whose faults can be cleared.
pub struct ClearableFaults {
    inner: BuiltFaultProvider,
    cleared: Arc<RwLock<HashSet<String>>>,
}

impl ClearableFaults {
    pub fn new(inner: BuiltFaultProvider, cleared: Arc<RwLock<HashSet<String>>>) -> Self {
        Self { inner, cleared }
    }

    fn is_cleared(&self, code: &str) -> bool {
        self.cleared.read().is_ok_and(|c| c.contains(code))
    }
}

#[async_trait]
impl FaultProvider for ClearableFaults {
    async fn fault_list(
        &self,
        filter: FaultFilter,
    ) -> Result<Vec<opensovd_core::Fault>, FaultError> {
        let all = self.inner.fault_list(filter).await?;
        Ok(all
            .into_iter()
            .filter(|f| !self.is_cleared(&f.code))
            .collect())
    }

    async fn fault_read(
        &self,
        fault_code: &str,
        include_schema: bool,
    ) -> Result<FaultDetail, FaultError> {
        if self.is_cleared(fault_code) {
            return Err(FaultError::NotFound(fault_code.into()));
        }
        self.inner.fault_read(fault_code, include_schema).await
    }
}

#[derive(Clone)]
struct Execution {
    operation: &'static str,
    status: &'static str,
    parameters: Option<Value>,
    error: Option<String>,
}

/// State of one demo ECU's extra resources.
pub struct Ecu {
    pub cleared: Arc<RwLock<HashSet<String>>>,
    codes: Vec<String>,
    executions: Mutex<HashMap<String, Execution>>,
}

impl Ecu {
    pub fn new(codes: &[&str]) -> Self {
        Self {
            cleared: Arc::default(),
            codes: codes.iter().map(|c| (*c).to_owned()).collect(),
            executions: Mutex::default(),
        }
    }
}

pub struct Extras {
    pub ecus: HashMap<String, Ecu>,
    /// How long one self-test step takes.
    pub step: Duration,
    next_id: Mutex<u64>,
}

impl Extras {
    pub fn new(ecus: HashMap<String, Ecu>, step: Duration) -> Arc<Self> {
        Arc::new(Self {
            ecus,
            step,
            next_id: Mutex::new(1),
        })
    }
}

struct Operation {
    id: &'static str,
    name: &'static str,
    asynchronous: bool,
    description: &'static str,
}

const OPERATIONS: &[Operation] = &[
    Operation {
        id: "selfTest",
        name: "Run self test",
        asynchronous: true,
        description: "Checks memory, supply voltage and bus communication. Takes a few seconds. Parameter fail=true makes it fail.",
    },
    Operation {
        id: "ecuReset",
        name: "Reset ECU",
        asynchronous: false,
        description: "Restarts the ECU. Parameter resetType: soft (default) or hard.",
    },
    Operation {
        id: "restoreDemoFaults",
        name: "Restore demo faults",
        asynchronous: false,
        description: "Test server only: brings back cleared faults.",
    },
];

fn op_json(o: &Operation) -> Value {
    json!({
        "id": o.id,
        "name": o.name,
        "proximity_proof_required": false,
        "asynchronous_execution": o.asynchronous,
    })
}

fn error(status: StatusCode, vendor_code: &str, message: impl Into<String>) -> Response {
    (
        status,
        axum::Json(json!({
            "error_code": "vendor-specific",
            "vendor_code": vendor_code,
            "message": message.into(),
        })),
    )
        .into_response()
}

fn not_found(path: &str) -> Response {
    error(
        StatusCode::NOT_FOUND,
        "resource-not-found",
        format!("Resource not found: {path}"),
    )
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The middleware: answers the extra resources, passes everything else on.
pub async fn layer(State(x): State<Arc<Extras>>, req: Request, next: Next) -> Response {
    let path = req.uri().path().to_owned();
    let Some(rest) = path.strip_prefix("/sovd/v1/components/") else {
        return next.run(req).await;
    };
    let segs: Vec<String> = rest
        .trim_end_matches('/')
        .split('/')
        .map(str::to_owned)
        .collect();
    let Some(ecu_id) = segs.first().cloned() else {
        return next.run(req).await;
    };
    if !x.ecus.contains_key(&ecu_id) {
        return next.run(req).await;
    }
    let tail: Vec<&str> = segs.iter().skip(1).map(String::as_str).collect();
    let method = req.method().clone();
    match (method, tail.as_slice()) {
        (Method::GET, []) => with_operations_link(next.run(req).await, &path).await,
        (Method::DELETE, ["faults"]) => clear_faults(&x, &ecu_id, None),
        (Method::DELETE, ["faults", code]) => clear_faults(&x, &ecu_id, Some(code)),
        (Method::GET, ["operations"]) => {
            axum::Json(json!({ "items": OPERATIONS.iter().map(op_json).collect::<Vec<_>>() }))
                .into_response()
        }
        (Method::GET, ["operations", op]) => match OPERATIONS.iter().find(|o| o.id == *op) {
            Some(o) => axum::Json(json!({
                "item": op_json(o),
                "description": o.description,
            }))
            .into_response(),
            None => not_found(rest),
        },
        (Method::POST, ["operations", op, "executions"]) => {
            let op = (*op).to_owned();
            let body = to_bytes(req.into_body(), 64 * 1024)
                .await
                .unwrap_or_default();
            let params = serde_json::from_slice::<Value>(&body)
                .ok()
                .and_then(|v| v.get("parameters").cloned())
                .unwrap_or(Value::Null);
            execute(&x, &ecu_id, &op, &params, &path)
        }
        (Method::GET, ["operations", op, "executions"]) => {
            let ecu = &x.ecus[&ecu_id];
            let execs = ecu.executions.lock().map(|e| e.clone()).unwrap_or_default();
            let items: Vec<Value> = execs
                .iter()
                .filter(|(_, e)| e.operation == *op)
                .map(|(id, _)| json!({ "id": id }))
                .collect();
            axum::Json(json!({ "items": items })).into_response()
        }
        (Method::GET, ["operations", _, "executions", exec]) => {
            let ecu = &x.ecus[&ecu_id];
            let found = ecu
                .executions
                .lock()
                .ok()
                .and_then(|e| e.get(*exec).cloned());
            match found {
                Some(e) => {
                    let mut v = json!({ "status": e.status, "capability": "execute" });
                    if let Some(p) = e.parameters {
                        v["parameters"] = p;
                    }
                    if let Some(msg) = e.error {
                        v["error"] = json!([{ "path": "", "error": {
                            "error_code": "vendor-specific", "vendor_code": "self-test-failed", "message": msg } }]);
                    }
                    axum::Json(v).into_response()
                }
                None => not_found(rest),
            }
        }
        (Method::DELETE, ["operations", _, "executions", exec]) => {
            let ecu = &x.ecus[&ecu_id];
            let mut execs = ecu.executions.lock().unwrap_or_else(|p| p.into_inner());
            match execs.get_mut(*exec) {
                Some(e) => {
                    if e.status == "running" {
                        e.status = "failed";
                        e.error = Some("stopped by the client".into());
                    }
                    StatusCode::NO_CONTENT.into_response()
                }
                None => not_found(rest),
            }
        }
        _ => next.run(req).await,
    }
}

async fn with_operations_link(resp: Response, path: &str) -> Response {
    if !resp.status().is_success() {
        return resp;
    }
    let (mut parts, body) = resp.into_parts();
    let Ok(bytes) = to_bytes(body, 1024 * 1024).await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let Ok(mut v) = serde_json::from_slice::<Value>(&bytes) else {
        return Response::from_parts(parts, Body::from(bytes));
    };
    if let Some(data) = v.get("data").and_then(Value::as_str) {
        let ops = format!("{}/operations", data.trim_end_matches("/data"));
        v["operations"] = json!(ops);
    } else {
        v["operations"] = json!(format!("{path}/operations"));
    }
    let out = serde_json::to_vec(&v).unwrap_or_default();
    parts.headers.remove(header::CONTENT_LENGTH);
    Response::from_parts(parts, Body::from(out))
}

fn clear_faults(x: &Extras, ecu_id: &str, code: Option<&str>) -> Response {
    let ecu = &x.ecus[ecu_id];
    let mut cleared = ecu.cleared.write().unwrap_or_else(|p| p.into_inner());
    match code {
        None => cleared.extend(ecu.codes.iter().cloned()),
        Some(c) => {
            if !ecu.codes.iter().any(|k| k == c) || cleared.contains(c) {
                return not_found(&format!("components/{ecu_id}/faults/{c}"));
            }
            cleared.insert(c.to_owned());
        }
    }
    tracing::info!(target: "fft", "{ecu_id}: cleared faults {code:?}");
    StatusCode::NO_CONTENT.into_response()
}

fn execute(x: &Arc<Extras>, ecu_id: &str, op: &str, params: &Value, path: &str) -> Response {
    let ecu = &x.ecus[ecu_id];
    match op {
        "ecuReset" => {
            let kind = params
                .get("resetType")
                .and_then(Value::as_str)
                .unwrap_or("soft");
            if kind != "soft" && kind != "hard" {
                return error(
                    StatusCode::BAD_REQUEST,
                    "invalid-parameter",
                    format!("resetType must be soft or hard, not {kind:?}"),
                );
            }
            tracing::info!(target: "fft", "{ecu_id}: {kind} reset");
            axum::Json(json!({ "parameters": { "resetType": kind, "resetAt": now_secs() } }))
                .into_response()
        }
        "restoreDemoFaults" => {
            let n = {
                let mut c = ecu.cleared.write().unwrap_or_else(|p| p.into_inner());
                let n = c.len();
                c.clear();
                n
            };
            axum::Json(json!({ "parameters": { "restored": n } })).into_response()
        }
        "selfTest" => {
            let id = {
                let mut n = x.next_id.lock().unwrap_or_else(|p| p.into_inner());
                let id = format!("exec-{n}");
                *n += 1;
                id
            };
            let fail = params.get("fail").and_then(Value::as_bool).unwrap_or(false);
            ecu.executions
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .insert(
                    id.clone(),
                    Execution {
                        operation: "selfTest",
                        status: "running",
                        parameters: None,
                        error: None,
                    },
                );
            let x2 = Arc::clone(x);
            let (ecu2, id2) = (ecu_id.to_owned(), id.clone());
            tokio::spawn(async move {
                tokio::time::sleep(x2.step * 12).await;
                let ecu = &x2.ecus[&ecu2];
                let mut execs = ecu.executions.lock().unwrap_or_else(|p| p.into_inner());
                if let Some(e) = execs.get_mut(&id2) {
                    if e.status != "running" {
                        return;
                    }
                    let checks = json!([
                        { "name": "memory", "ok": true },
                        { "name": "supplyVoltage", "ok": true },
                        { "name": "busCommunication", "ok": !fail },
                    ]);
                    if fail {
                        e.status = "failed";
                        e.parameters = Some(json!({ "result": "failed", "checks": checks }));
                        e.error = Some("bus communication check failed".into());
                    } else {
                        e.status = "completed";
                        e.parameters = Some(json!({ "result": "passed", "checks": checks }));
                    }
                }
            });
            let location = format!("{path}/{id}");
            (
                StatusCode::ACCEPTED,
                [(header::LOCATION, location)],
                axum::Json(json!({ "id": id, "status": "running" })),
            )
                .into_response()
        }
        _ => not_found(&format!("components/{ecu_id}/operations/{op}")),
    }
}
