//! Local SOVD test server for fft-sovd-client.
//!
//! An Eclipse OpenSOVD server (`opensovd-server`, the same library the
//! OpenSOVD gateway uses) with:
//!
//! - the OpenSOVD mock topology (`opensovd-gateway --mock`: components `ecu`
//!   and `gateway`, apps, areas, data and faults), so the client's
//!   integration tests run against it unchanged;
//! - demo ECUs `bcm` and `tcu` with data, faults and a bulk-data store, whose
//!   `sw.version` changes after a successful flash;
//! - the app `update-example` (the desktop app's default upload target);
//! - a vehicle-level `/updates` provider that flashes any uploaded file with
//!   simulated steps and progress.
//!
//! Every bulk-data store shares one in-memory store, so a package uploaded to
//! any entity can be flashed through `/updates`.

mod extras;

use std::collections::HashMap;
use std::sync::{Arc, RwLock as StdRwLock};
use std::time::Duration;

use clap::Parser;
use futures::StreamExt as _;
use opensovd_core::{
    App, Area, BulkDataProvider as _, Component, DataError, Fault, FromRequest, Phase, Status,
    ToModel, UpdateDescriptor, UpdateError, UpdateFeedback, UpdateProvider, UpdateRequest,
};
use opensovd_mocks::{InMemoryBulkDataProvider, create_mock_topology};
use opensovd_models::data::DataCategory;
use opensovd_models::updates::{
    Phase as ModelPhase, Status as ModelStatus, UpdateDetail, UpdateStatus,
};
use opensovd_models::{ErrorCode, GenericError};
use opensovd_providers::data::{Constant, DataProviderBuilder, ReadableDataResource, Value};
use opensovd_providers::faults::{BuiltFaultProvider, FaultProviderBuilder};
use opensovd_server::Server;
use serde::Serialize;
use serde_json::{Map, json};
use sha2::{Digest as _, Sha256};
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::time::sleep;

#[derive(Parser, Debug)]
#[command(
    name = "fft-sovd-testserver",
    about = "Local SOVD test server with demo ECUs"
)]
struct Cli {
    /// Address to listen on. Use 0.0.0.0 to reach it from other machines.
    #[arg(long, env = "SOVD_HOST", default_value = "127.0.0.1")]
    host: String,
    /// TCP port.
    #[arg(long, env = "SOVD_PORT", default_value_t = 7690)]
    port: u16,
    /// Pause between simulated flashing steps, in milliseconds.
    #[arg(long, env = "SOVD_STEP_MS", default_value_t = 600)]
    step_ms: u64,
    /// Number of simulated flash blocks to write.
    #[arg(long, env = "SOVD_BLOCKS", default_value_t = 8)]
    blocks: u32,
    /// Serve only the OpenSOVD mock entities, exactly like
    /// `opensovd-gateway --mock` (for the sovd-client integration tests).
    #[arg(long, env = "SOVD_MOCK_ONLY")]
    mock_only: bool,
}

#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
struct VendorInfo {
    version: &'static str,
    name: &'static str,
    server: &'static str,
}

const VENDOR_INFO: VendorInfo = VendorInfo {
    version: env!("CARGO_PKG_VERSION"),
    // Same vendor name as the OpenSOVD gateway, so the client tests match.
    name: "OpenSOVD",
    server: "fft-sovd-testserver",
};

/// Current software version per flashable demo ECU.
type Versions = Arc<StdRwLock<HashMap<String, String>>>;

// ── Data ──────────────────────────────────────────────────────────────────────

/// `sw.version` that the update provider bumps after a successful flash.
struct SwVersion {
    entity: String,
    versions: Versions,
}

#[async_trait::async_trait]
impl ReadableDataResource for SwVersion {
    type Value = Value<String>;

    async fn read(&self) -> Result<Value<String>, DataError> {
        let v = self
            .versions
            .read()
            .ok()
            .and_then(|m| m.get(&self.entity).cloned())
            .unwrap_or_default();
        Ok(Value::new(v))
    }
}

fn constant<T: Serialize + schemars::JsonSchema>(v: T) -> Constant {
    Constant::new(v).unwrap_or_else(|e| panic!("constant data: {e}"))
}

