//! `fft-sovd config`: the settings shared with the desktop app.

use std::io::Write;

use fft_core::settings::{settings_file, Settings, SettingsError};

use fft_core::settings::ServerProfile;

use crate::table::Table;
use crate::{emit_json, CliError, ConfigCmd, ServersCmd};

pub fn run(cmd: &ConfigCmd, json: bool, out: &mut impl Write) -> Result<(), CliError> {
    let path = settings_file().ok_or(SettingsError::NoConfigDir)?;
    match cmd {
        ConfigCmd::Path => writeln!(out, "{}", path.display())?,
        ConfigCmd::Show => {
            let s = Settings::load_from(&path)?;
            if json {
                return emit_json(out, &s);
            }
            let entries = s.entries();
            let width = entries.iter().map(|(k, _)| k.len()).max().unwrap_or(0);
            for (k, v) in entries {
                let v = if k == "connection.token" && !v.is_null() {
                    token_label(v.as_str()).to_owned()
                } else {
                    v.to_string()
                };
                writeln!(out, "{k:<width$}  {v}")?;
            }
            writeln!(out, "\n# {}", path.display())?;
        }
        ConfigCmd::Get { key } => {
            let v = Settings::load_from(&path)?.get(key)?;
            if json {
                return emit_json(out, &v);
            }
            match v.as_str() {
                Some(s) => writeln!(out, "{s}")?,
                None => writeln!(out, "{v}")?,
            }
        }
        ConfigCmd::Set { key, value } => {
            let mut s = Settings::load_from(&path)?;
            s.set(key, value)?;
            save(&mut s, &path)?;
            writeln!(out, "{key} = {}", s.get(key)?)?;
        }
        ConfigCmd::Reset => {
            // Saved servers are data, not preferences: keep them.
            let servers = Settings::load_from(&path).map_or_else(|_| Vec::new(), |s| s.servers);
            let mut s = Settings {
                servers,
                ..Settings::default()
            };
            save(&mut s, &path)?;
            writeln!(out, "Settings reset: {}", path.display())?;
        }
    }
    Ok(())
}

/// `fft-sovd servers`: saved servers in the shared settings file.
pub fn servers(cmd: &ServersCmd, json: bool, out: &mut impl Write) -> Result<(), CliError> {
    let path = settings_file().ok_or(SettingsError::NoConfigDir)?;
    let mut s = Settings::load_from(&path)?;
    match cmd {
        ServersCmd::List => {
            // Never print tokens; say whether one is set.
            let shown: Vec<ServerProfile> = s
                .servers
                .iter()
                .cloned()
                .map(|mut p| {
                    p.token = p
                        .token
                        .filter(|t| !t.is_empty())
                        .map(|t| token_label(Some(&t)).into());
                    p
                })
                .collect();
            if json {
                return emit_json(out, &shown);
            }
            let mut t = Table::new(["NAME", "URL", "TOKEN", "UPLOAD TO", "UPDATES ON"]);
            for p in &shown {
                t.row([
                    p.name.clone(),
                    p.url.clone(),
                    p.token.clone().unwrap_or_default(),
                    p.upload_to.clone().unwrap_or_default(),
                    p.updates_on.as_deref().map_or_else(String::new, |u| {
                        if u.is_empty() {
                            "vehicle".into()
                        } else {
                            u.to_owned()
                        }
                    }),
                ]);
            }
            t.write(out)?;
        }
        ServersCmd::Add {
            name,
            url,
            token,
            upload_to,
            updates_on,
            ca_cert,
            client_cert,
            client_key,
        } => {
            if name.trim().is_empty() {
                return Err(CliError::Usage("the server needs a name".into()));
            }
            let replaced = s.server(name).is_some();
            s.upsert_server(ServerProfile {
                name: name.trim().to_owned(),
                url: url.trim().to_owned(),
                token: token.clone().filter(|t| !t.is_empty()),
                upload_to: upload_to.as_ref().map(|e| e.0.segments().join("/")),
                updates_on: updates_on.clone(),
                ca_cert: ca_cert.clone(),
                client_cert: client_cert.clone(),
                client_key: client_key.clone(),
            });
            save(&mut s, &path)?;
            writeln!(
                out,
                "{} server {name}: {url}",
                if replaced { "Updated" } else { "Saved" }
            )?;
        }
        ServersCmd::Remove { name } => {
            if !s.remove_server(name) {
                return Err(SettingsError::UnknownServer(name.clone()).into());
            }
            save(&mut s, &path)?;
            writeln!(out, "Removed server {name}")?;
        }
    }
    Ok(())
}

/// Saves with tokens moved to the keyring; says on stderr when one cannot be.
fn save(s: &mut Settings, path: &std::path::Path) -> Result<(), CliError> {
    let warnings = s.save_secure_to(path)?;
    for w in &warnings {
        eprintln!("warning: {w}");
    }
    if !warnings.is_empty() {
        eprintln!("hint: `fft-sovd config set connection.keyring false` keeps tokens in the file without this warning");
    }
    Ok(())
}

fn token_label(token: Option<&str>) -> &'static str {
    match token {
        Some(t) if fft_core::secrets::is_ref(t) => "(in keyring)",
        Some(_) => "(set, plain text)",
        None => "(none)",
    }
}
