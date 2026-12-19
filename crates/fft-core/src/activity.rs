//! A plain text log of what the app or CLI did: every connection and request
//! (usage), every flash step with verbose details, and a profile of each
//! flash run (how long each stage took). One line per entry:
//!
//! ```text
//! 2026-12-19T00:12:03.123Z app   [usage]   connect http://127.0.0.1:7690/sovd -> ok (14 ms)
//! 2026-12-19T00:12:09.410Z app   [flash]   +0.002s uploading: Uploading package
//! 2026-12-19T00:12:12.420Z app   [profile] fw.bin-1797… completed in 3.013 s: hashing 1 ms, uploading 2 ms, …
//! ```

use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sovd_client::flash::{FlashEvent, FlashStage};

/// Past this size the log is moved to `<name>.1` (one old copy is kept).
pub const ROTATE_BYTES: u64 = 5 * 1024 * 1024;

/// Appends timestamped lines to a log file. Writing never fails loudly: a log
/// that cannot be written must not stop a flash.
pub struct ActivityLog {
    path: PathBuf,
    source: &'static str,
    details: bool,
    inner: Mutex<Inner>,
}

struct Inner {
    file: Option<File>,
    flash: FlashProfile,
}

impl ActivityLog {
    /// Opens `path` for appending, creating its directory. `source` names the
    /// writer in every line (`app` or `cli`), since both can share one file.
    ///
    /// # Errors
    /// The directory or file cannot be created.
    pub fn open(path: impl Into<PathBuf>, source: &'static str) -> io::Result<Self> {
        let path = path.into();
        if let Some(dir) = path.parent() {
            if !dir.as_os_str().is_empty() {
                fs::create_dir_all(dir)?;
            }
        }
        if fs::metadata(&path).is_ok_and(|m| m.len() > ROTATE_BYTES) {
            let mut old = path.clone().into_os_string();
            old.push(".1");
            let _ = fs::rename(&path, old);
        }
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        Ok(Self {
            path,
            source,
            details: true,
            inner: Mutex::new(Inner {
                file: Some(file),
                flash: FlashProfile::default(),
            }),
        })
    }

    /// A log that writes nothing, for when logging is turned off.
    #[must_use]
    pub fn disabled() -> Self {
        Self {
            path: PathBuf::new(),
            source: "",
            details: false,
            inner: Mutex::new(Inner {
                file: None,
                flash: FlashProfile::default(),
            }),
        }
    }

    /// Whether verbose flash detail lines are written (default: yes).
    #[must_use]
    pub fn with_details(mut self, details: bool) -> Self {
        self.details = details;
        self
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.inner.lock().is_ok_and(|i| i.file.is_some())
    }

    /// Writes one line under `category`.
    pub fn log(&self, category: &str, text: &str) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.write(self.source, category, text);
        }
    }

    /// Records one user action: what, on what, how long and how it ended.
    pub fn usage(&self, action: &str, target: &str, took: Duration, outcome: Result<(), &str>) {
        let result = match outcome {
            Ok(()) => "ok".to_owned(),
            Err(e) => format!("error: {e}"),
        };
        let sep = if target.is_empty() { "" } else { " " };
        self.log(
            "usage",
            &format!(
                "{action}{sep}{target} -> {result} ({} ms)",
                took.as_millis()
            ),
        );
    }

    /// Records one flash progress event. Stage changes, new messages and
    /// verbose details are written; byte and percent ticks only every 10 %.
    /// The final event also writes the run's profile.
    pub fn flash_event(&self, e: &FlashEvent) {
        if let Ok(mut inner) = self.inner.lock() {
            let lines = inner.flash.observe(e);
            for (category, line) in lines {
                if category == "detail" && !self.details {
                    continue;
                }
                inner.write(self.source, category, &line);
            }
        }
    }
}

impl Inner {
    fn write(&mut self, source: &str, category: &str, text: &str) {
        let Some(file) = self.file.as_mut() else {
            return;
        };
        let line = format!(
            "{} {source:<4} [{category}] {}\n",
            timestamp(SystemTime::now()),
            text.replace('\n', " ")
        );
        let _ = file.write_all(line.as_bytes());
        let _ = file.flush();
    }
}

/// Follows one flash run and turns its events into log lines.
#[derive(Default)]
struct FlashProfile {
    running: bool,
    stage: Option<FlashStage>,
    stage_started_ms: u64,
    message: Option<String>,
    decile: Option<u8>,
    /// Time spent per stage, in order of first appearance.
    spent: Vec<(FlashStage, u64)>,
    bytes_total: Option<u64>,
}

impl FlashProfile {
    fn observe(&mut self, e: &FlashEvent) -> Vec<(&'static str, String)> {
        let mut out = Vec::new();
        let at = format!("+{:.3}s", ms_to_secs(e.elapsed_ms));
        if !self.running {
            *self = Self {
                running: true,
                ..Self::default()
            };
            out.push(("flash", format!("{at} run started")));
        }
        if let Some(d) = &e.detail {
            out.push(("detail", format!("{at} {d}")));
            return out;
        }
        if e.bytes_total.is_some() {
            self.bytes_total = e.bytes_total;
        }
        if self.stage != Some(e.stage) {
            self.close_stage(e.elapsed_ms);
            self.stage = Some(e.stage);
            self.stage_started_ms = e.elapsed_ms;
        }
        // Whole tens only; the cast cannot overflow after the clamp.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let decile = (e.overall_percent.clamp(0.0, 100.0) / 10.0).floor() as u8;
        if self.message != e.message || self.decile != Some(decile) || is_final(e.stage) {
            let mut line = format!("{at} {:>3.0}% {}", e.overall_percent, wire_name(e.stage));
            if let (Some(sent), Some(total)) = (e.bytes_sent, e.bytes_total) {
                let _ = write!(line, " {sent}/{total} bytes");
            }
            if let Some(m) = &e.message {
                line.push_str(": ");
                line.push_str(m);
            }
            for p in &e.entities {
                let _ = write!(line, "; {} {:?}", p.entity, p.status);
                if let Some(v) = p.progress {
                    let _ = write!(line, " {v}%");
                }
            }
            out.push(("flash", line));
            self.message.clone_from(&e.message);
            self.decile = Some(decile);
        }
        if is_final(e.stage) {
            out.push(("profile", self.summary(e)));
            self.running = false;
        }
        out
    }