fn fault(code: &str, name: &str, severity: u32, status: &str, scope: &str) -> Fault {
    Fault {
        code: code.into(),
        scope: Some(scope.into()),
        display_code: None,
        fault_name: name.into(),
        fault_translation_id: None,
        severity: Some(severity),
        status: Some(Map::from_iter([("aggregatedStatus".into(), json!(status))])),
        symptom: None,
        symptom_translation_id: None,
        tags: vec![scope.into()],
    }
}

fn bcm_faults() -> BuiltFaultProvider {
    FaultProviderBuilder::new()
        .fault(fault(
            "B1001",
            "Driver door ajar switch implausible",
            3,
            "active",
            "body",
        ))
        .environment_data(json!({ "batteryVoltage": 12.4, "vehicleSpeed": 0 }))
        .fault(fault(
            "B1A20",
            "Interior light circuit open",
            5,
            "passive",
            "body",
        ))
        .build()
        .unwrap_or_else(|e| panic!("bcm faults: {e}"))
}

fn tcu_faults() -> BuiltFaultProvider {
    FaultProviderBuilder::new()
        .fault(fault(
            "U0184",
            "Lost communication with radio module",
            4,
            "passive",
            "network",
        ))
        .build()
        .unwrap_or_else(|e| panic!("tcu faults: {e}"))
}

/// A demo ECU with identification and live data, faults and a bulk-data store.
#[allow(clippy::too_many_arguments)]
fn demo_ecu(
    id: &str,
    name: &str,
    area: &str,
    hw_sn: &str,
    extra: &[(&str, &str, f64)],
    faults: extras::ClearableFaults,
    versions: &Versions,
    store: &InMemoryBulkDataProvider,
) -> Component {
    let mut b = DataProviderBuilder::new()
        .read_data(
            "sw.version",
            "Software Version",
            &DataCategory::IdentData,
            SwVersion {
                entity: id.into(),
                versions: Arc::clone(versions),
            },
        )
        .read_data(
            "hw.version",
            "Hardware Version",
            &DataCategory::IdentData,
            constant("1.0"),
        )
        .read_data(
            "hw.sn",
            "Hardware Serial Number",
            &DataCategory::IdentData,
            constant(hw_sn),
        )
        .read_data(
            "voltage",
            "Supply Voltage",
            &DataCategory::CurrentData,
            constant(12.6),
        )
        .groups(["power"]);
    for (data_id, data_name, value) in extra {
        b = b.read_data(
            *data_id,
            *data_name,
            &DataCategory::CurrentData,
            constant(*value),
        );
    }
    let data = b.build().unwrap_or_else(|e| panic!("{id} data: {e:?}"));
    Component::new(id, name)
        .with_tags(vec![area.into(), "demo".into(), "flashable".into()])
        .with_area_id(area)
        .with_data_provider(data)
        .with_fault_provider(faults)
        .with_bulkdata_provider(store.clone())
}

// ── Updates ──────────────────────────────────────────────────────────────────

#[derive(Debug)]
struct Update {
    detail: UpdateDetail,
}

#[async_trait::async_trait]
impl FromRequest for Update {
    async fn from_request(request: UpdateRequest) -> Result<Self, UpdateError> {
        let mut detail: UpdateDetail = request.try_json().await?;
        if detail.id.is_none() {
            detail.id = Some(format!("update-{}", detail.update_name));
        }
        if detail.targets.is_empty() {
            return Err(UpdateError::ProviderError("manifest has no targets".into()));
        }
        Ok(Self { detail })
    }
}

impl UpdateDescriptor for Update {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn id(&self) -> String {
        self.detail.id.clone().unwrap_or_default()
    }
    fn update_name(&self) -> String {
        self.detail.update_name.clone()
    }
    fn size(&self) -> u64 {
        self.detail.size
    }
    fn automated(&self) -> Option<bool> {
        self.detail.automated
    }
}

#[derive(Debug)]
struct Feedback {
    phase: Phase,
    status: Status,
    progress: Option<u8>,
    step: Option<String>,
    error: Option<String>,
}

