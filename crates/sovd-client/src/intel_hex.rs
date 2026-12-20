//! Checks that a file is well-formed Intel HEX before it is flashed.
//!
//! Every record must start with `:`, be valid hex, have the length its byte
//! count says and a correct checksum. The file must end with one EOF record,
//! and no two data records may write the same address. The file is not
//! converted: packages are uploaded as they are.

use serde::Serialize;

/// What a valid file holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HexSummary {
    /// Lowest address written.
    pub start: u32,
    /// One past the highest address written.
    pub end: u32,
    /// Data bytes in all data records.
    pub data_bytes: u64,
    /// Number of records, the EOF record included.
    pub records: u64,
    /// Address ranges written, merged and sorted, as `[start, end)`.
    #[serde(skip)]
    pub ranges: Vec<(u32, u32)>,
}

impl HexSummary {
    /// `0x08000000-0x0801FFFF`
    #[must_use]
    pub fn span(&self) -> String {
        format!("0x{:08X}-0x{:08X}", self.start, self.end.saturating_sub(1))
    }

    /// `true` when any address range of `self` overlaps one of `other`.
    #[must_use]
    pub fn overlaps(&self, other: &Self) -> bool {
        self.ranges
            .iter()
            .any(|a| other.ranges.iter().any(|b| a.0 < b.1 && b.0 < a.1))
    }
}

/// File extensions treated as Intel HEX.
#[must_use]
pub fn is_hex_name(name: &str) -> bool {
    std::path::Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| {
            ["hex", "ihex", "ihx"]
                .iter()
                .any(|x| e.eq_ignore_ascii_case(x))
        })
}

fn decode(line: &str) -> Option<Vec<u8>> {
    if !line.len().is_multiple_of(2) {
        return None;
    }
    (0..line.len())
        .step_by(2)
        .map(|i| {
            line.get(i..i.checked_add(2)?)
                .and_then(|p| u8::from_str_radix(p, 16).ok())
        })
        .collect()
}

/// Sorts and joins adjacent ranges.
///
/// # Errors
/// The first address that two ranges both write.
fn merge(mut ranges: Vec<(u32, u32)>) -> Result<Vec<(u32, u32)>, String> {
    ranges.sort_unstable();
    let mut merged: Vec<(u32, u32)> = Vec::with_capacity(ranges.len());
    for (s, e) in ranges {
        match merged.last_mut() {
            Some(last) if s < last.1 => {
                return Err(format!("address 0x{s:08X} is written more than once"));
            }
            Some(last) if s == last.1 => last.1 = e,
            _ => merged.push((s, e)),
        }
    }
    Ok(merged)
}

