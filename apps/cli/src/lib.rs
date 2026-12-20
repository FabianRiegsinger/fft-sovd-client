//! `fft-sovd`: the command line edition of the FFT SOVD client.
//!
//! Every command goes through the same `sovd-client` crate as the desktop
//! app, so both behave the same against a server. Output is a plain table by
//! default and JSON with `--json`, for scripts and CI.

use std::io::Write;
use std::time::{Duration, Instant};

use fft_core::activity::ActivityLog;
use fft_core::settings::Settings;
use serde::Serialize;
use sovd_client::{EntityRef, SovdClient};
use tokio_util::sync::CancellationToken;

mod args;
mod batch;
mod blocks;
mod bulk;
mod config;
mod diff;
mod docs;
mod error;
mod flash;
mod log;
mod operations;
mod overview;
mod query;
mod table;
mod updates;
mod values;

use table::Table;

pub use args::*;
pub use error::{exit, CliError};
use query::{run_data, run_faults, run_snapshot, write_capabilities, write_entities};

/// The `tool` field of snapshots this CLI takes.
const TOOL: &str = concat!("fft-sovd ", env!("CARGO_PKG_VERSION"));

/// The entity in the setting `flash.{key}`.
fn setting_entity(text: &str, key: &str) -> Result<EntityRef, CliError> {
    text.trim()
        .parse()
        .map_err(|e| CliError::Usage(format!("setting flash.{key}: {e}")))
}

/// A token that Ctrl-C cancels, and the task waiting for it (abort it when
/// the run ends).
fn cancel_on_ctrl_c() -> (CancellationToken, tokio::task::JoinHandle<()>) {
    let cancel = CancellationToken::new();
    let on_ctrl_c = cancel.clone();
    let task = tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            on_ctrl_c.cancel();
        }
    });
    (cancel, task)
}

/// Builds the client: discovers the SOVD version unless `--no-discover`.
///
/// # Errors
/// Invalid URL, a keyring token that cannot be read, or the discovery
/// request failed.
pub async fn connect(conn: &Connection, settings: &Settings) -> Result<SovdClient, CliError> {
    let r = conn.resolve(settings);
    let mut tls_settings = settings.clone();
    for (flag, slot) in [
        (&conn.ca_cert, &mut tls_settings.connection.ca_cert),
        (&conn.client_cert, &mut tls_settings.connection.client_cert),
        (&conn.client_key, &mut tls_settings.connection.client_key),
    ] {
        if let Some(v) = flag {
            slot.clone_from(v);
        }
    }
    let tls = tls_settings.tls()?;
    let mut builder = SovdClient::builder().timeout(Duration::from_secs(r.timeout));
    if !tls.is_default() {
        builder = builder.http_client(tls.http_client()?);
    }
    if sovd_client::tls::token_in_clear(&r.url, r.token.is_some()) {
        eprintln!(
            "warning: the token is sent unencrypted over plain http to {}; use https where you can",
            r.url
        );
    }
    if let Some(t) = &r.token {
        builder = builder.bearer_token(fft_core::secrets::resolve(t)?);
    }
    Ok(if conn.no_discover {
        builder.base_url(&r.url).build()?
    } else {
        SovdClient::discover(&r.url, builder).await?
    })
}

/// Runs one command and writes its result to `out`.
///
/// # Errors
/// Server, transport or output errors.
pub async fn run(cli: &Cli, out: &mut impl Write) -> Result<(), CliError> {
    match &cli.command {
        Command::Config(cmd) => return config::run(cmd, cli.json, out),
        Command::Servers(cmd) => return config::servers(cmd, cli.json, out),
        Command::Log(cmd) => return log::run(cli, cmd, out).await,
        Command::Completions { shell } => return docs::completions(*shell, out),
        Command::Flash(args) if args.dry_run => {
            return flash::dry_run(cli, args, &cli.settings()?, out).await;
        }
        Command::Batch(args) if args.dry_run => {
            return batch::dry_run(args, &cli.settings()?, cli.json, out);
        }
        Command::FlashBlocks(args) if args.dry_run => {
            return blocks::dry_run(args, &cli.settings()?, cli.json, out);
        }
        Command::Diff(args) if args.after.is_some() => {
            return diff::run(None, args, cli.json, out).await;
        }
        Command::Man { dir } => return docs::man(dir.as_deref(), out),
        _ => {}
    }
    let settings = cli.settings()?;
    let log = cli.activity_log(&settings);
    let (action, target) = cli.command.describe();
    log.log(
        "usage",
        &format!(
            "{action}{}{target} on {}",
            if target.is_empty() { "" } else { " " },
            cli.conn.resolve(&settings).url
        ),
    );
    let started = Instant::now();
    let result = run_command(cli, &settings, &log, out).await;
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
    /// The settings file, unless `--no-config`, as they apply on the
    /// `--server` if one is named. A broken file is reported on stderr and
    /// the defaults are used.
    ///
    /// # Errors
    /// `--server` names no saved server.
    pub fn settings(&self) -> Result<Settings, CliError> {
        let base = if self.no_config {
            Settings::default()
        } else {
            Settings::load().unwrap_or_else(|e| {
                eprintln!("warning: {e}; using default settings");
                Settings::default()
            })
        };
        match self.conn.server.as_deref().map(str::trim) {
            Some(name) if !name.is_empty() => Ok(base.for_server(name)?),
            _ => Ok(base),
        }
    }

    /// The log `--log-file` (or the `logging.cli` setting) asks for, or a
    /// disabled one. A log that cannot be opened is reported on stderr and
    /// does not stop the command.
    #[must_use]
    pub fn activity_log(&self, settings: &Settings) -> ActivityLog {
        let logging = &settings.logging;
        let path = match &self.log_file {
            Some(p) if !p.as_os_str().is_empty() => Some(p.clone()),
            None if !logging.cli => return ActivityLog::disabled(),
            _ => logging.file(),
        };
        let Some(path) = path else {
            return ActivityLog::disabled();
        };
        ActivityLog::open(&path, "cli").map_or_else(
            |e| {
                eprintln!("warning: cannot write log file {}: {e}", path.display());
                ActivityLog::disabled()
            },
            |l| l.with_details(logging.details),
        )
    }
}

