//! `fft-sovd config`: the settings shared with the desktop app.

use std::io::Write;

use fft_core::settings::{settings_file, Settings, SettingsError};

use crate::{emit_json, CliError, ConfigCmd};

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
                    "\"(set)\"".to_owned()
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
            s.save_to(&path)?;
            writeln!(out, "{key} = {}", s.get(key)?)?;
        }
        ConfigCmd::Reset => {
            Settings::default().save_to(&path)?;
            writeln!(out, "Settings reset: {}", path.display())?;
        }
    }
    Ok(())
}
