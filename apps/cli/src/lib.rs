//! `fft-sovd`: the command line edition of the FFT SOVD client.
//!
//! Every command goes through the same `sovd-client` crate as the desktop
//! app, so both behave the same against a server. Output is a plain table by
//! default and JSON with `--json`, for scripts and CI.

use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;

use fft_core::activity::ActivityLog;
use std::str::FromStr;
use std::time::Duration;

use clap::{Args, Parser, Subcommand, ValueEnum};
use serde::Serialize;
use sovd_client::models::DataCategory;
use sovd_client::{DataQuery, EntityKind, EntityRef, FaultQuery, SovdClient};

mod flash;
mod table;

use table::Table;

/// Default server root, where the OpenSOVD gateway listens out of the box.
pub const DEFAULT_URL: &str = "http://localhost:7690/sovd";

const LONG_ABOUT: &str = "\
fft-sovd talks to SOVD servers (Service-Oriented Vehicle Diagnostics, ISO 17978), \
such as an Eclipse OpenSOVD gateway. It reads what a vehicle's ECUs offer \
(components, apps, data, faults) and flashes software packages to them. It is the \
command line edition of the fft-sovd-client desktop app and can do everything the \
app does, without a desktop session.

A typical session:
  1. fft-sovd info                       check the server and its SOVD version
  2. fft-sovd list components            find the ECU you want
  3. fft-sovd entity components/bcm      see what it offers
  4. fft-sovd sw-version bcm             read its installed software version
  5. fft-sovd flash fw.bin -t bcm --upload-to apps/update-example

ENTITY arguments are written kind/id[/sub...], with kind components, apps, areas \
or functions (short: c, a, f), e.g. components/hpc/ecu1. Where only a component \
makes sense, a bare id such as bcm is read as components/bcm.

Connection options (--url, --token, --timeout, --json) work before or after the \
command and can also be set through the environment.";

const AFTER_HELP: &str = "\
Environment:
  FFT_SOVD_URL       server root, same as --url
  FFT_SOVD_TOKEN     bearer token, same as --token
  FFT_SOVD_LOG_FILE  log file, same as --log-file

Log file: --log-file without a path appends to the desktop app's activity log
(macOS ~/Library/Logs/dev.fft.sovd-client/fft-sovd-client.log, Linux
~/.local/share/dev.fft.sovd-client/logs/fft-sovd-client.log).

Exit status: 0 on success, 1 on any error (the message goes to stderr as \"error: ...\").
With --json, stdout carries only JSON, so the output can be piped into jq.

No server at hand? Start the local test server from the repository with server/start.sh \
and use --url http://127.0.0.1:7690/sovd.";

/// Command line SOVD (ISO 17978) client: read ECU data and faults, flash packages.
#[derive(Debug, Parser)]
#[command(
    name = "fft-sovd",
    version,
    about,
    long_about = LONG_ABOUT,
    after_help = AFTER_HELP,
    propagate_version = true
)]
pub struct Cli {
    #[command(flatten)]
    pub conn: Connection,

    /// Print JSON instead of tables.
    #[arg(long, global = true)]
    pub json: bool,

    /// Print more: for flash, every request, hash, status change and timing.
    #[arg(long, short = 'v', global = true)]
    pub verbose: bool,

    /// Append what this run does (command, timing, result, every flash step
    /// and a per-stage profile) to a log file. Without PATH: the desktop
    /// app's log file, so both tools profile into one place.
    #[arg(
        long,
        global = true,
        env = "FFT_SOVD_LOG_FILE",
        value_name = "PATH",
        num_args = 0..=1,
        default_missing_value = ""
    )]
    pub log_file: Option<PathBuf>,

    #[command(subcommand)]
    pub command: Command,
}

/// How to reach the server.
#[derive(Debug, Args)]
pub struct Connection {
    /// Server root (unversioned), e.g. `http://host:7690/sovd`. The SOVD
    /// version is picked from its version-info.
    #[arg(long, short = 'u', env = "FFT_SOVD_URL", default_value = DEFAULT_URL, global = true)]
    pub url: String,

