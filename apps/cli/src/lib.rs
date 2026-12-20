//! `fft-sovd`: the command line edition of the FFT SOVD client.
//!
//! Every command goes through the same `sovd-client` crate as the desktop
//! app, so both behave the same against a server. Output is a plain table by
//! default and JSON with `--json`, for scripts and CI.

use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;

use fft_core::activity::ActivityLog;
use fft_core::settings::Settings;
use std::str::FromStr;
use std::time::Duration;

use clap::{Args, Parser, Subcommand, ValueEnum};
use serde::Serialize;
use sovd_client::models::DataCategory;
use sovd_client::{DataQuery, EntityKind, EntityRef, FaultQuery, SovdClient};

mod batch;
mod blocks;
mod bulk;
mod config;
mod diff;
mod docs;
mod flash;
mod log;
mod operations;
mod overview;
mod table;
mod updates;
mod values;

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
  FFT_SOVD_NO_KEYRING=1  keep tokens in settings.json instead of the macOS
                     Keychain / Linux keyring / Windows Credential Manager

Log file: --log-file without a path appends to the desktop app's activity log
(macOS ~/Library/Logs/dev.fft.sovd-client/fft-sovd-client.log, Linux
~/.local/share/dev.fft.sovd-client/logs/fft-sovd-client.log, Windows
%LOCALAPPDATA%\\dev.fft.sovd-client\\logs\\fft-sovd-client.log). Read it with
`fft-sovd log show` (add --follow to watch a flash the app is running).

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

    /// Ignore the settings file; use only flags, environment and built-in defaults.
    #[arg(long, global = true)]
    pub no_config: bool,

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
    /// Default: connection.url from the settings, else `http://localhost:7690/sovd`.
    #[arg(long, short = 'u', env = "FFT_SOVD_URL", global = true)]
    pub url: Option<String>,

    /// Treat --url as the versioned base URI (e.g. .../sovd/v1) and skip
    /// version discovery.
    #[arg(long, global = true)]
    pub no_discover: bool,

    /// Bearer token sent with every request. [default: connection.token from the settings]
    #[arg(long, env = "FFT_SOVD_TOKEN", hide_env_values = true, global = true)]
    pub token: Option<String>,

    /// Use a saved server (`fft-sovd servers list`): its URL, token and flash
    /// targets become the defaults. --url, --token and flash flags still win.
    #[arg(
        long,
        short = 's',
        env = "FFT_SOVD_SERVER",
        global = true,
        value_name = "NAME"
    )]
    pub server: Option<String>,

    /// Request timeout in seconds. [default: connection.timeoutSecs from the settings, else 30]
    #[arg(long, global = true)]
    pub timeout: Option<u64>,

    /// PEM file with CA certificates to trust (private PKI). [default: connection.caCert]
    #[arg(long, env = "FFT_SOVD_CA_CERT", global = true, value_name = "PEM")]
    pub ca_cert: Option<String>,

    /// PEM client certificate for mutual TLS; may also hold the key. [default: connection.clientCert]
    #[arg(long, env = "FFT_SOVD_CLIENT_CERT", global = true, value_name = "PEM")]
    pub client_cert: Option<String>,

    /// PEM private key for --client-cert. [default: connection.clientKey]
    #[arg(long, env = "FFT_SOVD_CLIENT_KEY", global = true, value_name = "PEM")]
    pub client_key: Option<String>,
}

/// Connection values after applying the settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    pub url: String,
    pub token: Option<String>,
    pub timeout: u64,
}

