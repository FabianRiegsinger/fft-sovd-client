//! Settings shared by the desktop app (Settings window, Cmd+, / Ctrl+,) and
//! the CLI (`fft-sovd config`, and defaults for its options). Stored as JSON
//! in [`settings_file`]; unknown or missing keys fall back to defaults, so
//! old files keep working.

use std::fs;
use std::io;
use std::path::PathBuf;

use crate::secrets;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sovd_client::flash::FlashMode;

/// Environment variable that points at another settings file.
pub const CONFIG_ENV: &str = "FFT_SOVD_CONFIG";

/// `$FFT_SOVD_CONFIG` if set, else `settings.json` in [`crate::paths::config_dir`].
#[must_use]
pub fn settings_file() -> Option<PathBuf> {
    match std::env::var_os(CONFIG_ENV) {
        Some(p) if !p.is_empty() => Some(PathBuf::from(p)),
        _ => crate::paths::config_dir().map(|d| d.join("settings.json")),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub connection: ConnectionSettings,
    pub flash: FlashSettings,
    pub logging: LoggingSettings,
    pub appearance: AppearanceSettings,
    /// Saved servers (`fft-sovd servers`, `--server NAME`, the app's
    /// connect screen). Each can carry its own token and flash targets.
    pub servers: Vec<ServerProfile>,
}

/// A saved server. Empty or missing fields fall back to the general settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct ServerProfile {
    pub name: String,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    /// Overrides `flash.uploadTo` on this server, e.g. `apps/ota_manager`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upload_to: Option<String>,
    /// Overrides `flash.updatesOn`; `""` means vehicle level.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updates_on: Option<String>,
    /// Overrides `connection.caCert`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ca_cert: Option<String>,
    /// Overrides `connection.clientCert`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_cert: Option<String>,
    /// Overrides `connection.clientKey`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools, reason = "independent switches")]
pub struct ConnectionSettings {
    /// Server root (or versioned base URI) the app offers and the CLI uses.
    pub url: String,
    /// App: connect to `url` on launch.
    pub auto_connect: bool,
    /// App: store the last URL connected to as `url`.
    pub remember_last_url: bool,
    /// Request timeout in seconds.
    pub timeout_secs: u64,
    /// Bearer token sent with every request. When saved with
    /// [`Settings::save_secure`] it moves to the system keyring and this
    /// holds a reference such as `keyring:default`.
    pub token: Option<String>,
    /// Keep tokens in the macOS Keychain / Linux keyring / Windows Credential Manager instead of this file.
    pub keyring: bool,
    /// PEM file with extra CA certificates to trust (private PKI).
    pub ca_cert: String,
    /// PEM file with the client certificate for mutual TLS (may hold the key).
    pub client_cert: String,
    /// PEM file with the client certificate's private key.
    pub client_key: String,
    /// Trust only `caCert`, not the built-in roots.
    pub custom_ca_only: bool,
}

impl Default for ConnectionSettings {
    fn default() -> Self {
        Self {
            url: "http://127.0.0.1:7690/sovd".into(),
            auto_connect: false,
            remember_last_url: true,
            timeout_secs: 30,
            token: None,
            keyring: true,
            ca_cert: String::new(),
            client_cert: String::new(),
            client_key: String::new(),
            custom_ca_only: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools, reason = "independent switches")]
pub struct FlashSettings {
    /// Entity whose bulk-data store receives packages, as `kind/id`.
    pub upload_to: String,
    /// Bulk-data category to upload into.
    pub category: String,
    /// Entity holding the `updates` collection, as `kind/id`; empty = vehicle level.
    pub updates_on: String,
    pub mode: FlashMode,
    /// Time between status polls, in milliseconds.
    pub poll_ms: u64,
    /// Give up on a phase after this many seconds; 0 = never.
    pub phase_timeout_secs: u64,
    /// Keep retrying failed status requests for this many seconds before
    /// reporting lost contact.
    pub lost_contact_secs: u64,
    /// Delete the registered update and uploaded file after a failed or
    /// cancelled flash, when the ECU is not using them.
    pub cleanup: bool,
    /// App: ask before flashing.
    pub confirm: bool,
    /// Read `sw.version` before and after flashing.
    pub check_version: bool,
    /// Count a flash as failed when `sw.version` is the same afterwards.
    pub require_version_change: bool,
    /// Check `.hex` packages as Intel HEX before uploading them.
    pub validate_hex: bool,
    /// Block sets (a folder or tar.gz of hex files, one per block): regex
    /// whose `block` group (or first group) is the hex block id in a file
    /// name. Empty = built-in detection, see [`crate::blockset`].
    pub block_pattern: String,
    /// Block sets: file extensions that hold a block (case does not matter).
    pub block_extensions: Vec<String>,
    /// Block sets: block ids that must all be there, e.g. `["01","02"]`.
    /// Empty = no check.
    pub expected_blocks: Vec<String>,
    /// Block sets: the entity each block is flashed to. `{target}` is the
    /// ECU you pick, `{block}` the block id (e.g. `1A`).
    pub block_target: String,
}

impl Default for FlashSettings {
    fn default() -> Self {
        Self {
            upload_to: "apps/update-example".into(),
            category: "updates".into(),
            updates_on: String::new(),
            mode: FlashMode::Stepwise,
            poll_ms: 1000,
            phase_timeout_secs: 1800,
            lost_contact_secs: 120,
            cleanup: true,
            confirm: true,
            check_version: true,
            require_version_change: false,
            validate_hex: true,
            block_pattern: String::new(),
            block_extensions: vec!["hex".into()],
            expected_blocks: Vec::new(),
            block_target: "{target}".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LoggingSettings {
    /// App: write the activity log.
    pub enabled: bool,
    /// Log file; empty = the default location.
    pub path: String,
    /// Include verbose detail lines (requests, hashes, status changes).
    pub details: bool,
    /// CLI: log every run without `--log-file`.
    pub cli: bool,
}

impl LoggingSettings {
    /// The log file: `path`, else the default location.
    #[must_use]
    pub fn file(&self) -> Option<std::path::PathBuf> {
        let p = self.path.trim();
        if p.is_empty() {
            crate::paths::default_log_file()
        } else {
            Some(p.into())
        }
    }
}

impl Default for LoggingSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            path: String::new(),
            details: true,
            cli: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppearanceSettings {
    pub theme: Theme,
    /// App: show verbose lines in the flash activity by default.
    pub show_details: bool,
    /// App: read all data values when a component is selected.
    pub auto_read_values: bool,
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            show_details: true,
            auto_read_values: true,
        }
    }
}

/// Settings errors, worded for people.
#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error("no settings directory on this system")]
    NoConfigDir,
    #[error("cannot read or write {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("{path} is not valid settings JSON: {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("unknown setting {0:?}; run `fft-sovd config show` for the keys")]
    UnknownKey(String),
    #[error("invalid value for {key}: {message}")]
    InvalidValue { key: String, message: String },
    #[error("no saved server {0:?}; run `fft-sovd servers list`")]
    UnknownServer(String),
}

impl Settings {
    /// Reads [`settings_file`]; defaults if it does not exist.
    ///
    /// # Errors
    /// The file exists but cannot be read or parsed.
    pub fn load() -> Result<Self, SettingsError> {
        let path = settings_file().ok_or(SettingsError::NoConfigDir)?;
        Self::load_from(&path)
    }

    /// Reads `path`; defaults if it does not exist.
    ///
    /// # Errors
    /// The file exists but cannot be read or parsed.
    pub fn load_from(path: &std::path::Path) -> Result<Self, SettingsError> {
        match fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text).map_err(|source| SettingsError::Parse {
                path: path.to_owned(),
                source,
            }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(source) => Err(SettingsError::Io {
                path: path.to_owned(),
                source,
            }),
        }
    }

    /// Writes [`settings_file`], creating its directory.
    ///
    /// # Errors
    /// The file cannot be written.
    pub fn save(&self) -> Result<PathBuf, SettingsError> {
        let path = settings_file().ok_or(SettingsError::NoConfigDir)?;
        self.save_to(&path)?;
        Ok(path)
    }

    /// Writes `path`, creating its directory.
    ///
    /// # Errors
    /// The file cannot be written.
    pub fn save_to(&self, path: &std::path::Path) -> Result<(), SettingsError> {
        let io_err = |source| SettingsError::Io {
            path: path.to_owned(),
            source,
        };
        let dir = path
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or(std::path::Path::new("."));
        fs::create_dir_all(dir).map_err(io_err)?;
        let text = serde_json::to_string_pretty(self).unwrap_or_default();
        // Temp file + rename: a crash never leaves half a file. The temp file is 0600.
        let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(io_err)?;
        io::Write::write_all(&mut tmp, (text + "\n").as_bytes()).map_err(io_err)?;
        tmp.persist(path).map_err(|e| io_err(e.error))?;
        Ok(())
    }

    /// Moves plain tokens into the system keyring (when `connection.keyring`
    /// is on and the platform has one), leaving references in their place,
    /// and deletes keyring entries `previous` referred to that these
    /// settings no longer use. Returns one warning per token that stayed
    /// in plain text and why.
    pub fn secure_tokens(&mut self, previous: &Self) -> Vec<String> {
        let mut warnings = Vec::new();
        if self.connection.keyring && secrets::allowed() {
            let mut slots: Vec<(String, &mut Option<String>)> =
                vec![("default".to_owned(), &mut self.connection.token)];
            for p in &mut self.servers {
                slots.push((
                    format!("server/{}", p.name.trim().to_lowercase()),
                    &mut p.token,
                ));
            }
            for (account, slot) in slots {
                let Some(token) = slot
                    .as_deref()
                    .filter(|t| !t.is_empty() && !secrets::is_ref(t))
                else {
                    continue;
                };
                match secrets::put(&account, token) {
                    Ok(reference) => *slot = Some(reference),
                    Err(e) => {
                        warnings.push(format!("token {account} stays in the settings file: {e}"));
                    }
                }
            }
        }
        let used = self.token_refs();
        for old in previous.token_refs() {
            if !used.contains(&old) {
                if let Err(e) = secrets::forget(&old) {
                    warnings.push(format!("could not delete {old}: {e}"));
                }
            }
        }
        warnings
    }

    fn token_refs(&self) -> Vec<String> {
        std::iter::once(&self.connection.token)
            .chain(self.servers.iter().map(|p| &p.token))
            .filter_map(|t| t.clone().filter(|t| secrets::is_ref(t)))
            .collect()
    }

    /// [`Settings::secure_tokens`] against the file at `path`, then writes it.
    ///
    /// # Errors
    /// The file cannot be written.
    pub fn save_secure_to(&mut self, path: &std::path::Path) -> Result<Vec<String>, SettingsError> {
        let previous = Self::load_from(path).unwrap_or_default();
        let warnings = self.secure_tokens(&previous);
        self.save_to(path)?;
        Ok(warnings)
    }

    /// [`Settings::save_secure_to`] the [`settings_file`].
    ///
    /// # Errors
    /// The file cannot be written.
    pub fn save_secure(&mut self) -> Result<(PathBuf, Vec<String>), SettingsError> {
        let path = settings_file().ok_or(SettingsError::NoConfigDir)?;
        let warnings = self.save_secure_to(&path)?;
        Ok((path, warnings))
    }

    /// `connection.token` itself, read from the keyring if it is stored there.
    ///
    /// # Errors
    /// The keyring entry cannot be read.
    pub fn token(&self) -> Result<Option<String>, secrets::SecretError> {
        match self.connection.token.as_deref().filter(|t| !t.is_empty()) {
            Some(t) => secrets::resolve(t).map(Some),
            None => Ok(None),
        }
    }

    /// The saved server called `name` (case-insensitive).
    #[must_use]
    pub fn server(&self, name: &str) -> Option<&ServerProfile> {
        self.servers
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name.trim()))
    }

    /// Adds `profile`, replacing a saved server with the same name.
    pub fn upsert_server(&mut self, profile: ServerProfile) {
        match self
            .servers
            .iter_mut()
            .find(|p| p.name.eq_ignore_ascii_case(&profile.name))
        {
            Some(slot) => *slot = profile,
            None => self.servers.push(profile),
        }
    }

    /// Removes the saved server called `name`; whether there was one.
    pub fn remove_server(&mut self, name: &str) -> bool {
        let before = self.servers.len();
        self.servers
            .retain(|p| !p.name.eq_ignore_ascii_case(name.trim()));
        self.servers.len() != before
    }

    /// These settings as they apply on the saved server `name`: its URL,
    /// token and flash targets replace the general ones where it sets them.
    ///
    /// # Errors
    /// No server of that name.
    pub fn for_server(&self, name: &str) -> Result<Self, SettingsError> {
        let p = self
            .server(name)
            .ok_or_else(|| SettingsError::UnknownServer(name.to_owned()))?;
        let mut s = self.clone();
        s.connection.url.clone_from(&p.url);
        // Each server has its own token: never send the default one to it.
        s.connection.token = p.token.clone().filter(|t| !t.is_empty());
        if let Some(u) = p.upload_to.as_ref().filter(|u| !u.trim().is_empty()) {
            s.flash.upload_to.clone_from(u);
        }
        if let Some(u) = &p.updates_on {
            s.flash.updates_on.clone_from(u);
        }
        for (own, general) in [
            (&p.ca_cert, &mut s.connection.ca_cert),
            (&p.client_cert, &mut s.connection.client_cert),
            (&p.client_key, &mut s.connection.client_key),
        ] {
            if let Some(v) = own.as_ref().filter(|v| !v.trim().is_empty()) {
                general.clone_from(v);
            }
        }
        Ok(s)
    }

    /// TLS options from `connection.caCert`, `clientCert`, `clientKey` and
    /// `customCaOnly`.
    ///
    /// # Errors
    /// A file that cannot be read, or `customCaOnly` without a CA.
    pub fn tls(&self) -> Result<sovd_client::tls::TlsOptions, sovd_client::Error> {
        let c = &self.connection;
        sovd_client::tls::TlsOptions::from_files(
            &c.ca_cert,
            &c.client_cert,
            &c.client_key,
            c.custom_ca_only,
        )
    }

    /// Every key as `section.key` with its current value, in file order.
    #[must_use]
    pub fn entries(&self) -> Vec<(String, Value)> {
        let mut out = Vec::new();
        if let Ok(Value::Object(sections)) = serde_json::to_value(self) {
            for (section, v) in sections {
                if let Value::Object(keys) = v {
                    for (k, v) in keys {
                        out.push((format!("{section}.{k}"), v));
                    }
                }
            }
        }
        out
    }

    /// The value of `section.key`.
    ///
    /// # Errors
    /// Unknown key.
    pub fn get(&self, key: &str) -> Result<Value, SettingsError> {
        self.entries()
            .into_iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
            .ok_or_else(|| SettingsError::UnknownKey(key.to_owned()))
    }

    /// Sets `section.key` from text: JSON (`true`, `30`, `"x"`) or a bare
    /// string. An empty text sets a token to none.
    ///
    /// # Errors
    /// Unknown key, or a value of the wrong type.
    pub fn set(&mut self, key: &str, text: &str) -> Result<(), SettingsError> {
        let (section, name) = key
            .split_once('.')
            .ok_or_else(|| SettingsError::UnknownKey(key.to_owned()))?;
        let current = self.get(key)?;
        let value = match serde_json::from_str::<Value>(text) {
            Ok(v) if !current.is_string() || v.is_string() => v,
            _ if current.is_null() && text.is_empty() => Value::Null,
            _ => Value::String(text.to_owned()),
        };
        let mut all = serde_json::to_value(&*self).unwrap_or_default();
        if let Some(slot) = all.get_mut(section).and_then(|s| s.get_mut(name)) {
            *slot = value;
        }
        *self = serde_json::from_value(all).map_err(|e| SettingsError::InvalidValue {
            key: key.to_owned(),
            message: e.to_string(),
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn missing_file_and_missing_keys_mean_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        assert_eq!(Settings::load_from(&path).unwrap(), Settings::default());
        fs::write(&path, r#"{"connection":{"timeoutSecs":5}}"#).unwrap();
        let s = Settings::load_from(&path).unwrap();
        assert_eq!(s.connection.timeout_secs, 5);
        assert_eq!(s.connection.url, ConnectionSettings::default().url);
        assert_eq!(s.flash, FlashSettings::default());
    }

    #[test]
    fn saved_servers_override_url_token_and_flash_targets() {
        let mut s = Settings::default();
        s.connection.token = Some("default-token".into());
        s.upsert_server(ServerProfile {
            name: "Gateway".into(),
            url: "http://10.0.0.5:7690/sovd".into(),
            token: Some("t0k".into()),
            upload_to: Some("apps/ota_manager".into()),
            updates_on: Some("apps/ota_manager".into()),
            ca_cert: Some("/pki/gw-ca.pem".into()),
            ..ServerProfile::default()
        });
        s.upsert_server(ServerProfile {
            name: "local".into(),
            url: "http://127.0.0.1:7690/sovd".into(),
            ..ServerProfile::default()
        });
        assert_eq!(s.servers.len(), 2);
        let g = s.for_server("gateway").unwrap();
        assert_eq!(g.connection.url, "http://10.0.0.5:7690/sovd");
        assert_eq!(g.connection.token.as_deref(), Some("t0k"));
        assert_eq!(g.flash.upload_to, "apps/ota_manager");
        assert_eq!(g.flash.updates_on, "apps/ota_manager");
        assert_eq!(g.connection.ca_cert, "/pki/gw-ca.pem");
        let l = s.for_server("local").unwrap();
        assert_eq!(l.flash.upload_to, FlashSettings::default().upload_to);
        assert_eq!(
            l.connection.token, None,
            "the default token stays with the default server"
        );
        assert!(matches!(
            s.for_server("nope"),
            Err(SettingsError::UnknownServer(_))
        ));
        // Same name replaces; remove is case-insensitive.
        s.upsert_server(ServerProfile {
            name: "LOCAL".into(),
            url: "http://127.0.0.1:8080/sovd".into(),
            ..ServerProfile::default()
        });
        assert_eq!(s.servers.len(), 2);
        assert!(s.remove_server("local"));
        assert!(!s.remove_server("local"));
        assert_eq!(s.servers.len(), 1);
    }

    #[test]
    fn saves_and_loads_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a/b/settings.json");
        let mut s = Settings::default();
        s.flash.mode = FlashMode::Automated;
        s.save_to(&path).unwrap();
        assert_eq!(Settings::load_from(&path).unwrap(), s);
    }

    #[test]
    fn get_and_set_by_dotted_key() {
        let mut s = Settings::default();
        s.set("connection.timeoutSecs", "12").unwrap();
        s.set("connection.url", "http://ecu:7690/sovd").unwrap();
        s.set("flash.mode", "automated").unwrap();
        s.set("flash.confirm", "false").unwrap();
        s.set("connection.token", "abc").unwrap();
        s.set("flash.category", "42").unwrap(); // stays a string
        assert_eq!(s.connection.timeout_secs, 12);
        assert_eq!(s.connection.url, "http://ecu:7690/sovd");
        assert_eq!(s.flash.mode, FlashMode::Automated);
        assert!(!s.flash.confirm);
        assert_eq!(s.connection.token.as_deref(), Some("abc"));
        assert_eq!(s.flash.category, "42");
        assert_eq!(s.get("appearance.theme").unwrap(), "system");
        assert!(s.set("nope.key", "1").is_err());
        assert!(s.set("connection.timeoutSecs", "soon").is_err());
        assert!(s.entries().iter().any(|(k, _)| k == "logging.cli"));
    }
}