impl UpdateFeedback for Feedback {
    fn phase(&self) -> Phase {
        self.phase.clone()
    }
    fn status(&self) -> Status {
        self.status.clone()
    }
    fn progress(&self) -> Option<u8> {
        self.progress
    }
    fn step(&self) -> Option<String> {
        self.step.clone()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl ToModel<UpdateStatus> for Feedback {
    fn to_model(&self) -> UpdateStatus {
        UpdateStatus {
            phase: match self.phase {
                Phase::Prepare => ModelPhase::Prepare,
                Phase::Execute => ModelPhase::Execute,
            },
            status: match self.status {
                Status::Pending => ModelStatus::Pending,
                Status::InProgress => ModelStatus::InProgress,
                Status::Completed => ModelStatus::Completed,
                Status::Failed(_) => ModelStatus::Failed,
            },
            progress: self.progress,
            subprogress: None,
            step: self.step.clone(),
            step_translation_id: None,
            error: self
                .error
                .as_ref()
                .map(|m| GenericError::new(ErrorCode::ErrorResponse, m.clone())),
        }
    }
}

type FeedbackTx = watch::Sender<Option<Arc<dyn UpdateFeedback>>>;

struct Reporter {
    tx: FeedbackTx,
    phase: Phase,
}

impl Reporter {
    fn step(&self, progress: u8, step: impl Into<String>) {
        let step = step.into();
        tracing::info!(target: "flash", phase = ?self.phase, progress, "{step}");
        let _ = self.tx.send(Some(Arc::new(Feedback {
            phase: self.phase.clone(),
            status: Status::InProgress,
            progress: Some(progress),
            step: Some(step),
            error: None,
        })));
    }
    fn done(&self) {
        let _ = self.tx.send(Some(Arc::new(Feedback {
            phase: self.phase.clone(),
            status: Status::Completed,
            progress: Some(100),
            step: None,
            error: None,
        })));
    }
    fn fail(&self, progress: u8, msg: impl Into<String>) {
        let msg = msg.into();
        tracing::warn!(target: "flash", phase = ?self.phase, "failed: {msg}");
        let _ = self.tx.send(Some(Arc::new(Feedback {
            phase: self.phase.clone(),
            status: Status::Failed(UpdateError::ProviderError(msg.clone())),
            progress: Some(progress),
            step: None,
            error: Some(msg),
        })));
    }
}

/// Simulated flashing of the uploaded package to each target entity.
///
/// GUESS: a real ECU flash (UDS 0x34/0x36/0x37 via the Classic Diagnostic
/// Adapter) has more steps; these mirror their shape so the UI has something
/// realistic to show. A package whose file name contains `fail` fails while
/// writing, to test the error path.
#[derive(Clone)]
struct FlashProvider {
    store: InMemoryBulkDataProvider,
    versions: Versions,
    step: Duration,
    blocks: u32,
}

/// What the prepare phase found out about one target.
struct Checked {
    entity: String,
    file: String,
    bytes: usize,
}

impl FlashProvider {
    fn parse_uri(uri: &str) -> Option<(&str, &str)> {
        uri.strip_prefix("bulk-data://")?.split_once('/')
    }

    async fn load(&self, uri: &str) -> Result<Vec<u8>, String> {
        let (cat, id) = Self::parse_uri(uri)
            .ok_or_else(|| format!("target file {uri:?} is not a bulk-data://category/id URI"))?;
        let mut bulk = self
            .store
            .bulk_download(cat, id)
            .await
            .map_err(|e| format!("package {uri} not found in bulk-data: {e}"))?;
        let mut bytes = Vec::new();
        while let Some(chunk) = bulk.data.next().await {
            bytes.extend_from_slice(&chunk.map_err(|e| e.to_string())?);
        }
        Ok(bytes)
    }

    async fn prepare_phase(&self, detail: &UpdateDetail, r: &Reporter) -> Option<Vec<Checked>> {
        let mut checked = Vec::new();
        r.step(5, "Checking preconditions: ignition on, battery 12.6 V");
        sleep(self.step).await;
        for t in &detail.targets {
            r.step(20, format!("Reading package {} for {}", t.file, t.entity));
            let bytes = match self.load(&t.file).await {
                Ok(b) => b,
                Err(e) => {
                    r.fail(20, e);
                    return None;
                }
            };
            if bytes.is_empty() {
                r.fail(20, format!("package {} is empty", t.file));
                return None;
            }
            sleep(self.step).await;
            r.step(
                50,
                format!("Verifying signature of {} ({} bytes)", t.file, bytes.len()),
            );
            if let Some(expected) = t.file_signature.strip_prefix("sha256:") {
                let actual = hex(&Sha256::digest(&bytes));
                if !expected.eq_ignore_ascii_case(&actual) {
                    r.fail(
                        50,
                        format!(
                            "signature mismatch for {}: expected sha256 {expected}, got {actual}",
                            t.file
                        ),
                    );
                    return None;
                }
            }
            sleep(self.step).await;
            checked.push(Checked {
                entity: t.entity.clone(),
                file: t.file.clone(),
                bytes: bytes.len(),
            });
        }
        r.step(90, "Package accepted");
        sleep(self.step).await;
        r.done();
        Some(checked)
    }

    async fn execute_phase(&self, detail: &UpdateDetail, checked: Vec<Checked>, r: &Reporter) {
        let n = u32::try_from(checked.len()).unwrap_or(1).max(1);
        for (i, c) in (0u32..).zip(checked) {
            let base = i * 100 / n;
            let span = 100 / n;
            let at = |frac: u32| u8::try_from(base + span * frac / 100).unwrap_or(99).min(99);
            r.step(at(2), format!("{}: entering programming session", c.entity));
            sleep(self.step).await;
            r.step(at(8), format!("{}: security access granted", c.entity));
            sleep(self.step).await;
            r.step(at(15), format!("{}: erasing flash memory", c.entity));
            sleep(self.step).await;
            let blocks = self.blocks.max(1);
            let block_size = c.bytes.div_ceil(blocks as usize);
            for b in 1..=blocks {
                if b == blocks.div_ceil(2) + 1 && c.file.to_ascii_lowercase().contains("fail") {
                    r.fail(
                        at(15 + 70 * b / blocks),
                        format!(
                            "{}: simulated write error at block {b}/{blocks} (package name contains \"fail\")",
                            c.entity
                        ),
                    );
                    return;
                }
                r.step(
                    at(15 + 70 * b / blocks),
                    format!(
                        "{}: writing block {b}/{blocks} ({block_size} bytes)",
                        c.entity
                    ),
                );
                sleep(self.step).await;
            }
            r.step(at(90), format!("{}: verifying checksum", c.entity));
            sleep(self.step).await;
            r.step(at(97), format!("{}: resetting ECU", c.entity));
            sleep(self.step).await;
            if let Ok(mut v) = self.versions.write()
                && let Some(cur) = v.get_mut(&c.entity)
            {
                *cur = detail.update_name.clone();
            }
        }
        r.done();
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

fn detail_of(update: &dyn UpdateDescriptor) -> Result<UpdateDetail, UpdateError> {
    update
        .as_any()
        .downcast_ref::<Update>()
        .map(|u| u.detail.clone())
        .ok_or_else(|| UpdateError::ProviderError("unexpected update type".into()))
}

impl UpdateProvider for FlashProvider {
    fn prepare(&self, update: &dyn UpdateDescriptor, tx: FeedbackTx) -> Result<(), UpdateError> {
        let detail = detail_of(update)?;
        let this = self.clone();
        tokio::spawn(async move {
            let r = Reporter {
                tx,
                phase: Phase::Prepare,
            };
            this.prepare_phase(&detail, &r).await;
        });
        Ok(())
    }

    fn execute(&self, update: &dyn UpdateDescriptor, tx: FeedbackTx) -> Result<(), UpdateError> {
        let detail = detail_of(update)?;
        let this = self.clone();
        tokio::spawn(async move {
            // Re-check quietly: the server keeps no state between phases here.
            let (quiet, _) = watch::channel(None);
            let check = Reporter {
                tx: quiet,
                phase: Phase::Prepare,
            };
            let fast = FlashProvider {
                step: Duration::ZERO,
                ..this.clone()
            };
            let r = Reporter {
                tx,
                phase: Phase::Execute,
            };
            match fast.prepare_phase(&detail, &check).await {
                Some(checked) => this.execute_phase(&detail, checked, &r).await,
                None => r.fail(0, "package no longer valid; run prepare again"),
            }
        });
        Ok(())
    }

    fn automated(&self, update: &dyn UpdateDescriptor, tx: FeedbackTx) -> Result<(), UpdateError> {
        let detail = detail_of(update)?;
        let this = self.clone();
        tokio::spawn(async move {
            let prep = Reporter {
                tx: tx.clone(),
                phase: Phase::Prepare,
            };
            if let Some(checked) = this.prepare_phase(&detail, &prep).await {
                let exec = Reporter {
                    tx,
                    phase: Phase::Execute,
                };
                this.execute_phase(&detail, checked, &exec).await;
            }
        });
        Ok(())
    }
}

// ── Main ─────────────────────────────────────────────────────────────────────

async fn build_topology(cli: &Cli) -> (opensovd_core::Topology, Arc<extras::Extras>) {
    let step = Duration::from_millis(cli.step_ms);
    if cli.mock_only {
        return (
            create_mock_topology().await,
            extras::Extras::new(HashMap::new(), step),
        );
    }
    let bcm_x = extras::Ecu::new(&["B1001", "B1A20"]);
    let tcu_x = extras::Ecu::new(&["U0184"]);
    let store = InMemoryBulkDataProvider::default();
    let versions: Versions = Arc::new(StdRwLock::new(HashMap::from([
        ("bcm".to_string(), "4.2.0".to_string()),
        ("tcu".to_string(), "1.8.3".to_string()),
    ])));

    let bcm = demo_ecu(
        "bcm",
        "Body Control Module",
        "body",
        "BCM-HW-0042-2026",
        &[("interior_temperature", "Interior Temperature", 21.5)],
        extras::ClearableFaults::new(bcm_faults(), Arc::clone(&bcm_x.cleared)),
        &versions,
        &store,
    );
    let tcu = demo_ecu(
        "tcu",
        "Telematics Control Unit",
        "network",
        "TCU-HW-0815-2026",
        &[("signal_strength", "LTE Signal Strength (dBm)", -71.0)],
        extras::ClearableFaults::new(tcu_faults(), Arc::clone(&tcu_x.cleared)),
        &versions,
        &store,
    );
    let update_app = App::new("update-example", "Update Example")
        .with_component_id("gateway")
        .with_tags(vec!["updates".into()])
        .with_bulkdata_provider(store.clone());

    // Same entities as `opensovd-gateway --mock`.
    let topology = create_mock_topology().await;
    {
        let mut t = topology.write().await;
        t.add_area(Area::new("body", "Body Domain").with_tags(vec!["domain".into()]));
        t.add_component(bcm);
        t.add_component(tcu);
        t.add_app(update_app);
        // Replaces the mock's always-failing vehicle-level provider.
        t.add_update_provider::<Update, Feedback, UpdateStatus>(FlashProvider {
            store,
            versions,
            step: Duration::from_millis(cli.step_ms),
            blocks: cli.blocks,
        });
    }
    let ecus = HashMap::from([("bcm".to_owned(), bcm_x), ("tcu".to_owned(), tcu_x)]);
    (topology, extras::Extras::new(ecus, step))
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "warn,flash=info,fft=info,tower_http=info".into()),
        )
        .init();

    let (topology, extra) = build_topology(&cli).await;
    let addr = format!("{}:{}", cli.host, cli.port);
    let listener = TcpListener::bind(&addr).await?;
    let base = format!("http://{addr}/sovd");
    let server = Server::builder()
        .listener(listener)
        .topology(topology)
        .layer(axum::middleware::from_fn_with_state(extra, extras::layer))
        .layer(opensovd_extra::trace::server_layer())
        .base_uri(base.as_str())?
        .vendor_info(VENDOR_INFO)
        .build()?;

    tracing::info!(target: "fft", "SOVD test server on {base}/v1 (Ctrl+C to stop)");
    tokio::select! {
        r = server.serve() => r?,
        _ = tokio::signal::ctrl_c() => tracing::info!(target: "fft", "stopping"),
    }
    Ok(())
}