    /// Treat --url as the versioned base URI (e.g. .../sovd/v1) and skip
    /// version discovery.
    #[arg(long, global = true)]
    pub no_discover: bool,

    /// Bearer token sent with every request.
    #[arg(long, env = "FFT_SOVD_TOKEN", hide_env_values = true, global = true)]
    pub token: Option<String>,

    /// Request timeout in seconds.
    #[arg(long, default_value_t = 30, global = true)]
    pub timeout: u64,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Check the server: its SOVD versions and the collections it offers.
    #[command(
        long_about = "Check the server: read its version-info, pick the newest SOVD version and \
list the top-level collections (components, apps, areas, updates, ...) it offers. \
Run this first to confirm --url is right. The desktop app's Connection screen shows the same.",
        after_help = "Example:\n  fft-sovd info --url http://127.0.0.1:7690/sovd"
    )]
    Info,
    /// List the entities of one kind (components, apps or areas).
    #[command(
        long_about = "List the entities of one kind. Components are usually ECUs, apps are \
software running on them, areas group components (e.g. body, network). The ID column is \
what other commands take, e.g. components/<ID>.",
        after_help = "Examples:\n  fft-sovd list components\n  fft-sovd list apps --json\n  fft-sovd list components --tag powertrain"
    )]
    List {
        #[arg(value_enum)]
        kind: Kind,
        /// Only entities with this tag (components only, repeatable).
        #[arg(long)]
        tag: Vec<String>,
    },
    /// Show what one entity offers (data, faults, updates, ...).
    #[command(
        long_about = "Show one entity: its name, variant and the resource collections it \
offers, such as data, faults, bulk-data and updates. ENTITY is kind/id[/sub...].",
        after_help = "Examples:\n  fft-sovd entity components/bcm\n  fft-sovd entity components/hpc/ecu1 --json"
    )]
    Entity { entity: EntityArg },
    /// List direct children: subcomponents, hosted apps or contained entities.
    #[command(
        after_help = "Examples:\n  fft-sovd children components/hpc\n  fft-sovd children components/hpc hosts\n  fft-sovd children areas/body contains"
    )]
    Children {
        entity: EntityArg,
        /// subcomponents (of a component), hosts (apps on a component) or contains (entities in an area).
        #[arg(value_enum, default_value_t = Relation::Subcomponents)]
        relation: Relation,
    },
    /// Read the installed software version of a component (its sw.version data).
    #[command(
        name = "sw-version",
        visible_alias = "version-of",
        long_about = "Read the software version a component reports in its sw.version data \
resource, the same value the desktop app shows next to the flash target and before and \
after flashing. Prints \"unknown\" (or null with --json) if the component has none.",
        after_help = "Examples:\n  fft-sovd sw-version bcm\n  fft-sovd sw-version components/tcu --json"
    )]
    SwVersion {
        /// Component id (bcm) or entity path (components/bcm).
        entity: ComponentArg,
    },
    /// Read data resources: list them or read one value.
    #[command(subcommand)]
    Data(DataCmd),
    /// Read faults (diagnostic trouble codes).
    #[command(subcommand)]
    Faults(FaultsCmd),
    /// Flash a package: upload, register, prepare and execute an update.
    #[command(
        long_about = "Flash a software package to a component, in the same steps as the \
desktop app's Flash panel:

  1. hash      compute the package's SHA-256 for the manifest
  2. upload    POST the file to ENTITY/bulk-data/CATEGORY (--upload-to, --category)
  3. register  POST an update manifest to the updates collection (--updates-on)
  4. prepare   PUT .../prepare and poll the status until it completes
  5. execute   PUT .../execute and poll until the ECU reports completed
               (--automated runs 4 and 5 as one PUT .../automated)

