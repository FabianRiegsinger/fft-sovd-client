//! Drives `run_flash` against a small in-process server that mirrors the
//! routes and answers of the Eclipse OpenSOVD reference server
//! (`opensovd-core`: `routes/updates.rs`, `routes/bulk_data.rs`).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::float_cmp,
    clippy::await_holding_lock,
    clippy::struct_excessive_bools,
    clippy::arithmetic_side_effects
)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use serde_json::{json, Value};
use sovd_client::flash::{run_flash, FlashError, FlashEvent, FlashMode, FlashPlan, FlashStage};
use sovd_client::{EntityRef, SovdClient};
use tokio_util::sync::CancellationToken;

#[derive(Default)]
struct Mock {
    bulk: HashMap<String, Vec<u8>>,
    manifests: HashMap<String, Value>,
    /// Remaining status answers per update id; the last one repeats.
    script: HashMap<String, Vec<Value>>,
    fail_execute: bool,
    hang: bool,
    /// Execute never finishes.
    hang_execute: bool,
    /// Status answers 503 this many times before answering normally.
    flaky: u32,
    /// Status always answers 503.
    down: bool,
    /// Phases are accepted but never get a status (404 forever).
    no_status: bool,
    /// Ids removed with DELETE: `update:{id}` and `bulk:{cat}/{id}`.
    deleted: Vec<String>,
}

type S = Arc<Mutex<Mock>>;

async fn upload(
    State(s): State<S>,
    Path((_app, cat)): Path<(String, String)>,
    h: HeaderMap,
    body: Bytes,
) -> (StatusCode, Json<Value>) {
    assert_eq!(h["content-type"], "application/octet-stream");
    let cd = h["content-disposition"].to_str().unwrap();
    let name = cd
        .split("filename=\"")
        .nth(1)
        .unwrap()
        .trim_end_matches('"')
        .to_owned();
    s.lock()
        .unwrap()
        .bulk
        .insert(format!("{cat}/{name}"), body.to_vec());
    (StatusCode::CREATED, Json(json!({ "id": name })))
}

async fn register(State(s): State<S>, Json(m): Json<Value>) -> (StatusCode, Json<Value>) {
    let id = m["id"].as_str().unwrap().to_owned();
    let mut st = s.lock().unwrap();
    // Like OpenSOVD: an id can only be registered once.
    if st.manifests.contains_key(&id) {
        return (
            StatusCode::CONFLICT,
            Json(json!({"error_code": "update-already-exists", "message": "exists"})),
        );
    }
    st.manifests.insert(id.clone(), m);
    (StatusCode::CREATED, Json(json!({ "id": id })))
}

async fn list(State(s): State<S>) -> Json<Value> {
    Json(json!({ "items": s.lock().unwrap().manifests.keys().cloned().collect::<Vec<_>>() }))
}

async fn phase(State(s): State<S>, Path((id, phase)): Path<(String, String)>) -> StatusCode {
    let mut m = s.lock().unwrap();
    if !m.manifests.contains_key(&id) {
        return StatusCode::NOT_FOUND;
    }
    if m.no_status {
        return StatusCode::ACCEPTED;
    }
    let script = match (phase.as_str(), m.fail_execute, m.hang) {
        ("execute", _, _) if m.hang_execute => {
            vec![json!({"phase":"execute","status":"inProgress","progress":20})]
        }
        (_, _, true) => vec![json!({"phase":"prepare","status":"inProgress","progress":10})],
        ("prepare", _, _) => vec![
            json!({"phase":"prepare","status":"pending"}),
            json!({"phase":"prepare","status":"inProgress","progress":50,"step":"verifying signature"}),
            json!({"phase":"prepare","status":"completed","progress":100}),
        ],
        ("execute", false, _) => vec![
            json!({"phase":"execute","status":"inProgress","progress":30,"step":"writing flash",
                   "subprogress":[{"entity":"ecu1","status":"inProgress","progress":30}]}),
            json!({"phase":"execute","status":"completed","progress":100,"schema":{}}),
        ],
        ("execute", true, _) => vec![json!({"phase":"execute","status":"failed",
            "error":{"error_code":"vendor-specific","message":"ECU rejected block 7"}})],
        _ => return StatusCode::BAD_REQUEST,
    };
    m.script.insert(id, script);
    StatusCode::ACCEPTED
}

