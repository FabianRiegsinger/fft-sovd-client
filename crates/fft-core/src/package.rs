//! What a package file holds, for the confirm step before flashing (app)
//! and `fft-sovd flash --dry-run`.

use std::path::Path;

use serde::Serialize;
use sha2::{Digest, Sha256};
use sovd_client::intel_hex::{self, HexSummary};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageInfo {
    pub name: String,
    pub size: u64,
    /// Lowercase hex SHA-256, as sent in the manifest by default.
    pub sha256: String,
    /// Set for `.hex` / `.ihex` / `.ihx` files that are valid Intel HEX.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hex: Option<HexSummary>,
    /// Why a `.hex` file is not valid Intel HEX.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hex_error: Option<String>,
}

/// Reads `path` once: size, hash and, for HEX files, the Intel HEX check.
///
/// # Errors
/// The file cannot be read.
pub fn inspect(path: &Path) -> std::io::Result<PackageInfo> {
    let bytes = std::fs::read(path)?;
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let (hex, hex_error) = if intel_hex::is_hex_name(&name) {
        match intel_hex::validate(&bytes) {
            Ok(s) => (Some(s), None),
            Err(e) => (None, Some(e)),
        }
    } else {
        (None, None)
    };
    Ok(PackageInfo {
        name,
        size: bytes.len() as u64,
        sha256: sovd_client::updates::hex_lower(&Sha256::digest(&bytes)),
        hex,
        hex_error,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn inspects_hex_and_binary_files() {
        let dir = tempfile::tempdir().unwrap();
        let good = dir.path().join("a.hex");
        std::fs::write(&good, ":0400000001020304F2\n:00000001FF\n").unwrap();
        let info = inspect(&good).unwrap();
        assert_eq!(info.size, 32);
        assert_eq!(info.sha256.len(), 64);
        assert_eq!(info.hex.unwrap().data_bytes, 4);
        let bad = dir.path().join("b.hex");
        std::fs::write(&bad, "junk").unwrap();
        assert!(inspect(&bad).unwrap().hex_error.is_some());
        let bin = dir.path().join("c.bin");
        std::fs::write(&bin, [0u8; 3]).unwrap();
        let info = inspect(&bin).unwrap();
        assert!(info.hex.is_none() && info.hex_error.is_none());
    }
}
