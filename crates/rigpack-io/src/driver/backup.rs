//! The backup files on disk: the native pump's store (SPEC G3, R10).
//!
//! The session core names the backup `<pack id>-<sha256>.img` with a JSON sidecar `<pack id>-<sha256>.json` (pack id,
//! model, firmware, size, sha256, rigpack version) and asks the pump to store both before the write session opens
//! ([`super::rules`], [`super::step::Step::Store`]). The pump stores each file here: written new and flushed to disk;
//! a file of that name that exists with the same content is kept; one with other content is never overwritten. The
//! core turns the answer into `backup-exists-different` or `backup-io`.
//!
//! A saved backup is a [`super::SavedBackup`]. It has no public constructor: the core's backup save is the only way to
//! one, and a write-path session ([`super::run_session`]) needs one.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use super::step::StoreFailure;

/// Write `bytes` to a new file at `path` and flush it to disk; keep an existing equal file; refuse a different one.
pub(crate) fn store(path: &Path, bytes: &[u8]) -> Result<(), StoreFailure> {
    match fs::read(path) {
        Ok(existing) if existing == bytes => Ok(()),
        Ok(_) => Err(StoreFailure::Different),
        Err(_) => OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .and_then(|mut f| f.write_all(bytes).and_then(|()| f.sync_all()))
            .map_err(StoreFailure::Io),
    }
}