    fn close_stage(&mut self, now_ms: u64) {
        let Some(stage) = self.stage else { return };
        let took = now_ms.saturating_sub(self.stage_started_ms);
        match self.spent.iter_mut().find(|(s, _)| *s == stage) {
            Some((_, t)) => *t = t.saturating_add(took),
            None => self.spent.push((stage, took)),
        }
    }

    fn summary(&self, e: &FlashEvent) -> String {
        let id = e.update_id.as_deref().unwrap_or("(not registered)");
        let parts: Vec<String> = self
            .spent
            .iter()
            .filter(|(s, _)| !is_final(*s))
            .map(|(s, ms)| {
                let mut p = format!("{} {}", wire_name(*s), human_ms(*ms));
                if *s == FlashStage::Uploading {
                    if let Some(total) = self.bytes_total {
                        #[allow(clippy::cast_precision_loss)]
                        let rate = total as f64 / ms_to_secs((*ms).max(1)) / 1_000_000.0;
                        let _ = write!(p, " ({total} bytes, {rate:.2} MB/s)");
                    }
                }
                p
            })
            .collect();
        format!(
            "{id} {} after {:.3} s: {}",
            wire_name(e.stage),
            ms_to_secs(e.elapsed_ms),
            parts.join(", ")
        )
    }
}

fn is_final(s: FlashStage) -> bool {
    matches!(
        s,
        FlashStage::Completed | FlashStage::Failed | FlashStage::Cancelled
    )
}

#[allow(clippy::cast_precision_loss)]
fn ms_to_secs(ms: u64) -> f64 {
    ms as f64 / 1000.0
}

fn human_ms(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms} ms")
    } else {
        format!("{:.3} s", ms_to_secs(ms))
    }
}

fn wire_name(s: FlashStage) -> String {
    serde_json::to_value(s)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// `2026-12-19T00:12:03.123Z` (UTC).
#[must_use]
pub fn timestamp(t: SystemTime) -> String {
    let d = t.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = d.as_secs();
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    let rem = secs % 86_400;
    let (y, m, day) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60,
        d.subsec_millis()
    )
}

/// Days since 1970-01-01 to (year, month, day); Howard Hinnant's algorithm.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    reason = "bounded calendar arithmetic"
)]
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn ev(stage: FlashStage, pct: f32, ms: u64, msg: &str) -> FlashEvent {
        FlashEvent {
            stage,
            overall_percent: pct,
            stage_percent: None,
            message: Some(msg.into()),
            bytes_sent: None,
            bytes_total: None,
            entities: Vec::new(),
            update_id: Some("fw-1".into()),
            elapsed_ms: ms,
            detail: None,
        }
    }

    #[test]
    fn formats_utc_timestamps() {
        let t = UNIX_EPOCH + Duration::from_millis(1_797_639_000_123);
        assert_eq!(timestamp(t), "2026-12-19T00:10:00.123Z");
        assert_eq!(timestamp(UNIX_EPOCH), "1970-01-01T00:00:00.000Z");
        let leap = UNIX_EPOCH + Duration::from_hours(264_384); // 2000-02-29
        assert_eq!(timestamp(leap), "2000-02-29T00:00:00.000Z");
    }

    #[test]
    fn writes_usage_flash_lines_and_a_profile() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/fft.log");
        let log = ActivityLog::open(&path, "cli").unwrap();
        log.usage("connect", "http://x", Duration::from_millis(14), Ok(()));
        log.usage(
            "data read",
            "components/bcm vin",
            Duration::from_millis(3),
            Err("404"),
        );
        log.flash_event(&ev(FlashStage::Hashing, 0.0, 0, "Checking fw"));
        let mut d = ev(FlashStage::Hashing, 0.0, 1, "");
        d.detail = Some("SHA-256 abc".into());
        log.flash_event(&d);
        log.flash_event(&ev(FlashStage::Uploading, 10.0, 5, "Uploading"));
        log.flash_event(&ev(FlashStage::Executing, 60.0, 1005, "Flashing"));
        log.flash_event(&ev(FlashStage::Completed, 100.0, 3005, "Update completed"));

        let text = fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert!(
            lines[0].ends_with("cli  [usage] connect http://x -> ok (14 ms)"),
            "{text}"
        );
        assert!(lines[1].contains("-> error: 404 (3 ms)"));
        assert!(lines[2].contains("[flash] +0.000s run started"));
        assert!(lines[4].contains("[detail] +0.001s SHA-256 abc"));
        let profile = lines.last().unwrap();
        assert!(
            profile.contains("[profile] fw-1 completed after 3.005 s: hashing 5 ms, uploading 1.000 s, executing 2.000 s"),
            "{profile}"
        );
    }

    #[test]
    fn disabled_log_writes_nothing() {
        let log = ActivityLog::disabled();
        assert!(!log.is_enabled());
        log.log("usage", "nothing");
    }
}