/// Checks `data` as Intel HEX.
///
/// # Errors
/// The first problem found, with its line number.
pub fn validate(data: &[u8]) -> Result<HexSummary, String> {
    let text = std::str::from_utf8(data).map_err(|_| "not a text file".to_owned())?;
    let mut base: u32 = 0;
    let mut ranges: Vec<(u32, u32)> = Vec::new();
    let mut data_bytes: u64 = 0;
    let mut records: u64 = 0;
    let mut eof_line: Option<usize> = None;
    for (i, raw) in text.lines().enumerate() {
        let n = i.saturating_add(1);
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(at) = eof_line {
            return Err(format!(
                "line {n}: data after the end-of-file record on line {at}"
            ));
        }
        let body = line
            .strip_prefix(':')
            .ok_or_else(|| format!("line {n}: does not start with ':'"))?;
        let bytes = decode(body).ok_or_else(|| format!("line {n}: not valid hex"))?;
        let [count, hi, lo, kind, ..] = bytes[..] else {
            return Err(format!("line {n}: record too short"));
        };
        let count = usize::from(count);
        if bytes.len() != count.saturating_add(5) {
            return Err(format!(
                "line {n}: byte count says {count} data bytes, the record has {}",
                bytes.len().saturating_sub(5)
            ));
        }
        let sum = bytes.iter().fold(0u8, |a, b| a.wrapping_add(*b));
        if sum != 0 {
            return Err(format!("line {n}: checksum mismatch"));
        }
        records = records.saturating_add(1);
        let payload = bytes
            .get(4..4usize.saturating_add(count))
            .unwrap_or_default();
        let offset = u32::from(u16::from_be_bytes([hi, lo]));
        match kind {
            0x00 => {
                if count == 0 {
                    continue;
                }
                let start = base
                    .checked_add(offset)
                    .ok_or_else(|| format!("line {n}: address beyond 4 GiB"))?;
                let len = u32::try_from(count).unwrap_or(u32::MAX);
                let end = start
                    .checked_add(len)
                    .ok_or_else(|| format!("line {n}: address beyond 4 GiB"))?;
                ranges.push((start, end));
                data_bytes = data_bytes.saturating_add(count as u64);
            }
            0x01 => {
                if count != 0 {
                    return Err(format!("line {n}: end-of-file record carries data"));
                }
                eof_line = Some(n);
            }
            0x02 | 0x04 => {
                let [a, b] = payload[..] else {
                    return Err(format!("line {n}: address record needs 2 data bytes"));
                };
                let v = u32::from(u16::from_be_bytes([a, b]));
                base = if kind == 0x02 { v << 4 } else { v << 16 };
            }
            0x03 | 0x05 => {
                if count != 4 {
                    return Err(format!("line {n}: start address record needs 4 data bytes"));
                }
            }
            other => return Err(format!("line {n}: unknown record type {other:02X}")),
        }
    }
    if eof_line.is_none() {
        return Err("no end-of-file record (:00000001FF); the file may be cut off".into());
    }
    if ranges.is_empty() {
        return Err("no data records".into());
    }
    let merged = merge(ranges)?;
    let start = merged.first().map_or(0, |r| r.0);
    let end = merged.last().map_or(0, |r| r.1);
    Ok(HexSummary {
        start,
        end,
        data_bytes,
        records,
        ranges: merged,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = ":020000040800F2\n:0400000001020304F2\n:04000400AABBCCDDEA\n:00000001FF\n";

    #[test]
    fn accepts_a_valid_file() {
        let s = validate(GOOD.as_bytes()).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(s.start, 0x0800_0000);
        assert_eq!(s.end, 0x0800_0008);
        assert_eq!(s.data_bytes, 8);
        assert_eq!(s.records, 4);
        assert_eq!(s.ranges, vec![(0x0800_0000, 0x0800_0008)]);
        assert_eq!(s.span(), "0x08000000-0x08000007");
    }

    #[test]
    fn accepts_crlf_and_lowercase() {
        let crlf = GOOD.to_ascii_lowercase().replace('\n', "\r\n");
        assert!(validate(crlf.as_bytes()).is_ok());
    }

    #[test]
    fn rejects_bad_checksum() {
        let bad = GOOD.replace("01020304F2", "01020304F3");
        let e = validate(bad.as_bytes()).unwrap_err();
        assert!(e.contains("line 2") && e.contains("checksum"), "{e}");
    }

    #[test]
    fn rejects_missing_eof() {
        let cut = GOOD.replace(":00000001FF\n", "");
        assert!(validate(cut.as_bytes())
            .unwrap_err()
            .contains("end-of-file"));
    }

    #[test]
    fn rejects_overlap_and_garbage() {
        let dup = ":0400000001020304F2\n:0400020001020304F0\n:00000001FF\n";
        assert!(validate(dup.as_bytes())
            .unwrap_err()
            .contains("more than once"));
        assert!(validate(b"\x00\x01binary").is_err());
        assert!(validate(b"hello\n").unwrap_err().contains("':'"));
        assert!(validate(b":0400000001020304\n:00000001FF\n")
            .unwrap_err()
            .contains("byte count"));
        let after = format!("{GOOD}:0400000001020304F2\n");
        assert!(validate(after.as_bytes())
            .unwrap_err()
            .contains("after the end-of-file"));
    }

    #[test]
    fn overlaps_between_files() {
        let a = validate(b":0400000001020304F2\n:00000001FF\n").unwrap_or_else(|e| panic!("{e}"));
        let b = validate(b":0400020001020304F0\n:00000001FF\n").unwrap_or_else(|e| panic!("{e}"));
        let c = validate(b":0400040001020304EE\n:00000001FF\n").unwrap_or_else(|e| panic!("{e}"));
        assert!(a.overlaps(&b));
        assert!(!a.overlaps(&c));
    }

    #[test]
    fn hex_names() {
        assert!(is_hex_name("b01.HEX"));
        assert!(is_hex_name("x.ihex"));
        assert!(!is_hex_name("x.bin"));
    }
}