async fn status(State(s): State<S>, Path(id): Path<String>) -> Result<Json<Value>, StatusCode> {
    let mut m = s.lock().unwrap();
    if m.down {
        return Err(StatusCode::SERVICE_UNAVAILABLE);
    }
    if m.flaky > 0 {
        m.flaky -= 1;
        return Err(StatusCode::SERVICE_UNAVAILABLE);
    }
    let script = m.script.get_mut(&id).ok_or(StatusCode::NOT_FOUND)?;
    let v = if script.len() > 1 {
        script.remove(0)
    } else {
        script[0].clone()
    };
    Ok(Json(v))
}

async fn delete_update(State(s): State<S>, Path(id): Path<String>) -> StatusCode {
    let mut m = s.lock().unwrap();
    m.manifests.remove(&id);
    m.deleted.push(format!("update:{id}"));
    StatusCode::NO_CONTENT
}

async fn delete_bulk(
    State(s): State<S>,
    Path((_app, cat, id)): Path<(String, String, String)>,
) -> StatusCode {
    let mut m = s.lock().unwrap();
    m.bulk.remove(&format!("{cat}/{id}"));
    m.deleted.push(format!("bulk:{cat}/{id}"));
    StatusCode::NO_CONTENT
}

async fn serve(mock: Mock) -> (String, S) {
    let state: S = Arc::new(Mutex::new(mock));
    let app = Router::new()
        .route("/sovd/v1/apps/{app}/bulk-data/{cat}", post(upload))
        .route(
            "/sovd/v1/apps/{app}/bulk-data/{cat}/{id}",
            delete(delete_bulk),
        )
        .route("/sovd/v1/updates/{id}", delete(delete_update))
        .route("/sovd/v1/updates", get(list).post(register))
        .route("/sovd/v1/updates/{id}/status", get(status))
        .route("/sovd/v1/updates/{id}/{phase}", put(phase))
        .with_state(Arc::clone(&state));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}/sovd/v1"), state)
}

fn package(bytes: &[u8]) -> tempfile_path::TempFile {
    tempfile_path::TempFile::new(bytes)
}

fn plan(pkg: &std::path::Path, mode: FlashMode) -> FlashPlan {
    FlashPlan {
        package: pkg.to_owned(),
        upload_to: EntityRef::app("update-example"),
        category: "updates".into(),
        update_id: Some("firmware-v1".into()),
        update_name: Some("Firmware v1".into()),
        target_entity: "ecu1".into(),
        updates_entity: None,
        mode,
        poll_interval_ms: 100,
        phase_timeout_secs: Some(5),
        lost_contact_secs: 2,
        cleanup: true,
        validate_hex: true,
        file_signature: None,
    }
}

fn collector() -> (Arc<Mutex<Vec<FlashEvent>>>, sovd_client::flash::EventSink) {
    let events = Arc::new(Mutex::new(Vec::new()));
    let e2 = Arc::clone(&events);
    (events, Arc::new(move |e| e2.lock().unwrap().push(e)))
}

