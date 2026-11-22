//! The backup file and its sidecar.
//!
//! The backup is saved as `<pack id>-<sha256>.img` with a JSON sidecar `<pack id>-<sha256>.json` (pack id, model,
//! firmware, size, sha256, rigpack version). Both are written and flushed to disk before the write session opens.
//! A file of that name that exists with the same content is kept; one with other content is never overwritten.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use rigpack_codec::format::walker::sha256_hex;
use rigpack_proto::Identity;
use serde_json::json;

use crate::error::DriverError;

/// The files of a saved backup.
pub(crate) struct Saved {
    pub(crate) image: PathBuf,
    pub(crate) sidecar: PathBuf,
    pub(crate) sha256: String,
}

/// Save `backup` of a radio of `identity` in `dir`.
pub(crate) fn save(
    dir: &Path,
    pack_id: &str,
    identity: &Identity,
    backup: &[u8],
) -> Result<Saved, DriverError> {
    let sha256 = sha256_hex(backup);
    let stem = format!("{pack_id}-{sha256}");
    let image = dir.join(format!("{stem}.img"));
    let sidecar = dir.join(format!("{stem}.json"));
    let meta = json!({
        "pack": pack_id,
        "model": identity.model,
        "firmware": identity.firmware,
        "size": backup.len(),
        "sha256": sha256,
        "rigpack_version": env!("CARGO_PKG_VERSION"),
    });
    store(&image, backup)
        .and_then(|()| store(&sidecar, format!("{meta:#}\n").as_bytes()))
        .map(|()| Saved {
            image,
            sidecar,
            sha256,
        })
}

/// Write `bytes` to a new file at `path` and flush it to disk; keep an existing equal file; refuse a different one.
fn store(path: &Path, bytes: &[u8]) -> Result<(), DriverError> {
    match fs::read(path) {
        Ok(existing) if existing == bytes => Ok(()),
        Ok(_) => Err(DriverError::BackupExistsDifferent {
            path: path.to_path_buf(),
        }),
        Err(_) => OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .and_then(|mut f| f.write_all(bytes).and_then(|()| f.sync_all()))
            .map_err(|source| DriverError::BackupIo {
                path: path.to_path_buf(),
                source,
            }),
    }
}
