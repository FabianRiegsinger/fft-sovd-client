//! Block sets: flash one ECU from a folder or a `.tar.gz` of hex files, one
//! file per flash block. The block each file belongs to is a hex id in its
//! name. `fft-sovd flash-blocks` and the app's "Open blocks…" / drag and drop
//! both use this, then run the result as a [`crate::batch`] plan, one step per
//! block in ascending block order.
//!
//! How a block id is found in a file name (without the extension), when the
//! `flash.blockPattern` setting is empty:
//!
//! 1. The name is split at every character that is not a letter or digit
//!    (`ECU_0x1A-app.v2` gives `ECU`, `0x1A`, `app`, `v2`).
//! 2. A part written `0x1A`, `block1A` or `blk1A` wins.
//! 3. Otherwise every part of 2 to 8 hex digits is a candidate (`1A`, `0040`).
//!    Parts that are the same in every file of the set (a part number or a
//!    date) are dropped, then parts with a digit are preferred over words
//!    like `CAFE`.
//! 4. One candidate left: that is the block. None or several: the file is
//!    listed as not recognized, and nothing is flashed until the pattern is
//!    fixed.
//!
//! `flash.blockPattern` (or `--pattern`) replaces this with a regex on the
//! whole file name whose `block` group, or first group, is the hex id, e.g.
//! `_B([0-9A-F]{2})_`. Two files with the same block, an unrecognized hex
//! file, or a block missing from `flash.expectedBlocks` stop the run.
//!
//! Archives are unpacked into a temporary directory that lives as long as
//! the [`BlockSet`]. Only plain files and directories are unpacked: absolute
//! paths, `..`, links and device files are refused, and the size is capped.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

use regex::Regex;
use serde::Serialize;

use crate::batch::{BatchPlan, BatchStep, StepOptions};
use crate::settings::FlashSettings;

/// Unpacked archives may not exceed this many bytes in total.
pub const MAX_UNPACKED_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// Or hold more than this many entries.
pub const MAX_ENTRIES: usize = 10_000;
/// Folders are searched this deep (an archive usually has one top folder).
const MAX_DEPTH: usize = 4;

/// Block-set errors, worded for people.
#[derive(Debug, thiserror::Error)]
pub enum BlockSetError {
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("{0} is neither a folder nor a .tar.gz / .tgz / .tar archive")]
    NotASet(PathBuf),
    #[error("the archive is unsafe to unpack: {0}")]
    Unsafe(String),
    #[error("the block pattern is not a valid regex: {0}")]
    Pattern(String),
    #[error("{0:?} is not a hex block id")]
    BlockId(String),
}

fn io_err(path: &Path) -> impl FnOnce(io::Error) -> BlockSetError + '_ {
    move |source| BlockSetError::Io {
        path: path.to_owned(),
        source,
    }
}

/// How the block of a file was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Detection {
    /// `0x1A`, `block1A` or `blk1A`.
    Prefixed,
    /// The only hex-looking part of the name.
    HexPart,
    /// `flash.blockPattern` / `--pattern`.
    Pattern,
}

/// One hex file of the set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockFile {
    /// Absolute path (inside the unpacked archive for archives).
    pub path: PathBuf,
    /// Path relative to the folder or archive, for display.
    pub name: String,
    pub size: u64,
    /// The block id, e.g. `0x1A`. `None` when not recognized.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub block: Option<String>,
    /// The block id as a number, for sorting and comparing.
    #[serde(skip)]
    pub value: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detection: Option<Detection>,
    /// The entity this block is flashed to (`flash.blockTarget`), once a
    /// target ECU is known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// Why this file stops the run, if it does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// What the file holds, when it was checked as Intel HEX.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hex: Option<sovd_client::intel_hex::HexSummary>,
}

impl BlockFile {
    /// The block id was guessed from a hex part of the name, not from an
    /// explicit `0x`/`block` prefix or the configured pattern.
    #[must_use]
    pub fn guessed(&self) -> bool {
        self.detection == Some(Detection::HexPart)
    }
}