#[tokio::test]
async fn stepwise_flash_uploads_registers_and_completes() {
    let (base, state) = serve(Mock::default()).await;
    let client = SovdClient::builder().base_url(base).build().unwrap();
    let data = vec![0xA5u8; 300_000];
    let pkg = package(&data);
    let (events, sink) = collector();

    let id = run_flash(
        &client,
        &plan(pkg.path(), FlashMode::Stepwise),
        CancellationToken::new(),
        sink,
    )
    .await
    .unwrap();
    assert_eq!(id, "firmware-v1");

    let m = state.lock().unwrap();
    assert_eq!(m.bulk["updates/firmware-v1"], data);
    let manifest = &m.manifests["firmware-v1"];
    assert_eq!(manifest["size"], 300_000);
    assert_eq!(
        manifest["targets"][0]["file"],
        "bulk-data://updates/firmware-v1"
    );
    assert_eq!(manifest["targets"][0]["entity"], "ecu1");
    assert!(manifest["targets"][0]["file_signature"]
        .as_str()
        .unwrap()
        .starts_with("sha256:"));
    drop(m);

    let ev = events.lock().unwrap();
    let stages: Vec<_> = ev.iter().map(|e| e.stage).collect();
    for s in [
        FlashStage::Uploading,
        FlashStage::Registering,
        FlashStage::Preparing,
        FlashStage::Executing,
    ] {
        assert!(stages.contains(&s), "missing {s:?} in {stages:?}");
    }
    assert_eq!(*stages.last().unwrap(), FlashStage::Completed);
    let last_upload = ev
        .iter()
        .rev()
        .find(|e| e.stage == FlashStage::Uploading && e.detail.is_none())
        .unwrap();
    assert_eq!(last_upload.bytes_sent, Some(300_000));
    // Verbose lines for the log: hash, requests, status changes and timings.
    let details: Vec<&str> = ev.iter().filter_map(|e| e.detail.as_deref()).collect();
    for needle in [
        "SHA-256",
        "POST ",
        "Uploaded in",
        "Registered as firmware-v1",
        "/prepare",
        "Prepare phase took",
        "GET status",
        "Execute phase took",
        "Flow finished after",
    ] {
        assert!(
            details.iter().any(|d| d.contains(needle)),
            "no detail with {needle:?} in {details:#?}"
        );
    }
    assert!(ev
        .iter()
        .any(|e| e.message.as_deref() == Some("writing flash") && e.entities.len() == 1));
    // The overall bar never goes backwards before the end.
    let overall: Vec<f32> = ev.iter().map(|e| e.overall_percent).collect();
    assert!(overall.windows(2).all(|w| w[1] >= w[0]), "{overall:?}");
    assert_eq!(*overall.last().unwrap(), 100.0);

    assert_eq!(
        client.list_updates(None).await.unwrap(),
        vec!["firmware-v1".to_string()]
    );
}

#[tokio::test]
async fn failed_execute_reports_server_message() {
    let (base, _) = serve(Mock {
        fail_execute: true,
        ..Default::default()
    })
    .await;
    let client = SovdClient::builder().base_url(base).build().unwrap();
    let pkg = package(b"fw");
    let (events, sink) = collector();

    let err = run_flash(
        &client,
        &plan(pkg.path(), FlashMode::Stepwise),
        CancellationToken::new(),
        sink,
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("ECU rejected block 7"), "{err}");
    let last = events.lock().unwrap().last().cloned().unwrap();
    assert_eq!(last.stage, FlashStage::Failed);
    assert!(last.message.unwrap().contains("ECU rejected block 7"));
}

#[tokio::test]
async fn cancel_stops_polling() {
    let (base, _) = serve(Mock {
        hang: true,
        ..Default::default()
    })
    .await;
    let client = SovdClient::builder().base_url(base).build().unwrap();
    let pkg = package(b"fw");
    let (events, sink) = collector();
    let cancel = CancellationToken::new();
    let c2 = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(400)).await;
        c2.cancel();
    });
    let err = run_flash(
        &client,
        &plan(pkg.path(), FlashMode::Stepwise),
        cancel,
        sink,
    )
    .await
    .unwrap_err();
    assert!(matches!(err, sovd_client::flash::FlashError::Cancelled));
    assert_eq!(
        events.lock().unwrap().last().unwrap().stage,
        FlashStage::Cancelled
    );
}

#[tokio::test]
async fn http_errors_carry_the_sovd_error_body() {
    let (base, _) = serve(Mock::default()).await;
    let client = SovdClient::builder().base_url(base).build().unwrap();
    let err = client.prepare_update(None, "nope").await.unwrap_err();
    assert!(err.is_not_found(), "{err}");
}