impl Command {
    /// Command name and its main argument, for the log.
    #[must_use]
    pub fn describe(&self) -> (&'static str, String) {
        let path = EntityRef::to_string;
        match self {
            Self::Info => ("info", String::new()),
            Self::Overview => ("overview", String::new()),
            Self::List { kind, .. } => ("list", format!("{kind:?}").to_lowercase()),
            Self::Entity { entity } => ("entity", path(&entity.0)),
            Self::Children { entity, .. } => ("children", path(&entity.0)),
            Self::SwVersion { entity } => ("sw-version", path(&entity.0)),
            Self::Data(DataCmd::List { entity, .. }) => ("data list", path(&entity.0)),
            Self::Data(DataCmd::Values { entity, .. }) => ("data values", path(&entity.0)),
            Self::Data(DataCmd::Read { entity, id, .. }) => {
                ("data read", format!("{} {id}", path(&entity.0)))
            }
            Self::Faults(FaultsCmd::List { entity, .. }) => ("faults list", path(&entity.0)),
            Self::Faults(FaultsCmd::Get { entity, code }) => {
                ("faults get", format!("{} {code}", path(&entity.0)))
            }
            Self::Faults(FaultsCmd::Clear { entity, codes, .. }) => (
                "faults clear",
                format!("{} {}", path(&entity.0), codes.join(" "))
                    .trim_end()
                    .to_owned(),
            ),
            Self::Flash(f) => ("flash", format!("{} -> {}", f.package.display(), f.target)),
            Self::Config(_) => ("config", String::new()),
            Self::Servers(_) => ("servers", String::new()),
            Self::Log(_) => ("log", String::new()),
            Self::Completions { .. } => ("completions", String::new()),
            Self::Man { .. } => ("man", String::new()),
            Self::Diff(d) => ("diff", d.before.display().to_string()),
            Self::Batch(b) => ("batch", b.plan.display().to_string()),
            Self::FlashBlocks(b) => (
                "flash-blocks",
                format!("{} -> {}", b.source.display(), b.target),
            ),
            Self::Snapshot { entity, .. } => ("snapshot", path(&entity.0)),
            Self::Operations(o) => match o {
                OperationsCmd::List { entity } => ("operations list", path(&entity.0)),
                OperationsCmd::Show { entity, id } => {
                    ("operations show", format!("{} {id}", path(&entity.0)))
                }
                OperationsCmd::Run { entity, id, .. } => {
                    ("operations run", format!("{} {id}", path(&entity.0)))
                }
                OperationsCmd::Status {
                    entity,
                    id,
                    execution,
                } => (
                    "operations status",
                    format!("{} {id} {execution}", path(&entity.0)),
                ),
                OperationsCmd::Stop {
                    entity,
                    id,
                    execution,
                } => (
                    "operations stop",
                    format!("{} {id} {execution}", path(&entity.0)),
                ),
            },
            Self::BulkData(b) => match b {
                BulkCmd::Categories { .. } => ("bulk-data categories", String::new()),
                BulkCmd::List { category, .. } => {
                    ("bulk-data list", category.clone().unwrap_or_default())
                }
                BulkCmd::Download { category, id, .. } => {
                    ("bulk-data download", format!("{category}/{id}"))
                }
                BulkCmd::Upload { file, .. } => ("bulk-data upload", file.display().to_string()),
                BulkCmd::Delete {
                    category, ids, all, ..
                } => (
                    "bulk-data delete",
                    if *all {
                        format!("{category} --all")
                    } else {
                        format!("{category} {}", ids.join(" "))
                    },
                ),
            },
            Self::Updates(u) => match u {
                UpdatesCmd::List { .. } => ("updates list", String::new()),
                UpdatesCmd::Show { id, .. } => ("updates show", id.clone()),
                UpdatesCmd::Delete { ids, .. } => ("updates delete", ids.join(" ")),
                UpdatesCmd::Prune { .. } => ("updates prune", String::new()),
            },
        }
    }
}