/// A folder or archive of hex files, mapped to blocks.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockSet {
    /// What was opened.
    pub source: PathBuf,
    pub archive: bool,
    /// Recognized files first in block order, then the rest.
    pub files: Vec<BlockFile>,
    /// Other files that were not considered (wrong extension, links in
    /// archives).
    pub ignored: Vec<String>,
    /// Blocks of `flash.expectedBlocks` that no file has.
    pub missing: Vec<String>,
    /// Everything that stops the run; empty = ready to flash.
    pub problems: Vec<String>,
    #[serde(skip)]
    unpacked: Option<tempfile::TempDir>,
}

/// What decides the mapping; built from [`FlashSettings`] and CLI options.
#[derive(Debug, Clone, Default)]
pub struct BlockRules {
    /// Regex with a `block` group or one group; `None` = built-in detection.
    pub pattern: Option<String>,
    /// Lower-case extensions without the dot; empty = `hex`.
    pub extensions: Vec<String>,
    pub expected: Vec<String>,
    /// Check `.hex` files as Intel HEX and look for overlapping addresses.
    pub validate_hex: bool,
}

impl BlockRules {
    #[must_use]
    pub fn from_settings(flash: &FlashSettings) -> Self {
        let pattern = flash.block_pattern.trim();
        Self {
            pattern: (!pattern.is_empty()).then(|| pattern.to_owned()),
            extensions: flash.block_extensions.clone(),
            expected: flash.expected_blocks.clone(),
            validate_hex: flash.validate_hex,
        }
    }

    fn wants(&self, path: &Path) -> bool {
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            return false;
        };
        if self.extensions.is_empty() {
            return ext.eq_ignore_ascii_case("hex");
        }
        self.extensions
            .iter()
            .any(|e| e.trim_start_matches('.').eq_ignore_ascii_case(ext))
    }
}

/// `0x1A`, `1a`, `001A` -> 26.
///
/// # Errors
/// Not 1 to 16 hex digits.
pub fn parse_block(text: &str) -> Result<u64, BlockSetError> {
    let t = text.trim();
    let digits = t
        .strip_prefix("0x")
        .or_else(|| t.strip_prefix("0X"))
        .unwrap_or(t);
    if digits.is_empty() || digits.len() > 16 {
        return Err(BlockSetError::BlockId(text.to_owned()));
    }
    u64::from_str_radix(digits, 16).map_err(|_| BlockSetError::BlockId(text.to_owned()))
}

/// 26 -> `0x1A` (at least two digits).
#[must_use]
pub fn block_label(value: u64) -> String {
    format!("0x{value:02X}")
}

fn is_hex(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// A strong candidate: `0x1A`, `block1A`, `blk1A`.
fn prefixed(part: &str) -> Option<u64> {
    let lower = part.to_ascii_lowercase();
    ["0x", "block", "blk"].iter().find_map(|p| {
        lower
            .strip_prefix(p)
            .filter(|rest| is_hex(rest) && rest.len() <= 16)
            .and_then(|rest| u64::from_str_radix(rest, 16).ok())
    })
}

/// Name parts that may be a block id: (text upper-cased, value, has a digit).
fn hex_parts(stem: &str) -> Vec<(String, u64, bool)> {
    stem.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|p| (2..=8).contains(&p.len()) && is_hex(p))
        .filter_map(|p| {
            let v = u64::from_str_radix(p, 16).ok()?;
            Some((
                p.to_ascii_uppercase(),
                v,
                p.chars().any(|c| c.is_ascii_digit()),
            ))
        })
        .collect()
}