Before and after, the target's sw.version is read and printed, so you can see the \
version change. Progress is printed as one line per stage change or 10 % step; \
--verbose adds every request, the package hash, each status change and how long \
each phase took. With --json every progress event is one JSON object per line \
(verbose lines carry a \"detail\" field). Ctrl-C stops waiting; the \
server may still finish the update, because SOVD has no call to abort it.",
        after_help = "Examples:\n  \
# local test server (server/start.sh)\n  \
fft-sovd flash fw.bin --target bcm --upload-to apps/update-example\n\n  \
# OpenSOVD gateway --mock: updates live on the app that receives the upload\n  \
fft-sovd flash fw.bin -t ecu --upload-to apps/ota_manager --updates-on apps/ota_manager\n\n  \
# machine-readable progress\n  \
fft-sovd flash fw.bin -t bcm --upload-to apps/update-example --json | jq -c .stage"
    )]
    Flash(FlashArgs),
}

#[derive(Debug, Args)]
pub struct FlashArgs {
    /// The package file.
    pub package: std::path::PathBuf,
    /// The component the package is flashed to, e.g. ecu1.
    #[arg(long, short = 't')]
    pub target: String,
    /// Entity whose bulk-data store receives the file, e.g. apps/update-example.
    #[arg(long)]
    pub upload_to: EntityArg,
    /// Bulk-data category to upload into.
    #[arg(long, default_value = "updates")]
    pub category: String,
    /// Update id. Defaults to the file name plus a timestamp, unique per run.
    #[arg(long)]
    pub id: Option<String>,
    /// Update display name. Defaults to the package file name.
    #[arg(long)]
    pub name: Option<String>,
    /// Entity that holds the updates collection. Default: vehicle level.
    /// On the OpenSOVD gateway this is the same app as --upload-to.
    #[arg(long)]
    pub updates_on: Option<EntityArg>,
    /// Use one automated call instead of prepare + execute.
    #[arg(long)]
    pub automated: bool,
    /// Time between status polls, in milliseconds.
    #[arg(long, default_value_t = 1000)]
    pub poll_ms: u64,
    /// Give up on a phase after this many seconds.
    #[arg(long)]
    pub phase_timeout: Option<u64>,
    /// Do not read the target's sw.version before and after flashing.
    #[arg(long)]
    pub no_version_check: bool,
}

