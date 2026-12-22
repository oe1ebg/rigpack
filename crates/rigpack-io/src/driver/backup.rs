//! The backup files on disk: the native pump's store (SPEC G3, R10).
//!
//! The session core names the backup `<pack id>-<sha256>.img` with a JSON sidecar `<pack id>-<sha256>.json` (pack id,
//! model, firmware, size, sha256, rigpack version) and asks the pump to store both before the write session opens
//! ([`super::rules`], [`super::step::Step::Store`]). The pump stores each file here: written new and flushed to disk;
//! a file of that name that exists with the same content is kept; one with other content is never overwritten. The
//! core turns the answer into `backup-exists-different` or `backup-io`.
//!
//! Before any open, the core asks the pump whether the backup folder is usable ([`super::step::Step::Folder`]). The
//! native pump answers with [`probe_dir`]: the folder must exist and accept a file, which is proven by writing and
//! removing a probe file (SPEC R10.11). The CLI proves its folder with the same function.
//!
//! A saved backup is a [`super::SavedBackup`]. It has no public constructor: the core's backup save is the only way to
//! one, and a write-path session ([`super::run_session`]) needs one.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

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

/// The counter that makes each probe file name of this process unique.
static PROBE: AtomicU64 = AtomicU64::new(0);

/// Prove that `dir` is an existing directory that accepts a file (SPEC R10.11).
///
/// Writes a small probe file `.rigpack-probe-<pid>-<n>` (a name that a stored backup `<pack id>-<sha256>.img` or
/// `.json` never has), flushes it and removes it again. The probe file is removed on every path, also when the write
/// fails. An error means the folder is missing or does not accept files.
pub fn probe_dir(dir: &Path) -> std::io::Result<()> {
    if !dir.is_dir() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "not an existing directory",
        ));
    }
    let n = PROBE.fetch_add(1, Ordering::Relaxed);
    let probe = dir.join(format!(".rigpack-probe-{}-{n}", std::process::id()));
    let written = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .and_then(|mut f| f.write_all(b"rigpack probe").and_then(|()| f.sync_all()));
    let created = written.is_ok() || probe.exists();
    let removed = if created {
        fs::remove_file(&probe)
    } else {
        Ok(())
    };
    written.and(removed)
}