fn stem(name: &str) -> &str {
    Path::new(name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(name)
}

/// The built-in detection over a whole set (it needs the other names to
/// drop parts they all share). One entry per name: the block or why not.
#[must_use]
pub fn detect_blocks(names: &[&str]) -> Vec<Result<(u64, Detection), String>> {
    let parts: Vec<Vec<(String, u64, bool)>> = names.iter().map(|n| hex_parts(stem(n))).collect();
    let shared =
        |text: &str| names.len() > 1 && parts.iter().all(|p| p.iter().any(|q| q.0 == text));
    names
        .iter()
        .zip(&parts)
        .map(|(name, cands)| {
            let stem = stem(name);
            let strong: Vec<u64> = stem
                .split(|c: char| !c.is_ascii_alphanumeric())
                .filter_map(prefixed)
                .collect();
            match strong.as_slice() {
                [one] => return Ok((*one, Detection::Prefixed)),
                [] => {}
                _ => return Err("several 0x… ids in the name".into()),
            }
            let left: Vec<&(String, u64, bool)> = cands.iter().filter(|c| !shared(&c.0)).collect();
            let with_digit: Vec<&(String, u64, bool)> =
                left.iter().copied().filter(|c| c.2).collect();
            match (with_digit.as_slice(), left.as_slice()) {
                ([one], _) | ([], [one]) => Ok((one.1, Detection::HexPart)),
                ([], []) => Err("no hex block id in the name".into()),
                ([], several) | (several, _) => Err(format!(
                    "several possible block ids ({})",
                    several
                        .iter()
                        .map(|c| c.0.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )),
            }
        })
        .collect()
}

/// The block id the regex finds in `name`.
fn pattern_block(re: &Regex, name: &str) -> Result<(u64, Detection), String> {
    let caps = re
        .captures(name)
        .ok_or_else(|| "does not match the block pattern".to_owned())?;
    let m = caps
        .name("block")
        .or_else(|| caps.get(1))
        .or_else(|| caps.get(0))
        .ok_or_else(|| "does not match the block pattern".to_owned())?;
    parse_block(m.as_str())
        .map(|v| (v, Detection::Pattern))
        .map_err(|_| format!("pattern matched {:?}, which is not hex", m.as_str()))
}

/// Checks Intel HEX files and flags any two whose addresses overlap.
fn check_hex(files: &mut [BlockFile]) {
    for f in files.iter_mut() {
        if !sovd_client::intel_hex::is_hex_name(&f.name) {
            continue;
        }
        match fs::read(&f.path) {
            Ok(bytes) => match sovd_client::intel_hex::validate(&bytes) {
                Ok(summary) => f.hex = Some(summary),
                Err(why) => {
                    f.problem
                        .get_or_insert_with(|| format!("not valid Intel HEX: {why}"));
                }
            },
            Err(e) => {
                f.problem.get_or_insert_with(|| format!("cannot read: {e}"));
            }
        }
    }
    let mut clashes: Vec<(usize, String)> = Vec::new();
    for (i, a) in files.iter().enumerate() {
        for (j, b) in files.iter().enumerate() {
            if i == j {
                continue;
            }
            if let (Some(x), Some(y)) = (&a.hex, &b.hex) {
                if x.overlaps(y) {
                    clashes.push((i, format!("addresses overlap with {}", b.name)));
                    break;
                }
            }
        }
    }
    for (i, why) in clashes {
        if let Some(f) = files.get_mut(i) {
            f.problem.get_or_insert(why);
        }
    }
}

impl BlockSet {
    /// Opens a folder or archive and maps its files to blocks.
    ///
    /// # Errors
    /// Not a folder or archive, an unsafe or unreadable archive, or a bad
    /// pattern. Mapping problems are not errors: they are in `problems`.
    pub fn open(path: &Path, rules: &BlockRules) -> Result<Self, BlockSetError> {
        let meta = fs::metadata(path).map_err(io_err(path))?;
        let (root, unpacked) = if meta.is_dir() {
            (path.to_owned(), None)
        } else if is_archive(path) {
            let dir = tempfile::Builder::new()
                .prefix("fft-blocks-")
                .tempdir()
                .map_err(io_err(path))?;
            unpack(path, dir.path())?;
            (dir.path().to_owned(), Some(dir))
        } else {
            return Err(BlockSetError::NotASet(path.to_owned()));
        };
        let mut found = Vec::new();
        let mut ignored = Vec::new();
        scan(&root, &root, 0, rules, &mut found, &mut ignored)?;
        let mut set = Self {
            source: path.to_owned(),
            archive: unpacked.is_some(),
            files: Vec::new(),
            ignored,
            missing: Vec::new(),
            problems: Vec::new(),
            unpacked,
        };
        if let Some(extra) = set.unpacked.as_ref().map(|d| d.path().join(LINKS_NOTE)) {
            if let Ok(text) = fs::read_to_string(&extra) {
                set.ignored.extend(text.lines().map(str::to_owned));
                let _ = fs::remove_file(extra);
            }
        }
        set.map(found, rules)?;
        Ok(set)
    }

    fn map(
        &mut self,
        found: Vec<(PathBuf, String, u64)>,
        rules: &BlockRules,
    ) -> Result<(), BlockSetError> {
        let names: Vec<String> = found
            .iter()
            .map(|(p, _, _)| {
                p.file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
            })
            .collect();
        let detected = match &rules.pattern {
            Some(p) => {
                let re = Regex::new(p).map_err(|e| BlockSetError::Pattern(e.to_string()))?;
                names.iter().map(|n| pattern_block(&re, n)).collect()
            }
            None => detect_blocks(&names.iter().map(String::as_str).collect::<Vec<_>>()),
        };
        let mut files: Vec<BlockFile> = found
            .into_iter()
            .zip(detected)
            .map(|((path, name, size), d)| {
                let (value, detection, problem) = match d {
                    Ok((v, how)) => (Some(v), Some(how), None),
                    Err(why) => (None, None, Some(why)),
                };
                BlockFile {
                    path,
                    name,
                    size,
                    block: value.map(block_label),
                    value,
                    detection,
                    target: None,
                    problem,
                    hex: None,
                }
            })
            .collect();
        if rules.validate_hex {
            check_hex(&mut files);
        }
        let mut count: BTreeMap<u64, usize> = BTreeMap::new();
        for v in files.iter().filter_map(|f| f.value) {
            let n = count.entry(v).or_default();
            *n = n.saturating_add(1);
        }
        for f in &mut files {
            if let Some(v) = f.value.filter(|v| count.get(v).copied().unwrap_or(0) > 1) {
                f.problem = Some(format!("block {} is in more than one file", block_label(v)));
            }
        }
        // Recognized files in block order, then the rest by name.
        files.sort_by(|a, b| match (a.value, b.value) {
            (Some(x), Some(y)) => x.cmp(&y).then_with(|| a.name.cmp(&b.name)),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => a.name.cmp(&b.name),
        });
        for e in &rules.expected {
            let v = parse_block(e)?;
            if !count.contains_key(&v) {
                self.missing.push(block_label(v));
            }
        }
        if files.is_empty() {
            self.problems.push(format!(
                "no {} files found",
                if rules.extensions.is_empty() {
                    ".hex".to_owned()
                } else {
                    rules
                        .extensions
                        .iter()
                        .map(|e| format!(".{}", e.trim_start_matches('.')))
                        .collect::<Vec<_>>()
                        .join(" / ")
                }
            ));
        }
        for f in &files {
            if let Some(p) = &f.problem {
                self.problems.push(format!("{}: {p}", f.name));
            }
        }
        if !self.missing.is_empty() {
            self.problems
                .push(format!("missing block {}", self.missing.join(", ")));
        }
        self.files = files;
        Ok(())
    }

    /// Files whose block id was guessed; worth a look before flashing.
    #[must_use]
    pub fn guessed(&self) -> Vec<&BlockFile> {
        self.files.iter().filter(|f| f.guessed()).collect()
    }

    /// Nothing stops the run.
    #[must_use]
    pub fn ready(&self) -> bool {
        self.problems.is_empty() && !self.files.is_empty()
    }

    /// Fills in each file's target: `template` (`flash.blockTarget`) with
    /// `{target}` = `ecu` and `{block}` = the block id without `0x`.
    pub fn assign(&mut self, ecu: &str, template: &str) {
        let template = if template.trim().is_empty() {
            "{target}"
        } else {
            template.trim()
        };
        for f in &mut self.files {
            f.target = f.value.map(|v| {
                template
                    .replace("{target}", ecu.trim())
                    .replace("{block}", &format!("{v:02X}"))
            });
        }
    }

    /// One batch step per block, in block order, named
    /// `<ecu> block 0x1A (<file>)` on the server. Call [`Self::assign`] first.
    #[must_use]
    pub fn plan(&self, ecu: &str) -> BatchPlan {
        let steps = self
            .files
            .iter()
            .filter_map(|f| {
                Some(BatchStep {
                    package: f.path.clone(),
                    target: f.target.clone()?,
                    expect_version: None,
                    signature_file: None,
                    update_name: Some(format!(
                        "{} block {} ({})",
                        ecu.trim(),
                        f.block.as_deref()?,
                        file_name(&f.path)
                    )),
                    options: StepOptions::default(),
                })
            })
            .collect();
        let source = file_name(&self.source);
        BatchPlan {
            name: Some(format!("{} blocks from {source}", ecu.trim())),
            continue_on_error: false,
            defaults: StepOptions::default(),
            steps,
        }
    }

    /// Where an archive was unpacked; `None` for folders.
    #[must_use]
    pub fn unpacked_dir(&self) -> Option<&Path> {
        self.unpacked.as_ref().map(tempfile::TempDir::path)
    }
}

fn file_name(p: &Path) -> String {
    p.file_name().map_or_else(
        || p.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// `.tar.gz`, `.tgz` or `.tar` by name.
#[must_use]
pub fn is_archive(path: &Path) -> bool {
    let name = file_name(path).to_ascii_lowercase();
    [".tar.gz", ".tgz", ".tar"]
        .iter()
        .any(|ext| name.ends_with(ext))
}

/// Hidden files, macOS resource forks (`._x.hex`) and `__MACOSX`.
fn skipped(name: &str) -> bool {
    name.starts_with('.') || name == "__MACOSX"
}

fn scan(
    root: &Path,
    dir: &Path,
    depth: usize,
    rules: &BlockRules,
    found: &mut Vec<(PathBuf, String, u64)>,
    ignored: &mut Vec<String>,
) -> Result<(), BlockSetError> {
    let mut entries: Vec<fs::DirEntry> = fs::read_dir(dir)
        .map_err(io_err(dir))?
        .collect::<Result<_, _>>()
        .map_err(io_err(dir))?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        if skipped(&name) {
            continue;
        }
        let path = entry.path();
        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        let meta = fs::metadata(&path).map_err(io_err(&path))?;
        if meta.is_dir() {
            if depth < MAX_DEPTH {
                scan(root, &path, depth.saturating_add(1), rules, found, ignored)?;
            }
        } else if meta.is_file() && rules.wants(&path) {
            found.push((path, rel, meta.len()));
        } else {
            ignored.push(rel);
        }
    }
    Ok(())
}

/// Links and special entries skipped while unpacking, one per line; read back
/// into `ignored` by [`BlockSet::open`].
const LINKS_NOTE: &str = ".fft-skipped";

/// A relative path with only normal parts, or `None`.
fn safe_path(p: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

/// Unpacks a (gzipped) tar into `dest`, refusing anything that could land
/// outside it.
///
/// # Errors
/// Unreadable archive, an absolute or `..` path, too many entries or bytes.
pub fn unpack(archive: &Path, dest: &Path) -> Result<(), BlockSetError> {
    let mut file = fs::File::open(archive).map_err(io_err(archive))?;
    let mut magic = [0u8; 2];
    let gz = file.read_exact(&mut magic).is_ok() && magic == [0x1f, 0x8b];
    let file = fs::File::open(archive).map_err(io_err(archive))?;
    let reader: Box<dyn Read> = if gz {
        Box::new(flate2::read::GzDecoder::new(file))
    } else {
        Box::new(file)
    };
    let mut tar = tar::Archive::new(reader);
    let mut total: u64 = 0;
    let mut skipped_links = Vec::new();
    let entries = tar.entries().map_err(io_err(archive))?;
    for (n, entry) in entries.enumerate() {
        if n >= MAX_ENTRIES {
            return Err(BlockSetError::Unsafe(format!(
                "more than {MAX_ENTRIES} entries"
            )));
        }
        let mut entry = entry.map_err(io_err(archive))?;
        let raw = entry.path().map_err(io_err(archive))?.into_owned();
        let kind = entry.header().entry_type();
        if kind.is_pax_global_extensions()
            || kind.is_pax_local_extensions()
            || kind.is_gnu_longname()
            || kind.is_gnu_longlink()
        {
            continue;
        }
        let Some(rel) = safe_path(&raw) else {
            if kind.is_dir() && raw.components().all(|c| matches!(c, Component::CurDir)) {
                continue;
            }
            return Err(BlockSetError::Unsafe(format!(
                "entry {} leaves the archive folder",
                raw.display()
            )));
        };
        let out = dest.join(&rel);
        if kind.is_dir() {
            fs::create_dir_all(&out).map_err(io_err(&out))?;
            continue;
        }
        if !(kind.is_file() || kind.is_contiguous()) {
            skipped_links.push(format!(
                "{} (link or special file, not unpacked)",
                rel.display()
            ));
            continue;
        }
        let size = entry.header().size().map_err(io_err(archive))?;
        total = total.saturating_add(size);
        if total > MAX_UNPACKED_BYTES {
            return Err(BlockSetError::Unsafe(format!(
                "more than {} GiB unpacked",
                MAX_UNPACKED_BYTES / 1024 / 1024 / 1024
            )));
        }
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).map_err(io_err(parent))?;
        }
        // A file may not replace a directory or follow a link we created.
        if fs::symlink_metadata(&out).is_ok() {
            return Err(BlockSetError::Unsafe(format!(
                "entry {} appears twice",
                rel.display()
            )));
        }
        let mut w = fs::File::create(&out).map_err(io_err(&out))?;
        io::copy(&mut (&mut entry).take(size), &mut w).map_err(io_err(&out))?;
    }
    if !skipped_links.is_empty() {
        let note = dest.join(LINKS_NOTE);
        fs::write(&note, skipped_links.join("\n")).map_err(io_err(&note))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;

    fn detect(names: &[&str]) -> Vec<Option<u64>> {
        detect_blocks(names)
            .into_iter()
            .map(|r| r.ok().map(|(v, _)| v))
            .collect()
    }

    #[test]
    fn finds_prefixed_ids() {
        assert_eq!(
            detect(&[
                "ECU_0x01_boot.hex",
                "ECU_0X1A_app.hex",
                "blk2F.hex",
                "ECU-Block40-cal.hex"
            ]),
            vec![Some(1), Some(0x1A), Some(0x2F), Some(0x40)]
        );
    }

    #[test]
    fn finds_the_one_hex_part_and_drops_shared_parts() {
        // `20241201` is in every name, so it is not the block.
        assert_eq!(
            detect(&[
                "BCM_20241201_01.hex",
                "BCM_20241201_02.hex",
                "BCM_20241201_1A.hex",
                "BCM_20241201_FF.hex",
                "BCM_20241201_C0.hex",
            ]),
            vec![Some(1), Some(2), Some(0x1A), Some(0xFF), Some(0xC0)]
        );
        assert_eq!(detect(&["1A.hex"]), vec![Some(0x1A)]);
        // Words like CAFE lose to a part with a digit.
        assert_eq!(detect(&["cafe_0040.hex"]), vec![Some(0x40)]);
    }

    #[test]
    fn flags_names_without_or_with_several_ids() {
        let r = detect_blocks(&["readme_app.hex", "x_12_34.hex", "a_0x1_0x2.hex"]);
        assert!(r[0].as_ref().unwrap_err().contains("no hex block id"));
        assert!(r[1].as_ref().unwrap_err().contains("12, 34"));
        assert!(r[2].as_ref().unwrap_err().contains("several 0x"));
        // `12` is in both names, so only 34 and 35 are left.
        assert_eq!(
            detect(&["x_12_34.hex", "y_12_35.hex"]),
            vec![Some(0x34), Some(0x35)]
        );
    }

    #[test]
    fn parses_and_labels_block_ids() {
        assert_eq!(parse_block("0x1a").unwrap(), 26);
        assert_eq!(parse_block("001A").unwrap(), 26);
        assert!(parse_block("zz").is_err());
        assert!(parse_block("").is_err());
        assert_eq!(block_label(1), "0x01");
        assert_eq!(block_label(0x1234), "0x1234");
    }

    fn write(dir: &Path, name: &str) {
        let p = dir.join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, hex_for(name)).unwrap();
    }

    /// A valid Intel HEX file with one data byte at an address taken from
    /// `name`, so different names rarely overlap.
    fn hex_for(name: &str) -> String {
        let addr = name
            .bytes()
            .fold(7u16, |a, b| a.wrapping_mul(31).wrapping_add(u16::from(b)));
        let [hi, lo] = addr.to_be_bytes();
        let rec = [1u8, hi, lo, 0, 0x42];
        let sum = rec.iter().fold(0u8, |a, b| a.wrapping_add(*b));
        let mut line = String::from(":");
        for b in rec.iter().chain(std::iter::once(&0u8.wrapping_sub(sum))) {
            let _ = std::fmt::Write::write_fmt(&mut line, format_args!("{b:02X}"));
        }
        format!("{line}\n:00000001FF\n")
    }

    #[test]
    fn flags_invalid_hex_and_overlaps() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("b_0x01.hex"),
            ":0400000001020304F2\n:00000001FF\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("b_0x02.hex"),
            ":0400020001020304F0\n:00000001FF\n",
        )
        .unwrap();
        fs::write(dir.path().join("b_0x03.hex"), ":0400100001020304E2\n").unwrap();
        let set = BlockSet::open(dir.path(), &rules()).unwrap();
        assert!(!set.ready());
        let problems = set.problems.join("; ");
        assert!(
            problems.contains("addresses overlap with b_0x02.hex"),
            "{problems}"
        );
        assert!(
            problems.contains("b_0x03.hex: not valid Intel HEX"),
            "{problems}"
        );
        let off = BlockRules {
            validate_hex: false,
            ..rules()
        };
        assert!(BlockSet::open(dir.path(), &off).unwrap().ready());
    }

    fn rules() -> BlockRules {
        BlockRules::from_settings(&FlashSettings::default())
    }

    #[test]
    fn opens_a_folder_in_block_order() {
        let dir = tempfile::tempdir().unwrap();
        for n in [
            "ECU_0x03.hex",
            "ECU_0x01.hex",
            "ECU_0x02.HEX",
            "notes.txt",
            "._ECU_0x01.hex",
        ] {
            write(dir.path(), n);
        }
        let mut set = BlockSet::open(dir.path(), &rules()).unwrap();
        assert!(set.ready(), "{:?}", set.problems);
        assert!(!set.archive);
        let blocks: Vec<_> = set.files.iter().map(|f| f.block.clone().unwrap()).collect();
        assert_eq!(blocks, ["0x01", "0x02", "0x03"]);
        assert_eq!(set.ignored, ["notes.txt"]);
        set.assign("bcm", "{target}");
        let plan = set.plan("bcm");
        assert_eq!(plan.steps.len(), 3);
        assert_eq!(plan.steps[0].target, "bcm");
        assert_eq!(
            plan.steps[0].update_name.as_deref(),
            Some("bcm block 0x01 (ECU_0x01.hex)")
        );
        set.assign("bcm", "bcm-{block}");
        assert_eq!(set.files[2].target.as_deref(), Some("bcm-03"));
    }

    #[test]
    fn reports_duplicates_unrecognized_and_missing_blocks() {
        let dir = tempfile::tempdir().unwrap();
        for n in ["a_0x01.hex", "b_0x01.hex", "readme.hex"] {
            write(dir.path(), n);
        }
        let mut r = rules();
        r.expected = vec!["01".into(), "02".into()];
        let set = BlockSet::open(dir.path(), &r).unwrap();
        assert!(!set.ready());
        assert_eq!(set.missing, ["0x02"]);
        let text = set.problems.join("\n");
        assert!(
            text.contains("block 0x01 is in more than one file"),
            "{text}"
        );
        assert!(text.contains("readme.hex: no hex block id"), "{text}");
        assert!(text.contains("missing block 0x02"), "{text}");
        // The unrecognized file sorts last.
        assert_eq!(set.files[2].name, "readme.hex");
    }

    #[test]
    fn a_custom_pattern_replaces_detection() {
        let dir = tempfile::tempdir().unwrap();
        for n in ["FW_B10_2024.hex", "FW_B20_2024.hex"] {
            write(dir.path(), n);
        }
        let mut r = rules();
        r.pattern = Some("_B(?P<block>[0-9A-F]{2})_".into());
        let set = BlockSet::open(dir.path(), &r).unwrap();
        assert!(set.ready(), "{:?}", set.problems);
        assert_eq!(set.files[1].block.as_deref(), Some("0x20"));
        assert_eq!(set.files[1].detection, Some(Detection::Pattern));
        r.pattern = Some("(".into());
        assert!(matches!(
            BlockSet::open(dir.path(), &r),
            Err(BlockSetError::Pattern(_))
        ));
    }

    fn tar_gz(path: &Path, entries: &[(&str, &[u8])]) {
        let f = fs::File::create(path).unwrap();
        let gz = flate2::write::GzEncoder::new(f, flate2::Compression::default());
        let mut b = tar::Builder::new(gz);
        for (name, data) in entries {
            let mut h = tar::Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(0o644);
            h.set_entry_type(tar::EntryType::Regular);
            // set_path refuses `..`; write the raw name to test unsafe archives.
            let bytes = name.as_bytes();
            h.as_old_mut().name[..bytes.len()].copy_from_slice(bytes);
            h.set_cksum();
            b.append(&h, *data).unwrap();
        }
        b.into_inner().unwrap().finish().unwrap();
    }

    #[test]
    fn opens_a_tar_gz_with_a_top_folder() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("release.tar.gz");
        tar_gz(
            &archive,
            &[
                (
                    "release/ECU_0x02.hex",
                    b":0400000001020304F2\n:00000001FF\n",
                ),
                (
                    "release/ECU_0x01.hex",
                    b":0400040001020304EE\n:00000001FF\n",
                ),
                ("release/._ECU_0x01.hex", b"junk"),
            ],
        );
        let set = BlockSet::open(&archive, &rules()).unwrap();
        assert!(set.archive);
        assert!(set.ready(), "{:?}", set.problems);
        assert_eq!(set.files[0].name, "release/ECU_0x01.hex");
        let unpacked = set.unpacked_dir().unwrap().to_owned();
        assert!(set.files[0].path.starts_with(&unpacked));
        drop(set);
        assert!(!unpacked.exists(), "the unpacked folder goes with the set");
    }

    #[test]
    fn refuses_archives_that_escape() {
        let dir = tempfile::tempdir().unwrap();
        for bad in [
            "../evil_0x01.hex",
            "/tmp/evil_0x01.hex",
            "a/../../evil_0x01.hex",
        ] {
            let archive = dir.path().join("bad.tgz");
            tar_gz(&archive, &[(bad, b"x")]);
            let e = BlockSet::open(&archive, &rules()).unwrap_err();
            assert!(matches!(e, BlockSetError::Unsafe(_)), "{bad}: {e}");
        }
        assert!(!dir.path().parent().unwrap().join("evil_0x01.hex").exists());
    }

    #[test]
    fn skips_links_in_archives() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("links.tar");
        let f = fs::File::create(&archive).unwrap();
        let mut b = tar::Builder::new(f);
        let mut h = tar::Header::new_gnu();
        h.set_entry_type(tar::EntryType::Symlink);
        h.set_size(0);
        b.append_link(&mut h, "x_0x05.hex", "/etc/passwd").unwrap();
        let mut h = tar::Header::new_gnu();
        h.set_size(3);
        h.set_entry_type(tar::EntryType::Regular);
        b.append_data(&mut h, "x_0x01.hex", &b"abc"[..]).unwrap();
        b.into_inner().unwrap();
        let set = BlockSet::open(&archive, &rules()).unwrap();
        assert_eq!(set.files.len(), 1);
        assert!(
            set.ignored[0].starts_with("x_0x05.hex (link"),
            "{:?}",
            set.ignored
        );
    }

    #[test]
    fn refuses_other_files() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "one.zip");
        assert!(matches!(
            BlockSet::open(&dir.path().join("one.zip"), &rules()),
            Err(BlockSetError::NotASet(_))
        ));
    }
}