#[derive(Debug, Subcommand)]
pub enum DataCmd {
    /// List the data resources of an entity.
    #[command(
        after_help = "Examples:\n  fft-sovd data list components/bcm\n  fft-sovd data list components/bcm --category identData"
    )]
    List {
        entity: EntityArg,
        /// identData, currentData, storedData, sysInfo or x-... (repeatable).
        #[arg(long)]
        category: Vec<String>,
        /// Only resources in this group (repeatable).
        #[arg(long)]
        group: Vec<String>,
        /// Only resources with this tag (repeatable).
        #[arg(long)]
        tag: Vec<String>,
    },
    /// Read the current value of one data resource, printed as JSON.
    #[command(
        after_help = "Examples:\n  fft-sovd data read components/bcm sw.version\n  fft-sovd data read components/bcm voltage --schema --json"
    )]
    Read {
        entity: EntityArg,
        /// Data resource id, as listed by `data list`.
        id: String,
        /// Include the value's JSON schema.
        #[arg(long)]
        schema: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum FaultsCmd {
    /// List the faults of an entity.
    #[command(
        after_help = "Examples:\n  fft-sovd faults list components/bcm\n  fft-sovd faults list components/bcm --status state=active --json"
    )]
    List {
        entity: EntityArg,
        /// Only faults at this severity or more severe (lower number = more severe).
        #[arg(long)]
        severity: Option<u32>,
        /// Only faults in this scope, as the server names it.
        #[arg(long)]
        scope: Option<String>,
        /// Only faults with this tag (repeatable).
        #[arg(long)]
        tag: Vec<String>,
        /// Status filter as key=value, e.g. state=active (repeatable).
        #[arg(long, value_parser = parse_key_value)]
        status: Vec<(String, String)>,
    },
    /// Show one fault with its environment data.
    #[command(after_help = "Example:\n  fft-sovd faults get components/bcm B1001")]
    Get {
        entity: EntityArg,
        /// Fault code, as listed by `faults list`.
        code: String,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum Kind {
    Components,
    Apps,
    Areas,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum Relation {
    Subcomponents,
    Hosts,
    Contains,
}

/// An entity path as typed on the command line: `kind/id[/sub...]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntityArg(pub EntityRef);

impl FromStr for EntityArg {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut parts = s.split('/').filter(|p| !p.is_empty());
        let (Some(kind), Some(id)) = (parts.next(), parts.next()) else {
            return Err(format!("expected kind/id, e.g. components/hpc, got {s:?}"));
        };
        let kind = match kind.to_ascii_lowercase().as_str() {
            "component" | "components" | "c" => EntityKind::Component,
            "app" | "apps" | "a" => EntityKind::App,
            "area" | "areas" => EntityKind::Area,
            "function" | "functions" | "f" => EntityKind::Function,
            other => {
                return Err(format!(
                    "unknown entity kind {other:?} (use components, apps, areas or functions)"
                ))
            }
        };
        Ok(Self(parts.fold(EntityRef::new(kind, id), EntityRef::child)))
    }
}

/// A component given as a bare id (`bcm`) or as an entity path
/// (`components/bcm`, `apps/x`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentArg(pub EntityRef);

impl FromStr for ComponentArg {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.contains('/') {
            s.parse::<EntityArg>().map(|e| Self(e.0))
        } else if s.is_empty() {
            Err("expected a component id, e.g. bcm".into())
        } else {
            Ok(Self(EntityRef::component(s)))
        }
    }
}

fn parse_key_value(s: &str) -> Result<(String, String), String> {
    s.split_once('=')
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .ok_or_else(|| format!("expected key=value, got {s:?}"))
}

