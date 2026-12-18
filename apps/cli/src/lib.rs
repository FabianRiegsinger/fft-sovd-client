//! `fft-sovd`: the command line edition of the FFT SOVD client.
//!
//! Every command goes through the same `sovd-client` crate as the desktop
//! app, so both behave the same against a server. Output is a plain table by
//! default and JSON with `--json`, for scripts and CI.

use std::io::Write;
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

/// Command line SOVD (ISO 17978) client.
#[derive(Debug, Parser)]
#[command(name = "fft-sovd", version, about, long_about = None)]
pub struct Cli {
    #[command(flatten)]
    pub conn: Connection,

    /// Print JSON instead of tables.
    #[arg(long, global = true)]
    pub json: bool,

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
    /// Show the SOVD versions and resource collections the server offers.
    Info,
    /// List the entities of one kind.
    List {
        #[arg(value_enum)]
        kind: Kind,
        /// Only entities with this tag (components only, repeatable).
        #[arg(long)]
        tag: Vec<String>,
    },
    /// Show what one entity offers. ENTITY is kind/id[/sub...], e.g.
    /// components/hpc or components/hpc/ecu1.
    Entity { entity: EntityArg },
    /// List direct children: subcomponents, hosted apps or contained entities.
    Children {
        entity: EntityArg,
        #[arg(value_enum, default_value_t = Relation::Subcomponents)]
        relation: Relation,
    },
    /// Read data resources.
    #[command(subcommand)]
    Data(DataCmd),
    /// Read faults (DTCs).
    #[command(subcommand)]
    Faults(FaultsCmd),
    /// Flash a package: upload, register, prepare and execute an update.
    /// Ctrl-C stops waiting; the server may still finish the update.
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
    /// Update id. Defaults to the file name.
    #[arg(long)]
    pub id: Option<String>,
    /// Update display name. Defaults to the id.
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
}

#[derive(Debug, Subcommand)]
pub enum DataCmd {
    /// List the data resources of an entity.
    List {
        entity: EntityArg,
        /// identData, currentData, storedData, sysInfo or x-... (repeatable).
        #[arg(long)]
        category: Vec<String>,
        #[arg(long)]
        group: Vec<String>,
        #[arg(long)]
        tag: Vec<String>,
    },
    /// Read the current value of one data resource.
    Read {
        entity: EntityArg,
        id: String,
        /// Include the value's JSON schema.
        #[arg(long)]
        schema: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum FaultsCmd {
    /// List the faults of an entity.
    List {
        entity: EntityArg,
        /// Only faults at this severity or more severe.
        #[arg(long)]
        severity: Option<u32>,
        #[arg(long)]
        scope: Option<String>,
        #[arg(long)]
        tag: Vec<String>,
        /// Status filter as key=value, e.g. state=active (repeatable).
        #[arg(long, value_parser = parse_key_value)]
        status: Vec<(String, String)>,
    },
    /// Show one fault with its environment data.
    Get { entity: EntityArg, code: String },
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
                let vendor = v
                    .vendor_info
                    .as_ref()
                    .map(|i| {
                        [i.name.as_deref(), i.version.as_deref()]
                            .into_iter()
                            .flatten()
                            .collect::<Vec<_>>()
                            .join(" ")
                    })
                    .unwrap_or_default();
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
        Command::Data(cmd) => run_data(&client, cmd, json, out).await?,
        Command::Faults(cmd) => run_faults(&client, cmd, json, out).await?,
        Command::Flash(args) => flash::run(&client, args, json, out).await?,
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
                    f.severity.map(|s| s.to_string()).unwrap_or_default(),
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
    fn cli_definition_is_valid() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }
}