/// Minimal temp file helper, to avoid another dependency.
mod tempfile_path {
    pub struct TempFile(std::path::PathBuf);
    impl TempFile {
        pub fn new(bytes: &[u8]) -> Self {
            Self::with_ext(bytes, "bin")
        }
        pub fn with_ext(bytes: &[u8], ext: &str) -> Self {
            static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let p = std::env::temp_dir()
                .join(format!("sovd-flash-test-{}-{n}.{ext}", std::process::id()));
            std::fs::write(&p, bytes).unwrap();
            Self(p)
        }
        pub fn path(&self) -> &std::path::Path {
            &self.0
        }
    }
    impl Drop for TempFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
}

#[tokio::test]
async fn same_file_twice_gets_a_fresh_id_without_explicit_id() {
    let (base, state) = serve(Mock::default()).await;
    let client = SovdClient::builder().base_url(base).build().unwrap();
    let pkg = package(b"fw");
    let mut p = plan(pkg.path(), FlashMode::Stepwise);
    p.update_id = None;
    let (_, sink) = collector();
    let a = run_flash(&client, &p, CancellationToken::new(), Arc::clone(&sink))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(5)).await;
    let b = run_flash(&client, &p, CancellationToken::new(), sink)
        .await
        .unwrap();
    assert_ne!(a, b);
    assert_eq!(state.lock().unwrap().manifests.len(), 2);
}

#[tokio::test]
async fn reusing_an_explicit_id_reports_a_clear_error() {
    let (base, _) = serve(Mock::default()).await;
    let client = SovdClient::builder().base_url(base).build().unwrap();
    let pkg = package(b"fw");
    let p = plan(pkg.path(), FlashMode::Stepwise);
    let (_, sink) = collector();
    run_flash(&client, &p, CancellationToken::new(), Arc::clone(&sink))
        .await
        .unwrap();
    let err = run_flash(&client, &p, CancellationToken::new(), sink)
        .await
        .unwrap_err();
    assert!(
        matches!(err, sovd_client::flash::FlashError::UpdateExists(ref id) if id == "firmware-v1"),
        "{err}"
    );
}

async fn flash_with(
    mock: Mock,
    cancel_after: Option<u64>,
) -> (Result<String, FlashError>, Vec<FlashEvent>, S) {
    let (base, state) = serve(mock).await;
    let client = SovdClient::builder().base_url(base).build().unwrap();
    let pkg = package(b"fw");
    let (events, sink) = collector();
    let cancel = CancellationToken::new();
    if let Some(ms) = cancel_after {
        let c2 = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(ms)).await;
            c2.cancel();
        });
    }
    let r = run_flash(
        &client,
        &plan(pkg.path(), FlashMode::Stepwise),
        cancel,
        sink,
    )
    .await;
    let ev = events.lock().unwrap().clone();
    (r, ev, state)
}

#[tokio::test]
async fn transient_status_errors_are_retried() {
    let (r, events, state) = flash_with(
        Mock {
            flaky: 3,
            ..Default::default()
        },
        None,
    )
    .await;
    assert_eq!(r.unwrap(), "firmware-v1");
    assert!(events.iter().any(|e| e
        .message
        .as_deref()
        .is_some_and(|m| m.starts_with("Lost contact"))));
    assert_eq!(state.lock().unwrap().deleted, Vec::<String>::new());
}

#[tokio::test]
async fn lasting_outage_before_execute_reports_lost_contact_and_cleans_up() {
    // Prepare never answers: nothing was executed, so cleanup runs.
    let (r, _, state) = flash_with(
        Mock {
            down: true,
            ..Default::default()
        },
        None,
    )
    .await;
    let err = r.unwrap_err();
    assert!(matches!(err, FlashError::LostContact { .. }), "{err}");
    assert!(err.to_string().contains("may still be flashing"));
    let deleted = state.lock().unwrap().deleted.clone();
    assert!(
        deleted.contains(&"update:firmware-v1".to_owned()),
        "{deleted:?}"
    );
}

#[tokio::test]
async fn missing_status_gives_up_after_a_few_polls() {
    let (r, _, _) = flash_with(
        Mock {
            no_status: true,
            ..Default::default()
        },
        None,
    )
    .await;
    let err = r.unwrap_err();
    assert!(
        matches!(err, FlashError::StatusMissing { polls, .. } if polls == sovd_client::flash::MAX_MISSING_STATUS_POLLS),
        "{err}"
    );
}

