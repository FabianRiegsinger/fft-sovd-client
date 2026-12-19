//! Reads the activity log back: the last lines of the file, parsed into
//! entries and filtered. The desktop app's Activity panel and
//! `fft-sovd log show` both use this, so they show the same thing.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use serde::Serialize;

/// How far back from the end of the file [`tail`] reads at most. The log
/// rotates at 5 MiB, so this covers thousands of lines without reading it all.
pub const TAIL_WINDOW_BYTES: u64 = 1024 * 1024;

/// One parsed log line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LogEntry {
    /// UTC timestamp as written, e.g. `2026-12-19T00:12:03.123Z`.
    pub time: String,
    /// Who wrote it: `app` or `cli`.
    pub source: String,
    /// `usage`, `flash`, `detail` or `profile` (anything else is kept as is).
    pub category: String,
    pub text: String,
}

impl LogEntry {
    /// Parses one line as [`crate::activity::ActivityLog`] writes it. A line
    /// that does not have that shape is kept whole as its text.
    #[must_use]
    pub fn parse(line: &str) -> Self {
        let line = line.trim_end_matches(['\r', '\n']);
        let parsed = (|| {
            let (time, rest) = line.split_once(' ')?;
            let rest = rest.trim_start();
            let (source, rest) = rest.split_once(' ')?;
            let rest = rest.trim_start();
            let rest = rest.strip_prefix('[')?;
            let (category, text) = rest.split_once(']')?;
            Some(Self {
                time: time.to_owned(),
                source: source.to_owned(),
                category: category.to_owned(),
                text: text.trim_start().to_owned(),
            })
        })();
        parsed.unwrap_or_else(|| Self {
            time: String::new(),
            source: String::new(),
            category: String::new(),
            text: line.to_owned(),
        })
    }
}

/// Which entries to keep. Empty fields keep everything.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LogFilter {
    /// Only these writers (`app`, `cli`).
    pub sources: Vec<String>,
    /// Only these categories (`usage`, `flash`, `detail`, `profile`).
    pub categories: Vec<String>,
    /// Only entries whose text contains this, case-insensitive.
    pub contains: Option<String>,
}

impl LogFilter {
    #[must_use]
    pub fn matches(&self, e: &LogEntry) -> bool {
        (self.sources.is_empty() || self.sources.iter().any(|s| s == &e.source))
            && (self.categories.is_empty() || self.categories.iter().any(|c| c == &e.category))
            && self
                .contains
                .as_ref()
                .is_none_or(|needle| e.text.to_lowercase().contains(&needle.to_lowercase()))
    }
}

/// The last `max` entries of the log at `path` that match `filter`, oldest
/// first. A missing file gives no entries.
///
/// # Errors
/// The file exists but cannot be read.
pub fn tail(path: &Path, max: usize, filter: &LogFilter) -> io::Result<Vec<LogEntry>> {
    let mut file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let len = file.metadata()?.len();
    let start = len.saturating_sub(TAIL_WINDOW_BYTES);
    file.seek(SeekFrom::Start(start))?;
    let mut buf = Vec::new();
    file.read_to_end(&mut buf)?;
    let text = String::from_utf8_lossy(&buf);
    let mut lines: Vec<&str> = text.lines().collect();
    if start > 0 && !lines.is_empty() {
        // The window starts mid-line.
        lines.remove(0);
    }
    let mut out: Vec<LogEntry> = lines
        .iter()
        .rev()
        .filter(|l| !l.trim().is_empty())
        .map(|l| LogEntry::parse(l))
        .filter(|e| filter.matches(e))
        .take(max)
        .collect();
    out.reverse();
    Ok(out)
}

/// Reads whatever was appended to `path` after byte `from`, as complete
/// lines, and returns them with the offset to continue from. If the file
/// shrank (it was rotated), reading starts over at 0.
///
/// # Errors
/// The file cannot be read.
pub fn read_from(path: &Path, from: u64) -> io::Result<(Vec<LogEntry>, u64)> {
    let mut file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((Vec::new(), 0)),
        Err(e) => return Err(e),
    };
    let len = file.metadata()?.len();
    let from = if len < from { 0 } else { from };
    file.seek(SeekFrom::Start(from))?;
    let mut buf = Vec::new();
    file.read_to_end(&mut buf)?;
    // Keep a trailing partial line for the next call.
    let complete = buf
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |i| i.saturating_add(1));
    let text = String::from_utf8_lossy(buf.get(..complete).unwrap_or_default());
    let entries = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(LogEntry::parse)
        .collect();
    Ok((entries, from.saturating_add(complete as u64)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const LINES: &str = "\
2026-12-19T00:12:03.123Z app  [usage] connect http://127.0.0.1:7690/sovd -> ok (14 ms)
2026-12-19T00:12:09.410Z cli  [flash] +0.002s uploading: Uploading package
2026-12-19T00:12:09.500Z cli  [detail] +0.090s POST /bulk-data
2026-12-19T00:12:12.420Z app  [profile] fw.bin completed in 3.013 s
";

    #[test]
    fn parses_lines_and_keeps_odd_ones() {
        let e = LogEntry::parse("2026-12-19T00:12:03.123Z app  [usage] connect x -> ok (1 ms)");
        assert_eq!(e.time, "2026-12-19T00:12:03.123Z");
        assert_eq!(e.source, "app");
        assert_eq!(e.category, "usage");
        assert_eq!(e.text, "connect x -> ok (1 ms)");
        let odd = LogEntry::parse("not a log line");
        assert_eq!(odd.text, "not a log line");
        assert_eq!(odd.category, "");
    }

    #[test]
    fn tails_and_filters() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.log");
        std::fs::write(&path, LINES).unwrap();
        let all = tail(&path, 100, &LogFilter::default()).unwrap();
        assert_eq!(all.len(), 4);
        let last2 = tail(&path, 2, &LogFilter::default()).unwrap();
        assert_eq!(last2[0].category, "detail");
        assert_eq!(last2[1].category, "profile");
        let cli = LogFilter {
            sources: vec!["cli".into()],
            categories: vec!["flash".into()],
            ..LogFilter::default()
        };
        assert_eq!(tail(&path, 100, &cli).unwrap().len(), 1);
        let text = LogFilter {
            contains: Some("COMPLETED".into()),
            ..LogFilter::default()
        };
        assert_eq!(tail(&path, 100, &text).unwrap()[0].category, "profile");
        assert_eq!(
            tail(&dir.path().join("missing.log"), 10, &LogFilter::default())
                .unwrap()
                .len(),
            0
        );
    }

    #[test]
    fn reads_appended_lines_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.log");
        std::fs::write(&path, LINES).unwrap();
        let (first, at) = read_from(&path, 0).unwrap();
        assert_eq!(first.len(), 4);
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        write!(
            f,
            "2026-12-19T00:13:00.000Z cli  [usage] info -> ok (2 ms)\n2026-12-19T00:13"
        )
        .unwrap();
        let (more, at2) = read_from(&path, at).unwrap();
        assert_eq!(more.len(), 1, "the partial line waits");
        assert_eq!(more[0].text, "info -> ok (2 ms)");
        // Rotation: file shorter than the offset starts over.
        std::fs::write(
            &path,
            "2026-12-19T00:14:00.000Z app  [usage] x -> ok (1 ms)\n",
        )
        .unwrap();
        let (rotated, _) = read_from(&path, at2).unwrap();
        assert_eq!(rotated.len(), 1);
    }
}