async fn run_command(
    cli: &Cli,
    settings: &Settings,
    log: &ActivityLog,
    out: &mut impl Write,
) -> Result<(), CliError> {
    let client = connect(&cli.conn, settings).await?;
    let json = cli.json;
    match &cli.command {
        Command::Overview => overview::run(&client, json, out).await?,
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
                    &serde_json::json!({ "entity": entity.0.to_string(), "swVersion": v }),
                );
            }
            writeln!(out, "{}", v.as_deref().unwrap_or("unknown"))?;
        }
        Command::Data(cmd) => run_data(&client, cmd, json, out).await?,
        Command::Faults(cmd) => run_faults(&client, cmd, json, out).await?,
        Command::Flash(args) => {
            flash::run(&client, args, settings, json, cli.verbose, log, out).await?;
        }
        Command::Batch(args) => {
            batch::run(&client, args, settings, json, cli.verbose, log, out).await?;
        }
        Command::FlashBlocks(args) => {
            blocks::run(&client, args, settings, json, cli.verbose, log, out).await?;
        }
        Command::Config(_)
        | Command::Servers(_)
        | Command::Log(_)
        | Command::Completions { .. }
        | Command::Man { .. } => unreachable!("`run` handles these without a server"),
        Command::Diff(args) => diff::run(Some(&client), args, json, out).await?,
        Command::Snapshot { entity, output } => {
            run_snapshot(&client, &entity.0, output.as_deref(), json, out).await?;
        }
        Command::Updates(cmd) => updates::run(&client, cmd, settings, json, out).await?,
        Command::BulkData(cmd) => bulk::run(&client, cmd, settings, json, out).await?,
        Command::Operations(cmd) => operations::run(&client, cmd, json, out).await?,
    }
    Ok(())
}

pub(crate) fn emit_json(out: &mut impl Write, value: &impl Serialize) -> Result<(), CliError> {
    serde_json::to_writer_pretty(&mut *out, value)?;
    writeln!(out)?;
    Ok(())
}

/// One compact line, for streams of events or rounds.
fn emit_json_line(out: &mut impl Write, value: &impl Serialize) -> Result<(), CliError> {
    serde_json::to_writer(&mut *out, value)?;
    writeln!(out)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::parse_category;
    use clap::Parser;
    use sovd_client::models::DataCategory;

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
        assert_eq!(f.upload_to.unwrap().0, EntityRef::app("ota_manager"));
        assert!(f.automated);
        assert!(f.category.is_none());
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
    fn flags_win_over_settings_and_settings_over_defaults() {
        let mut settings = Settings::default();
        settings.connection.url = "http://saved:7690/sovd".into();
        settings.connection.timeout_secs = 7;
        settings.flash.mode = sovd_client::flash::FlashMode::Automated;
        settings.flash.upload_to = "apps/ota".into();

        let cli = Cli::try_parse_from(["fft-sovd", "flash", "fw.bin", "-t", "bcm"]).unwrap();
        let r = cli.conn.resolve(&settings);
        assert_eq!(r.url, "http://saved:7690/sovd");
        assert_eq!(r.timeout, 7);
        let Command::Flash(f) = &cli.command else {
            panic!()
        };
        let plan = f.plan(&settings).unwrap();
        assert_eq!(plan.upload_to, EntityRef::app("ota"));
        assert_eq!(plan.mode, sovd_client::flash::FlashMode::Automated);
        assert_eq!(plan.category, "updates");

        let cli = Cli::try_parse_from([
            "fft-sovd",
            "-u",
            "http://flag/sovd",
            "--timeout",
            "3",
            "flash",
            "fw.bin",
            "-t",
            "bcm",
            "--upload-to",
            "apps/x",
            "--stepwise",
        ])
        .unwrap();
        let r = cli.conn.resolve(&settings);
        assert_eq!((r.url.as_str(), r.timeout), ("http://flag/sovd", 3));
        let Command::Flash(f) = &cli.command else {
            panic!()
        };
        let plan = f.plan(&settings).unwrap();
        assert_eq!(plan.upload_to, EntityRef::app("x"));
        assert_eq!(plan.mode, sovd_client::flash::FlashMode::Stepwise);

        let r = cli.conn.resolve(&Settings::default());
        assert_eq!(r.url, "http://flag/sovd");
        let none = Cli::try_parse_from(["fft-sovd", "info"]).unwrap();
        // The built-in default when neither flag nor settings give a URL.
        let mut empty = Settings::default();
        empty.connection.url.clear();
        assert_eq!(none.conn.resolve(&empty).url, DEFAULT_URL);
    }

    #[test]
    fn cli_definition_is_valid() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }
}
