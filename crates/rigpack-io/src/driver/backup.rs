//! The backup file and its sidecar.
//!
//! The backup is saved as `<pack id>-<sha256>.img` with a JSON sidecar `<pack id>-<sha256>.json` (pack id, model,
//! firmware, size, sha256, rigpack version). The pack id is the pack type's [`rigpack_proto::GatePack::ID`]; an id
//! that is not a lower-case dotted key (`[a-z0-9]+(\.[a-z0-9]+)*`) is refused before anything is opened, so it
//! cannot name a path outside the backup directory. Both files are written and flushed to disk before the write
//! session opens. A file of that name that exists with the same content is kept; one with other content is never
//! overwritten.
//!
//! A saved backup is a [`SavedBackup`]. Its constructor is private: this save is the only way to one, and a
//! write-path session ([`super::run_session`]) needs one.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use rigpack_codec::format::walker::sha256_hex;
use rigpack_proto::{Identity, ProtoError};
use serde_json::json;

use crate::error::DriverError;

/// A backup the kit saved: its two files and its SHA-256. Only the kit's backup save creates one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedBackup {
    image: PathBuf,
    sidecar: PathBuf,
    sha256: String,
}

impl SavedBackup {
    /// The image file.
    pub fn image(&self) -> &Path {
        &self.image
    }

    /// The JSON sidecar.
    pub fn sidecar(&self) -> &Path {
        &self.sidecar
    }

    /// The SHA-256 of the backup, hex.
    pub fn sha256(&self) -> &str {
        &self.sha256
    }

    /// The parts, for the driver's results.
    pub(crate) fn into_parts(self) -> (PathBuf, PathBuf, String) {
        (self.image, self.sidecar, self.sha256)
    }
}

/// Refuse a pack id that is not a lower-case dotted key: `[a-z0-9]+(\.[a-z0-9]+)*`.
pub(crate) fn check_id(id: &str) -> Result<(), DriverError> {
    let key = id.split('.').all(|part| {
        !part.is_empty() && part.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9'))
    });
    if key {
        Ok(())
    } else {
        Err(DriverError::Pack(ProtoError::Spec {
            step: "id".to_string(),
            message: format!("the pack id {id:?} is not a lower-case dotted key"),
        }))
    }
}

/// Save `backup` of a radio of `identity` in `dir`, named with the pack id `pack_id`.
pub(crate) fn save(
    dir: &Path,
    pack_id: &str,
    identity: &Identity,
    backup: &[u8],
) -> Result<SavedBackup, DriverError> {
    check_id(pack_id)?;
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
        .map(|()| SavedBackup {
            image,
            sidecar,
            sha256,
        })
}

/// Write `bytes` to a new file at `path` and flush it to disk; keep an existing equal file; refuse a different one.
pub(crate) fn store(path: &Path, bytes: &[u8]) -> Result<(), DriverError> {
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