/// Anything `run` can fail with.
#[derive(Debug, thiserror::Error)]
pub enum CliError {
    #[error(transparent)]
    Sovd(#[from] sovd_client::Error),
    #[error("could not write output: {0}")]
    Io(#[from] std::io::Error),
    #[error("could not encode JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("flash {0}")]
    Flash(#[from] sovd_client::flash::FlashError),
}

/// Builds the client: discovers the SOVD version unless `--no-discover`.
///
/// # Errors
/// Invalid URL, or the discovery request failed.
pub async fn connect(conn: &Connection) -> Result<SovdClient, sovd_client::Error> {
    let mut builder = SovdClient::builder().timeout(Duration::from_secs(conn.timeout));
    if let Some(t) = &conn.token {
        builder = builder.bearer_token(t);
    }
    if conn.no_discover {
        builder.base_url(&conn.url).build()
    } else {
        SovdClient::discover(&conn.url, builder).await
    }
}

/// Runs one command and writes its result to `out`.
///
/// # Errors
/// Server, transport or output errors.
pub async fn run(cli: &Cli, out: &mut impl Write) -> Result<(), CliError> {
    let log = cli.activity_log();
    let (action, target) = cli.command.describe();
    log.log("usage", &format!("{action} {target} on {}", cli.conn.url));
    let started = Instant::now();
    let result = run_command(cli, &log, out).await;
    let error = result.as_ref().err().map(ToString::to_string);
    log.usage(
        action,
        &target,
        started.elapsed(),
        error.as_deref().map_or(Ok(()), Err),
    );
    result
}

impl Cli {
    /// The log `--log-file` asks for, or a disabled one. A log that cannot
    /// be opened is reported on stderr and does not stop the command.
    #[must_use]
    pub fn activity_log(&self) -> ActivityLog {
        let Some(path) = &self.log_file else {
            return ActivityLog::disabled();
        };
        let path = if path.as_os_str().is_empty() {
            match fft_core::paths::default_log_file() {
                Some(p) => p,
                None => return ActivityLog::disabled(),
            }
        } else {
            path.clone()
        };
        ActivityLog::open(&path, "cli").unwrap_or_else(|e| {
            eprintln!("warning: cannot write log file {}: {e}", path.display());
            ActivityLog::disabled()
        })
    }
}

impl Command {
    /// Command name and its main argument, for the log.
    #[must_use]
    pub fn describe(&self) -> (&'static str, String) {
        let path = |e: &EntityRef| e.segments().join("/");
        match self {
            Self::Info => ("info", String::new()),
            Self::List { kind, .. } => ("list", format!("{kind:?}").to_lowercase()),
            Self::Entity { entity } => ("entity", path(&entity.0)),
            Self::Children { entity, .. } => ("children", path(&entity.0)),
            Self::SwVersion { entity } => ("sw-version", path(&entity.0)),
            Self::Data(DataCmd::List { entity, .. }) => ("data list", path(&entity.0)),
            Self::Data(DataCmd::Read { entity, id, .. }) => {
                ("data read", format!("{} {id}", path(&entity.0)))
            }
            Self::Faults(FaultsCmd::List { entity, .. }) => ("faults list", path(&entity.0)),
            Self::Faults(FaultsCmd::Get { entity, code }) => {
                ("faults get", format!("{} {code}", path(&entity.0)))
            }
            Self::Flash(f) => ("flash", format!("{} -> {}", f.package.display(), f.target)),
        }
    }
}

async fn run_command(cli: &Cli, log: &ActivityLog, out: &mut impl Write) -> Result<(), CliError> {
    let client = connect(&cli.conn).await?;
    let json = cli.json;
    match &cli.command {
        Command::Info => {
            let versions = client.version_info().await?;
            let caps = client.server_capabilities().await?;
            if json {
                return emit_json(
                    out,
                    &serde_json::json!({ "base_url": client.base_url().as_str(), "versions": versions.sovd_info, "capabilities": caps }),
                );
            }
            writeln!(out, "Base URI: {}", client.base_url())?;
            let mut t = Table::new(["VERSION", "BASE URI", "VENDOR"]);
            for v in &versions.sovd_info {
                let vendor = v.vendor_info.as_ref().map_or_else(String::new, |i| {
                    [i.name.as_deref(), i.version.as_deref()]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join(" ")
                });
                t.row([v.version.clone(), v.base_uri.clone(), vendor]);
            }
            t.write(out)?;
            writeln!(out)?;
            write_capabilities(out, &caps)?;
        }
        Command::List { kind, tag } => {
            let items = match kind {
                Kind::Components if !tag.is_empty() => {
                    let tags: Vec<&str> = tag.iter().map(String::as_str).collect();
                    client.list_components_tagged(&tags).await?
                }
                Kind::Components => client.list_components().await?,
                Kind::Apps => client.list_apps().await?,
                Kind::Areas => client.list_areas().await?,
            };
            write_entities(out, json, &items)?;
        }
        Command::Entity { entity } => {
            let caps = client.entity(&entity.0).await?;
            if json {
                return emit_json(out, &caps);
            }
            writeln!(out, "{} ({})", caps.name, caps.id)?;
            if let Some(variant) = &caps.variant {
                for (k, v) in variant {
                    writeln!(out, "  variant {k}: {v}")?;
                }
            }
            write_capabilities(out, &caps)?;
        }
        Command::Children { entity, relation } => {
            let items = match relation {
                Relation::Subcomponents => client.subcomponents(&entity.0).await?,
                Relation::Hosts => client.hosts(&entity.0).await?,
                Relation::Contains => client.contains(&entity.0).await?,
            };
            write_entities(out, json, &items)?;
        }
        Command::SwVersion { entity } => {
            let v = sovd_client::flash::software_version(&client, &entity.0).await?;
            if json {
                return emit_json(
                    out,
                    &serde_json::json!({ "entity": entity.0.segments().join("/"), "swVersion": v }),
                );
            }
            writeln!(out, "{}", v.as_deref().unwrap_or("unknown"))?;
        }
        Command::Data(cmd) => run_data(&client, cmd, json, out).await?,
        Command::Faults(cmd) => run_faults(&client, cmd, json, out).await?,
        Command::Flash(args) => flash::run(&client, args, json, cli.verbose, log, out).await?,
    }
    Ok(())
}

async fn run_data(
    client: &SovdClient,
    cmd: &DataCmd,
    json: bool,
    out: &mut impl Write,
) -> Result<(), CliError> {
    match cmd {
        DataCmd::List {
            entity,
            category,
            group,
            tag,
        } => {
            let mut q = DataQuery::default();
            for c in category {
                q = q.category(parse_category(c));
            }
            for g in group {
                q = q.group(g);
            }
            for t in tag {
                q = q.tag(t);
            }
            let items = client.list_data(&entity.0, &q).await?;
            if json {
                return emit_json(out, &items);
            }
            let mut t = Table::new(["ID", "NAME", "CATEGORY", "GROUPS"]);
            for d in &items {
                t.row([
                    d.id.clone(),
                    d.name.clone(),
                    d.category.as_str().to_owned(),
                    d.groups.as_deref().unwrap_or_default().join(","),
                ]);
            }
            t.write(out)?;
        }
        DataCmd::Read { entity, id, schema } => {
            let v = if *schema {
                client.read_data_with_schema(&entity.0, id).await?
            } else {
                client.read_data(&entity.0, id).await?
            };
            // A value has no fixed shape, so it is always printed as JSON;
            // without --json only the value itself.
            if json {
                emit_json(out, &v)?;
            } else {
                emit_json(out, &v.data)?;
                for e in v.errors.iter().flatten() {
                    let msg = e.error.as_ref().map_or("", |g| g.message.as_str());
                    writeln!(out, "error at {}: {msg}", e.path)?;
                }
            }
        }
    }
    Ok(())
}

async fn run_faults(
    client: &SovdClient,
    cmd: &FaultsCmd,
    json: bool,
    out: &mut impl Write,
) -> Result<(), CliError> {
    match cmd {
        FaultsCmd::List {
            entity,
            severity,
            scope,
            tag,
            status,
        } => {
            let mut q = FaultQuery::default();
            if let Some(s) = severity {
                q = q.severity(*s);
            }
            if let Some(s) = scope {
                q = q.scope(s);
            }
            for t in tag {
                q = q.tag(t);
            }
            for (k, v) in status {
                q = q.status(k, v);
            }
            let items = client.list_faults(&entity.0, &q).await?;
            if json {
                return emit_json(out, &items);
            }
            let mut t = Table::new(["CODE", "NAME", "SEVERITY", "SCOPE"]);
            for f in &items {
                t.row([
                    f.display_code.clone().unwrap_or_else(|| f.code.clone()),
                    f.fault_name.clone(),
                    f.severity.map_or_else(String::new, |s| s.to_string()),
                    f.scope.clone().unwrap_or_default(),
                ]);
            }
            t.write(out)?;
        }
        FaultsCmd::Get { entity, code } => {
            let f = client.get_fault(&entity.0, code).await?;
            if json {
                return emit_json(out, &f);
            }
            let i = &f.item;
            writeln!(
                out,
                "{}  {}",
                i.display_code.as_deref().unwrap_or(&i.code),
                i.fault_name
            )?;
            if let Some(s) = i.severity {
                writeln!(out, "severity: {s}")?;
            }
            if let Some(status) = &i.status {
                writeln!(
                    out,
                    "status:   {}",
                    serde_json::Value::Object(status.clone())
                )?;
            }
            if let Some(env) = &f.environment_data {
                writeln!(out, "environment data:")?;
                emit_json(out, env)?;
            }
        }
    }
    Ok(())
}

fn parse_category(s: &str) -> DataCategory {
    serde_json::from_value(serde_json::Value::String(s.to_owned()))
        .unwrap_or_else(|_| DataCategory::Custom(s.to_owned()))
}

fn emit_json(out: &mut impl Write, value: &impl Serialize) -> Result<(), CliError> {
    serde_json::to_writer_pretty(&mut *out, value)?;
    writeln!(out)?;
    Ok(())
}

fn write_entities(
    out: &mut impl Write,
    json: bool,
    items: &[sovd_client::EntityReference],
) -> Result<(), CliError> {
    if json {
        return emit_json(out, &items);
    }
    let mut t = Table::new(["ID", "NAME", "TAGS"]);
    for e in items {
        t.row([
            e.id.clone(),
            e.name.clone(),
            e.tags.as_deref().unwrap_or_default().join(","),
        ]);
    }
    t.write(out)?;
    Ok(())
}

fn write_capabilities(
    out: &mut impl Write,
    caps: &sovd_client::EntityCapabilities,
) -> Result<(), CliError> {
    let offered: Vec<&str> = [
        ("components", &caps.components),
        ("apps", &caps.apps),
        ("areas", &caps.areas),
        ("functions", &caps.functions),
        ("data", &caps.data),
        ("data-lists", &caps.data_lists),
        ("faults", &caps.faults),
        ("operations", &caps.operations),
        ("configurations", &caps.configurations),
        ("bulk-data", &caps.bulk_data),
        ("updates", &caps.updates),
        ("modes", &caps.modes),
        ("locks", &caps.locks),
        ("logs", &caps.logs),
        ("subcomponents", &caps.subcomponents),
        ("subareas", &caps.subareas),
        ("hosts", &caps.hosts),
        ("contains", &caps.contains),
    ]
    .into_iter()
    .filter_map(|(name, link)| link.as_ref().map(|_| name))
    .collect();
    writeln!(out, "Offers: {}", offered.join(", "))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_entity_paths() {
        let e: EntityArg = "components/hpc/ecu1".parse().unwrap();
        assert_eq!(e.0, EntityRef::component("hpc").child("ecu1"));
        let e: EntityArg = "app/flash-mgr".parse().unwrap();
        assert_eq!(e.0, EntityRef::app("flash-mgr"));
        assert!("components".parse::<EntityArg>().is_err());
        assert!("ecus/x".parse::<EntityArg>().is_err());
    }

    #[test]
    fn parses_known_and_custom_categories() {
        assert_eq!(parse_category("identData"), DataCategory::IdentData);
        assert_eq!(
            parse_category("x-oem-foo"),
            DataCategory::Custom("x-oem-foo".into())
        );
    }

    #[test]
    fn parses_flash_arguments() {
        let cli = Cli::try_parse_from([
            "fft-sovd",
            "flash",
            "fw.bin",
            "-t",
            "ecu",
            "--upload-to",
            "apps/ota_manager",
            "--updates-on",
            "apps/ota_manager",
            "--automated",
        ])
        .unwrap();
        let Command::Flash(f) = cli.command else {
            panic!("not a flash command")
        };
        assert_eq!(f.upload_to.0, EntityRef::app("ota_manager"));
        assert!(f.automated);
        assert_eq!(f.category, "updates");
    }

    #[test]
    fn component_arg_accepts_bare_ids_and_paths() {
        let c: ComponentArg = "bcm".parse().unwrap();
        assert_eq!(c.0, EntityRef::component("bcm"));
        let c: ComponentArg = "apps/x".parse().unwrap();
        assert_eq!(c.0, EntityRef::app("x"));
        assert!("".parse::<ComponentArg>().is_err());
    }

    #[test]
    fn cli_definition_is_valid() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }
}