impl Connection {
    /// Flags and environment win over the settings file.
    #[must_use]
    pub fn resolve(&self, settings: &Settings) -> Resolved {
        let c = &settings.connection;
        Resolved {
            url: self
                .url
                .clone()
                .or_else(|| (!c.url.is_empty()).then(|| c.url.clone()))
                .unwrap_or_else(|| DEFAULT_URL.to_owned()),
            token: self
                .token
                .clone()
                .or_else(|| c.token.clone().filter(|t| !t.is_empty())),
            timeout: self.timeout.unwrap_or(c.timeout_secs).max(1),
        }
    }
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
    /// Every component with its software version and fault count.
    #[command(
        visible_alias = "status",
        long_about = "One table for the whole vehicle: every component with its installed \
software (sw.version) and how many faults it stores, read in parallel. This is the desktop \
app's component list. Use it before and after flashing, or to spot ECUs with faults. \
With --json: [{id, name, swVersion, faults}]; faults is null when a component has no \
faults resource, swVersion null when it reports none.",
        after_help = "Examples:\n  fft-sovd overview\n  fft-sovd status --json"
    )]
    Overview,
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
    /// Save everything about one entity (offers, software version, all data
    /// values, all faults) as one JSON document.
    #[command(
        long_about = "Save everything about one entity as one JSON document: what it offers, its \
software version, every data value (a value that cannot be read is recorded with its \
error) and every fault. The desktop app's Export button writes the same format. Use it to \
attach an ECU's state to a report, or to compare before and after flashing.",
        after_help = "Examples:\n  fft-sovd snapshot components/bcm > bcm.json\n  fft-sovd snapshot bcm -o reports/\n  fft-sovd snapshot bcm | jq '.data[] | {id, value}'"
    )]
    Snapshot {
        /// Component id (bcm) or entity path (components/bcm).
        entity: ComponentArg,
        /// Write to this file, or into this directory as <id>-<time>.json.
        #[arg(long, short = 'o')]
        output: Option<PathBuf>,
    },
    /// Flash several packages in one run, from a plan file.
    #[command(
        long_about = "Flash several packages one after the other, as a JSON plan file \
describes. Each step runs like `fft-sovd flash` (upload, register, prepare, execute) and \
reads the target's sw.version before and after; with expectVersion the step fails \
unless the ECU then reports that version. After a failed step the rest are skipped, \
unless the plan sets \"continueOnError\" or you pass --continue-on-error. Package \
paths are relative to the plan file; uploadTo, updatesOn, category, mode, pollMs and \
phaseTimeoutSecs can be set per step, in \"defaults\", or come from the settings \
(and --server). --dry-run checks the plan and packages and prints what would run. \
With --json every event is one JSON line. Exit code 1 unless every step completed. \
The desktop app's Batch card runs the same plans.

Plan:
  {
    \"name\": \"Body ECUs to 4.3\",
    \"continueOnError\": false,
    \"defaults\": { \"uploadTo\": \"apps/update-example\", \"mode\": \"stepwise\" },
    \"steps\": [
      { \"package\": \"bcm-4.3.0.bin\", \"target\": \"bcm\", \"expectVersion\": \"4.3.0\" },
      { \"package\": \"tcu-2.1.0.bin\", \"target\": \"tcu\" }
    ]
  }",
        after_help = "Examples:\n  fft-sovd batch release-4.3.json --dry-run\n  fft-sovd batch release-4.3.json\n  fft-sovd --server bench batch release-4.3.json --continue-on-error --log-file"
    )]
    Batch(BatchArgs),
    /// Flash one ECU from a folder or .tar.gz of hex files, one file per block.
    #[command(
        name = "flash-blocks",
        visible_alias = "blocks",
        long_about = "Flash one ECU from a folder or a .tar.gz / .tgz / .tar archive that holds \
one hex file per flash block. The block of each file is the hex id in its name. Archives \
are unpacked into a temporary folder (absolute paths, `..` and links are refused) that is \
removed afterwards; sub-folders, hidden files and macOS `._` files are skipped. The \
mapping is printed first, in block order, and nothing is flashed if a hex file has no \
block id, two files claim the same block, or a block of --expect-blocks is missing. Each \
block is then flashed like `fft-sovd flash` (upload, register, prepare, execute), one after \
the other, as a batch; the update on the server is named `<target> block 0x1A (<file>)`. \
Use --dry-run to check the mapping without a server.

How the block id is found (without --pattern):
  - a name part written 0x1A, block1A or blk1A wins: BCM_0x1A_app.hex -> 0x1A
  - otherwise the one part of 2-8 hex digits: BCM_1A.hex -> 0x1A
    (parts every file shares, such as a date or part number, are ignored, and
    parts with a digit beat words like CAFE)
  - anything else is reported as not recognized