#[tokio::test]
async fn cancel_before_execute_cleans_up() {
    let (r, _, state) = flash_with(
        Mock {
            hang: true,
            ..Default::default()
        },
        Some(400),
    )
    .await;
    assert!(matches!(r.unwrap_err(), FlashError::Cancelled));
    let st = state.lock().unwrap();
    assert!(
        st.deleted.contains(&"update:firmware-v1".to_owned()),
        "{:?}",
        st.deleted
    );
    assert!(
        st.deleted.contains(&"bulk:updates/firmware-v1".to_owned()),
        "{:?}",
        st.deleted
    );
}

#[tokio::test]
async fn cancel_during_execute_detaches_and_keeps_the_update() {
    let (r, events, state) = flash_with(
        Mock {
            hang_execute: true,
            ..Default::default()
        },
        Some(900),
    )
    .await;
    let err = r.unwrap_err();
    assert!(matches!(err, FlashError::Detached { .. }), "{err}");
    assert_eq!(events.last().unwrap().stage, FlashStage::Cancelled);
    assert!(events
        .last()
        .unwrap()
        .message
        .as_deref()
        .unwrap()
        .contains("may still be flashing"));
    assert_eq!(state.lock().unwrap().deleted, Vec::<String>::new());
}

#[tokio::test]
async fn failed_execute_cleans_up() {
    let (r, _, state) = flash_with(
        Mock {
            fail_execute: true,
            ..Default::default()
        },
        None,
    )
    .await;
    assert!(matches!(r.unwrap_err(), FlashError::PhaseFailed { .. }));
    assert!(state
        .lock()
        .unwrap()
        .deleted
        .contains(&"update:firmware-v1".to_owned()));
}

#[tokio::test]
async fn invalid_intel_hex_is_not_uploaded() {
    let (base, state) = serve(Mock::default()).await;
    let client = SovdClient::builder().base_url(base).build().unwrap();
    let pkg = tempfile_path::TempFile::with_ext(b":0400000001020304F3\n:00000001FF\n", "hex");
    let (_, sink) = collector();
    let err = run_flash(
        &client,
        &plan(pkg.path(), FlashMode::Stepwise),
        CancellationToken::new(),
        sink,
    )
    .await
    .unwrap_err();
    assert!(matches!(err, FlashError::InvalidHex { .. }), "{err}");
    assert!(err.to_string().contains("checksum"), "{err}");
    assert!(state.lock().unwrap().bulk.is_empty());
}

#[tokio::test]
async fn valid_hex_flashes_with_a_given_signature() {
    let (base, state) = serve(Mock::default()).await;
    let client = SovdClient::builder().base_url(base).build().unwrap();
    let pkg = tempfile_path::TempFile::with_ext(b":0400000001020304F2\n:00000001FF\n", "hex");
    let (events, sink) = collector();
    let mut p = plan(pkg.path(), FlashMode::Stepwise);
    p.file_signature = Some("vendor:abc".into());
    run_flash(&client, &p, CancellationToken::new(), sink)
        .await
        .unwrap();
    let st = state.lock().unwrap();
    assert_eq!(
        st.manifests["firmware-v1"]["targets"][0]["file_signature"],
        "vendor:abc"
    );
    assert!(events.lock().unwrap().iter().any(|e| e
        .detail
        .as_deref()
        .is_some_and(|d| d.starts_with("Intel HEX OK"))));
}

#[tokio::test]
async fn missing_updates_collection_stops_before_uploading() {
    let (base, state) = serve(Mock::default()).await;
    let client = SovdClient::builder().base_url(base).build().unwrap();
    let pkg = package(b"fw");
    let (_, sink) = collector();
    let mut p = plan(pkg.path(), FlashMode::Stepwise);
    p.updates_entity = Some(EntityRef::app("nowhere"));
    let err = run_flash(&client, &p, CancellationToken::new(), sink)
        .await
        .unwrap_err();
    assert!(
        matches!(err, FlashError::NoUpdates { ref at } if at == "apps/nowhere"),
        "{err}"
    );
    assert!(state.lock().unwrap().bulk.is_empty());
}