--pattern (setting flash.blockPattern) is a regex on the file name; its `block` group, \
or first group, is the hex id. flash.blockTarget sets where each block goes: `{target}` \
(default) is the ECU from --target, `{block}` the id, e.g. `{target}-{block}`.",
        after_help = "Examples:\n  fft-sovd flash-blocks ./release-4.3/ -t bcm --dry-run\n  fft-sovd flash-blocks bcm-4.3.tar.gz -t bcm --expect-blocks 01,02,03,04,05\n  fft-sovd flash-blocks fw.tgz -t bcm --pattern '_B(?P<block>[0-9A-F]{2})_'\n  fft-sovd flash-blocks fw.tgz -t bcm --upload-to apps/ota_manager --updates-on apps/ota_manager --log-file"
    )]
    FlashBlocks(BlocksArgs),
    /// Compare two snapshots, or a saved snapshot with the entity now.
    #[command(
        long_about = "Show what changed between two snapshots (from `fft-sovd snapshot` or the \
desktop app's Export button): software version, data values, faults (new, cleared or \
changed) and offered collections. With only BEFORE, the entity it names is read from \
the server now, so `snapshot` before flashing and `diff` after it shows what the flash \
changed. The desktop app's Compare button does the same. Lines start with + (new), \
- (gone) or ~ (changed). --exit-code exits 1 when anything differs, for scripts.",
        after_help = "Examples:\n  fft-sovd snapshot bcm -o before.json\n  fft-sovd flash fw.bin -t bcm --upload-to apps/update-example\n  fft-sovd diff before.json\n\n  fft-sovd diff monday.json friday.json --json\n  fft-sovd diff golden.json --entity components/tcu --exit-code"
    )]
    Diff(DiffArgs),
    /// Read data resources: list them or read one value.
    #[command(subcommand)]
    Data(DataCmd),
    /// Read faults (diagnostic trouble codes).
    #[command(subcommand)]
    Faults(FaultsCmd),
    /// List, inspect and delete the updates registered on the server.
    #[command(subcommand)]
    #[command(
        long_about = "List, inspect and delete the update packages registered on the server \
(the updates collection that `flash` registers into). Each flash run registers a new \
update, so finished ones pile up; `updates prune` deletes every completed or failed one. \
The desktop app's Flash panel shows the same list. --on picks the entity that holds the \
collection; default: the flash.updatesOn setting, else vehicle level.",
        after_help = "Examples:\n  fft-sovd updates list\n  fft-sovd updates show fw.bin-1797639606450\n  fft-sovd updates prune\n  fft-sovd updates list --on apps/ota_manager --json"
    )]
    Updates(UpdatesCmd),
    /// List, download, upload and delete the files an entity stores.
    #[command(subcommand, name = "bulk-data", visible_alias = "files")]
    #[command(
        long_about = "Bulk data are the files an entity stores, grouped into categories: \
the packages `flash` uploads (category updates), logs, calibration sets. `flash` never \
removes its uploads, so they pile up like updates do; `bulk-data delete` cleans them \
up. --on picks the entity; default: the flash.uploadTo setting, else \
apps/update-example, i.e. where `flash` uploads. The desktop app's Files card shows \
the same.",
        after_help = "Examples:\n  fft-sovd bulk-data list\n  fft-sovd bulk-data list updates --on apps/ota_manager --json\n  fft-sovd bulk-data download updates fw.bin -o /tmp/\n  fft-sovd bulk-data upload calib.bin --category calibration\n  fft-sovd bulk-data delete updates fw.bin\n  fft-sovd bulk-data delete updates --all"
    )]
    BulkData(BulkCmd),
    /// List and run operations (routines such as a self test or an ECU reset).
    #[command(subcommand)]
    #[command(
        long_about = "Operations are routines an entity runs on request, such as a self test, \
an ECU reset or a calibration. `run` starts one and, for an asynchronous operation, polls \
it until it completes or fails (Ctrl-C stops it on the server). Parameters go in as \
--param key=value (JSON values like true or 3 are typed) or --params '{...}'. The desktop \
app's Operations section does the same. Exit code 1 when the operation fails.",
        after_help = "Examples:\n  fft-sovd operations list components/bcm\n  fft-sovd operations run components/bcm selfTest\n  fft-sovd operations run components/bcm ecuReset --param resetType=hard\n  fft-sovd operations run components/bcm selfTest --no-wait --json\n  fft-sovd operations status components/bcm selfTest exec-1"
    )]
    Operations(OperationsCmd),
    /// Save servers by name and use them with --server NAME.
    #[command(subcommand)]
    #[command(
        long_about = "Saved servers: a name for a server's URL, plus its own token and flash \
targets if it needs them (the OpenSOVD gateway takes uploads on apps/ota_manager, the \
local test server on apps/update-example). Use one with --server NAME (or \
FFT_SOVD_SERVER) on any command. The desktop app lists the same servers on its connect \
screen and in Settings.",
        after_help = "Examples:\n  fft-sovd servers add bench http://10.0.0.5:7690/sovd --token $TOKEN\n  fft-sovd servers add gateway http://127.0.0.1:7690/sovd --upload-to apps/ota_manager --updates-on apps/ota_manager\n  fft-sovd servers list\n  fft-sovd --server bench overview\n  fft-sovd servers remove bench"
    )]
    Servers(ServersCmd),
    /// Show or change the settings shared with the desktop app.
    #[command(subcommand)]
    #[command(
        long_about = "Show or change the settings shared with the desktop app (its Settings \
window, Cmd+, on macOS, Ctrl+, elsewhere). The CLI uses them as defaults: \
connection.url, connection.token and connection.timeoutSecs for every command; \
flash.uploadTo, flash.category, flash.updatesOn, flash.mode, flash.pollMs, \
flash.phaseTimeoutSecs and flash.checkVersion for flash; logging.cli (log every run) \
and logging.path / logging.details for the activity log. Flags and environment \
variables always win; --no-config ignores the file. FFT_SOVD_CONFIG points at \
another settings file.",
        after_help = "Examples:\n  fft-sovd config show\n  fft-sovd config set connection.url http://10.0.0.5:7690/sovd\n  fft-sovd config set flash.mode automated\n  fft-sovd config get flash.uploadTo"
    )]
    Config(ConfigCmd),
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
    /// Read the activity log that profiles flashing and usage.
    #[command(subcommand)]
    #[command(
        long_about = "Read the activity log: one line per connection, command and request, \
every flash step with its verbose details, and a profile of each flash run (how long \
each stage took). The desktop app and the CLI write the same file, marked app or cli, \
so this shows both; it is what the app's Activity panel shows. The file is --log-file \
PATH if given, else logging.path from the settings, else the default location. The \
CLI only writes it with --log-file or the logging.cli setting.",
        after_help = "Examples:\n  fft-sovd log path\n  fft-sovd log show -n 100\n  fft-sovd log show --category profile\n  fft-sovd log show --source cli --grep bcm\n  fft-sovd log show --follow\n  fft-sovd log show --json | jq -r 'select(.category==\"profile\") | .text'"
    )]
    Log(LogCmd),
    /// Print a shell completion script (bash, zsh, fish, powershell, elvish).
    #[command(
        long_about = "Print a completion script, so the shell completes commands, options and \
values such as --category or --mode. The .deb packages install them already; for the \
tarball, add one of the lines below to your shell setup.",
        after_help = "Examples:\n  \
# bash (~/.bashrc)\n  source <(fft-sovd completions bash)\n\n  \
# zsh: into a directory on $fpath\n  fft-sovd completions zsh > ~/.zfunc/_fft-sovd\n\n  \
# fish\n  fft-sovd completions fish > ~/.config/fish/completions/fft-sovd.fish\n\n  \
# PowerShell ($PROFILE)\n  fft-sovd completions powershell | Out-String | Invoke-Expression"
    )]
    Completions {
        #[arg(value_enum)]
        shell: clap_complete::Shell,
    },
    /// Print the manual page, or write one page per command into a directory.
    #[command(
        long_about = "Print the fft-sovd(1) manual page in roff, or with --dir write one page \
per command (fft-sovd-flash.1, fft-sovd-log-show.1, ...). The .deb packages install \
them, so `man fft-sovd` works after installing.",
        after_help = "Examples:\n  fft-sovd man | man -l -\n  fft-sovd man --dir ~/.local/share/man/man1"
    )]
    Man {
        /// Write every page into this directory instead of printing the main page.
        #[arg(long, short = 'd')]
        dir: Option<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
pub enum LogCmd {
    /// Print where the log file is.
    Path,
    /// Print the last log entries, optionally filtered, and keep following.
    #[command(visible_alias = "tail")]
    Show(LogShow),
}

#[derive(Debug, Args)]
pub struct LogShow {
    /// How many entries to print (after filtering).
    #[arg(long, short = 'n', default_value_t = 50)]
    pub lines: usize,
    /// Only entries written by the app or by the CLI (repeatable).
    #[arg(long, value_enum)]
    pub source: Vec<LogSource>,
    /// Only these kinds of entries (repeatable): usage = commands and
    /// connections, flash = flash steps, detail = verbose flash lines,
    /// profile = time per stage of each flash run.
    #[arg(long, short = 'c', value_enum)]
    pub category: Vec<LogCategory>,
    /// Only entries whose text contains this (case-insensitive).
    #[arg(long, short = 'g')]
    pub grep: Option<String>,
    /// Keep printing new entries as they are written, until Ctrl-C.
    #[arg(long, short = 'f')]
    pub follow: bool,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum LogSource {
    App,
    Cli,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum LogCategory {
    Usage,
    Flash,
    Detail,
    Profile,
}

#[derive(Debug, Args)]
#[allow(clippy::struct_excessive_bools, reason = "command-line switches")]
pub struct FlashArgs {
    /// The package file.
    pub package: std::path::PathBuf,
    /// The component the package is flashed to, e.g. ecu1.
    #[arg(long, short = 't')]
    pub target: String,
    /// Entity whose bulk-data store receives the file, e.g. apps/update-example.
    /// [default: flash.uploadTo from the settings, else apps/update-example]
    #[arg(long)]
    pub upload_to: Option<EntityArg>,
    /// Bulk-data category to upload into. [default: flash.category, else updates]
    #[arg(long)]
    pub category: Option<String>,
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
    #[arg(long, conflicts_with = "stepwise")]
    pub automated: bool,
    /// Prepare, then execute, even if the settings choose automated.
    #[arg(long)]
    pub stepwise: bool,
    /// Time between status polls, in milliseconds. [default: flash.pollMs, else 1000]
    #[arg(long)]
    pub poll_ms: Option<u64>,
    /// Give up on a phase after this many seconds. [default: flash.phaseTimeoutSecs, else 1800; 0 = never]
    #[arg(long)]
    pub phase_timeout: Option<u64>,
    /// Keep retrying failed status requests for this many seconds before
    /// reporting lost contact. [default: flash.lostContactSecs, else 120]
    #[arg(long)]
    pub lost_contact: Option<u64>,
    /// Leave the registered update and uploaded file on the server after a
    /// failed or cancelled flash. [default: flash.cleanup, else clean up]
    #[arg(long)]
    pub no_cleanup: bool,
    /// Do not read the target's sw.version before and after flashing.
    #[arg(long, conflicts_with_all = ["expect_version", "require_version_change"])]
    pub no_version_check: bool,
    /// Fail unless the target reports this sw.version after flashing.
    #[arg(long)]
    pub expect_version: Option<String>,
    /// Fail when the target's sw.version is the same after flashing.
    /// [default: flash.requireVersionChange, else off]
    #[arg(long)]
    pub require_version_change: bool,
    /// File whose text is sent as the manifest's `file_signature` (e.g. a
    /// vendor signature). Default: sha256:<hex> of the package.
    #[arg(long)]
    pub signature_file: Option<std::path::PathBuf>,
    /// Do not check .hex packages as Intel HEX before uploading.
    /// [default: flash.validateHex, else check]
    #[arg(long)]
    pub no_hex_check: bool,
}

#[derive(Debug, Subcommand)]
pub enum OperationsCmd {
    /// The operations an entity offers.
    List { entity: EntityArg },
    /// One operation's description, as the server sends it.
    Show {
        entity: EntityArg,
        /// Operation id, as listed by `operations list`.
        id: String,
    },
    /// Run an operation and wait for its result.
    Run {
        entity: EntityArg,
        /// Operation id, as listed by `operations list`.
        id: String,
        /// Input parameter as key=value (repeatable).
        #[arg(long = "param", value_parser = parse_key_value)]
        params: Vec<(String, String)>,
        /// Input parameters as one JSON object.
        #[arg(long = "params", value_name = "JSON", conflicts_with = "params")]
        params_json: Option<String>,
        /// Return as soon as an asynchronous run started (prints its execution id).
        #[arg(long)]
        no_wait: bool,
        /// Poll interval in milliseconds for asynchronous runs.
        #[arg(long, default_value_t = 500)]
        poll_ms: u64,
    },
    /// Status and result of one execution.
    Status {
        entity: EntityArg,
        id: String,
        /// Execution id, as `run --no-wait` printed it.
        execution: String,
    },
    /// Stop a running execution.
    Stop {
        entity: EntityArg,
        id: String,
        execution: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum UpdatesCmd {
    /// Every registered update with its name, size and status.
    List {
        /// Entity holding the updates collection, e.g. `apps/ota_manager`.
        #[arg(long)]
        on: Option<EntityArg>,
    },
    /// One update: its manifest details and current status.
    Show {
        id: String,
        #[arg(long)]
        on: Option<EntityArg>,
    },
    /// Delete updates by id.
    #[command(visible_alias = "rm")]
    Delete {
        #[arg(required = true)]
        ids: Vec<String>,
        #[arg(long)]
        on: Option<EntityArg>,
    },
    /// Delete every completed or failed update.
    Prune {
        #[arg(long)]
        on: Option<EntityArg>,
    },
}

#[derive(Debug, Args)]
#[allow(clippy::struct_excessive_bools, reason = "command-line switches")]
pub struct BlocksArgs {
    /// A folder of hex files, or a .tar.gz / .tgz / .tar archive of them.
    pub source: PathBuf,
    /// The ECU (component id) to flash, e.g. bcm.
    #[arg(long, short = 't')]
    pub target: String,
    /// Regex on the file name; its `block` group (or first group) is the hex
    /// block id. [default: flash.blockPattern, else built-in detection]
    #[arg(long)]
    pub pattern: Option<String>,
    /// Blocks that must all be there, e.g. 01,02,1A. [default: flash.expectedBlocks]
    #[arg(long, value_delimiter = ',')]
    pub expect_blocks: Vec<String>,
    /// File extensions that hold a block. [default: flash.blockExtensions, else hex]
    #[arg(long, value_delimiter = ',')]
    pub ext: Vec<String>,
    /// Entity each block is flashed to; {target} and {block} are filled in.
    /// [default: flash.blockTarget, else {target}]
    #[arg(long)]
    pub block_target: Option<String>,
    /// Entity whose bulk-data store receives the files. [default: flash.uploadTo]
    #[arg(long)]
    pub upload_to: Option<String>,
    /// Entity that holds the updates collection. [default: flash.updatesOn]
    #[arg(long)]
    pub updates_on: Option<String>,
    /// Bulk-data category. [default: flash.category]
    #[arg(long)]
    pub category: Option<String>,
    /// Use one automated call per block instead of prepare + execute.
    #[arg(long, conflicts_with = "stepwise")]
    pub automated: bool,
    /// Prepare, then execute, even if the settings choose automated.
    #[arg(long)]
    pub stepwise: bool,
    /// Show the mapping and check it; flash nothing.
    #[arg(long)]
    pub dry_run: bool,
    /// Flash the remaining blocks after one fails.
    #[arg(long)]
    pub continue_on_error: bool,
    /// Do not read sw.version before and after each block.
    #[arg(long)]
    pub no_version_check: bool,
    /// Flash even when block ids were guessed from file names, without
    /// asking. Check the mapping with --dry-run first.
    #[arg(long, short = 'y')]
    pub yes: bool,
}

#[derive(Debug, Args)]
pub struct BatchArgs {
    /// The plan file (JSON).
    pub plan: PathBuf,
    /// Check the plan and packages and print the steps; flash nothing.
    #[arg(long)]
    pub dry_run: bool,
    /// Run the remaining steps after one fails.
    #[arg(long)]
    pub continue_on_error: bool,
    /// Do not read sw.version before and after each step (expectVersion is then not checked).
    #[arg(long)]
    pub no_version_check: bool,
}

#[derive(Debug, Args)]
pub struct DiffArgs {
    /// The earlier snapshot (JSON file).
    pub before: PathBuf,
    /// The later snapshot. Default: read the entity from the server now.
    pub after: Option<PathBuf>,
    /// Entity to read now instead of the one BEFORE names.
    #[arg(long, conflicts_with = "after")]
    pub entity: Option<EntityArg>,
    /// Exit with status 1 when the snapshots differ.
    #[arg(long)]
    pub exit_code: bool,
}

#[derive(Debug, Subcommand)]
pub enum BulkCmd {
    /// The categories the entity stores files in.
    Categories {
        /// Entity holding the files, e.g. apps/update-example.
        #[arg(long)]
        on: Option<EntityArg>,
    },
    /// Every file with its size, creation time and hash, in one category or all.
    #[command(visible_alias = "ls")]
    List {
        /// Only this category, e.g. updates. Default: every category.
        category: Option<String>,
        #[arg(long)]
        on: Option<EntityArg>,
    },
    /// Save one file. Without -o it goes to ./ID.
    Download {
        category: String,
        id: String,
        /// File to write, or a directory to write ID into.
        #[arg(long, short = 'o')]
        output: Option<PathBuf>,
        #[arg(long)]
        on: Option<EntityArg>,
    },
    /// Upload a file (the first step of `flash`, on its own).
    Upload {
        file: PathBuf,
        /// Category to upload into. [default: flash.category, else updates]
        #[arg(long, short = 'c')]
        category: Option<String>,
        /// Id to store it under. [default: the file name]
        #[arg(long)]
        id: Option<String>,
        #[arg(long)]
        on: Option<EntityArg>,
    },
    /// Delete files by id, or every file of a category with --all.
    #[command(visible_alias = "rm")]
    Delete {
        category: String,
        #[arg(required_unless_present = "all", conflicts_with = "all")]
        ids: Vec<String>,
        /// Delete every file in CATEGORY.
        #[arg(long)]
        all: bool,
        #[arg(long)]
        on: Option<EntityArg>,
    },
}

#[derive(Debug, Subcommand)]
pub enum ServersCmd {
    /// Every saved server (tokens are not shown).
    #[command(visible_alias = "ls")]
    List,
    /// Save a server, or replace the one with the same name.
    Add {
        name: String,
        /// Server root, e.g. `http://10.0.0.5:7690/sovd`.
        url: String,
        /// Bearer token for this server.
        #[arg(long)]
        token: Option<String>,
        /// Where flash uploads on this server, e.g. `apps/ota_manager`.
        #[arg(long)]
        upload_to: Option<EntityArg>,
        /// Entity holding the updates on this server; "" for vehicle level.
        #[arg(long)]
        updates_on: Option<String>,
        /// PEM file with CA certificates to trust for this server.
        #[arg(long)]
        ca_cert: Option<String>,
        /// PEM client certificate for mutual TLS on this server.
        #[arg(long)]
        client_cert: Option<String>,
        /// PEM private key of --client-cert.
        #[arg(long)]
        client_key: Option<String>,
    },
    /// Forget a saved server.
    #[command(visible_alias = "rm")]
    Remove { name: String },
}

#[derive(Debug, Subcommand)]
pub enum ConfigCmd {
    /// Print where the settings file is.
    Path,
    /// Print every setting with its value (JSON with --json).
    Show,
    /// Print one setting, e.g. connection.url.
    Get { key: String },
    /// Change one setting, e.g. `set flash.mode automated`. Values are JSON
    /// (true, 30, "text") or plain text.
    Set { key: String, value: String },
    /// Put every setting back to its default (saved servers are kept).
    Reset,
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
    /// Read every data value of an entity as one table; --watch repeats it.
    #[command(
        long_about = "Read every data value of an entity (or the ones that match --category, \
--group and --tag) and print them as one table: id, name, category and value. Values are \
read in parallel; one that fails shows its error instead of stopping the rest. --watch \
re-reads them every few seconds until Ctrl-C, like the Live switch in the desktop app's \
data table. With --json: one array per round (one line per round with --watch).",
        after_help = "Examples:\n  fft-sovd data values components/ecu\n  fft-sovd data values apps/engine_control --category currentData --watch\n  fft-sovd data values components/bcm --watch 5 --json"
    )]
    Values {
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
        /// Re-read every SECS seconds until Ctrl-C (default 2).
        #[arg(long, value_name = "SECS", num_args = 0..=1, default_missing_value = "2")]
        watch: Option<u64>,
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
    /// Clear (delete) faults: the given codes, or all of them with --all.
    #[command(
        long_about = "Clear faults on the ECU (SOVD DELETE faults): the given fault codes, \
or every fault with --all (optionally only those in --scope). Faults that are still \
present come back the next time the ECU detects them. The desktop app's Faults section has \
the same Clear buttons. Prints what was cleared; with --json {cleared: [...]}.",
        after_help = "Examples:\n  fft-sovd faults clear components/bcm B1001\n  fft-sovd faults clear components/bcm --all\n  fft-sovd faults clear components/bcm --all --scope body"
    )]
    Clear {
        entity: EntityArg,
        /// Fault codes to clear.
        #[arg(required_unless_present = "all", conflicts_with = "all")]
        codes: Vec<String>,
        /// Clear every fault of the entity.
        #[arg(long)]
        all: bool,
        /// With --all: only faults in this scope.
        #[arg(long, requires = "all")]
        scope: Option<String>,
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
    #[error(transparent)]
    Settings(#[from] fft_core::settings::SettingsError),
    #[error("{0}")]
    Usage(String),
    #[error("operation {0}")]
    Operation(String),
    #[error("upload: {0}")]
    Upload(#[from] sovd_client::updates::UploadError),
    #[error("{0}")]
    Failed(String),
    #[error("verification failed: {0}")]
    Verify(String),
    #[error("token: {0}")]
    Secret(#[from] fft_core::secrets::SecretError),
    #[error("{0}")]
    Cancelled(String),
    #[error("{0}")]
    StepsFailed(String),
}

/// Exit codes, so scripts can tell failures apart. Listed in `docs/cli.md`.
pub mod exit {
    /// Something else went wrong (output, diff found differences, ...).
    pub const OTHER: u8 = 1;
    /// Bad arguments, settings, plan or package files.
    pub const USAGE: u8 = 2;
    /// The server could not be reached or stopped answering.
    pub const CONNECTION: u8 = 3;
    /// The server answered with an error.
    pub const SERVER: u8 = 4;
    /// A flash or operation ran and failed.
    pub const FLASH: u8 = 5;
    /// The flash completed but the ECU's version says it did not take.
    pub const VERIFY: u8 = 6;
    /// Another fft-sovd process is flashing the same ECU.
    pub const BUSY: u8 = 7;
    /// Stopped with Ctrl-C (the ECU may still be flashing).
    pub const CANCELLED: u8 = 130;
}

impl CliError {
    /// The process exit code for this error, see [`exit`].
    #[must_use]
    pub fn exit_code(&self) -> u8 {
        use sovd_client::flash::FlashError as F;
        let sovd = |e: &sovd_client::Error| match e {
            sovd_client::Error::Timeout(_) | sovd_client::Error::Transport(_) => exit::CONNECTION,
            sovd_client::Error::InvalidUrl { .. } | sovd_client::Error::Tls(_) => exit::USAGE,
            sovd_client::Error::Io(_) => exit::OTHER,
            _ => exit::SERVER,
        };
        match self {
            Self::Sovd(e) | Self::Upload(sovd_client::updates::UploadError::Sovd(e)) => sovd(e),
            Self::Upload(sovd_client::updates::UploadError::Io(_))
            | Self::Usage(_)
            | Self::Settings(_)
            | Self::Secret(_) => exit::USAGE,
            Self::Flash(f) => match f {
                F::Request { source, .. } => sovd(source),
                F::LostContact { .. } => exit::CONNECTION,
                F::UpdateExists(_) => exit::SERVER,
                F::Cancelled | F::Detached { .. } => exit::CANCELLED,
                F::Busy(_) => exit::BUSY,
                F::Package(_) | F::InvalidHex { .. } => exit::USAGE,
                F::PhaseFailed { .. }
                | F::Timeout { .. }
                | F::StatusMissing { .. }
                | F::PackageChanged { .. } => exit::FLASH,
            },
            Self::Operation(_) | Self::StepsFailed(_) => exit::FLASH,
            Self::Verify(_) => exit::VERIFY,
            Self::Cancelled(_) => exit::CANCELLED,
            Self::Io(_) | Self::Json(_) | Self::Failed(_) => exit::OTHER,
        }
    }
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
            Some(_) => None,
            None if logging.cli => None,
            None => return ActivityLog::disabled(),
        };
        let path = path
            .or_else(|| (!logging.path.is_empty()).then(|| PathBuf::from(&logging.path)))
            .or_else(fft_core::paths::default_log_file);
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
        let path = |e: &EntityRef| e.segments().join("/");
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
                    &serde_json::json!({ "entity": entity.0.segments().join("/"), "swVersion": v }),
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
        Command::Config(cmd) => config::run(cmd, json, out)?,
        Command::Servers(cmd) => config::servers(cmd, json, out)?,
        Command::Log(cmd) => log::run(cli, cmd, out).await?,
        Command::Completions { shell } => docs::completions(*shell, out)?,
        Command::Man { dir } => docs::man(dir.as_deref(), out)?,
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

/// `fft-sovd snapshot`: one JSON document about `entity`, to stdout or a file.
async fn run_snapshot(
    client: &SovdClient,
    entity: &EntityRef,
    output: Option<&std::path::Path>,
    json: bool,
    out: &mut impl Write,
) -> Result<(), CliError> {
    let tool = concat!("fft-sovd ", env!("CARGO_PKG_VERSION"));
    let snap = fft_core::snapshot::take(client, entity, tool).await?;
    let Some(p) = output else {
        return emit_json(out, &snap);
    };
    let file = if p.is_dir() {
        p.join(fft_core::snapshot::file_name(&snap))
    } else {
        p.to_path_buf()
    };
    let text = serde_json::to_string_pretty(&snap)?;
    std::fs::write(&file, text + "\n")?;
    if json {
        return emit_json(out, &serde_json::json!({ "file": file }));
    }
    writeln!(
        out,
        "Saved {} ({} data values, {} faults) to {}",
        snap.entity,
        snap.data.len(),
        snap.faults.as_ref().map_or(0, Vec::len),
        file.display()
    )?;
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
            let q = data_query(category, group, tag);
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
        DataCmd::Values {
            entity,
            category,
            group,
            tag,
            watch,
        } => {
            let q = data_query(category, group, tag);
            values::run(client, &entity.0, &q, *watch, json, out).await?;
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

fn data_query(category: &[String], group: &[String], tag: &[String]) -> DataQuery {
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
    q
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
        FaultsCmd::Clear {
            entity,
            codes,
            all,
            scope,
        } => {
            let only: &[String] = if *all { &[] } else { codes };
            let cleared =
                fft_core::faults::clear(client, &entity.0, only, scope.as_deref()).await?;
            if json {
                return emit_json(out, &serde_json::json!({ "cleared": cleared }));
            }
            let where_ = entity.0.segments().join("/");
            match cleared.len() {
                0 => writeln!(out, "No faults to clear on {where_}.")?,
                n => writeln!(
                    out,
                    "Cleared {n} fault{} on {}: {}",
                    if n == 1 { "" } else { "s" },
                    where_,
                    cleared.join(", ")
                )?,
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
        settings.flash.mode = fft_core::settings::FlashModeSetting::Automated;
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
