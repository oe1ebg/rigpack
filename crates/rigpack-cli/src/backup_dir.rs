//! The folder of the backups (SPEC R13, R10, G3; ADR 0022). A live write and every read store a full backup in the
//! folder the user names with `--backup-dir` or, without one, in the product's default backup folder:
//! `<data base of the user>/<product name>/backups`. The data base is located by hand, per OS, with no crate:
//!
//! * macOS: `$HOME/Library/Application Support`;
//! * other unix: `$XDG_DATA_HOME` when it is set, not empty and absolute, else `$HOME/.local/share`;
//! * Windows: `%APPDATA%`.
//!
//! A missing, empty or relative `HOME` or `APPDATA` is an error and never a reason to fall back to another place.
//! This is the one file of the crate that reads the process environment, and only the three standard variables
//! that locate the user's folder. They select no pack, spec, allowlist, gate or transport.
//!
//! [`prepare`] makes the folder ready before anything is opened: it creates it when it is missing (mode 0700 on unix
//! for a folder it creates) and proves that it accepts a file. Every failure names the folder and `--backup-dir`.

use std::path::{Path, PathBuf};

use rigpack_io::backup_dir::{data_base, default_backup_dir, Os};

use crate::RadioIo;

/// The value of one of the three variables that locate the user's folder, as `var("HOME")`, `var("XDG_DATA_HOME")` and
/// `var("APPDATA")` ask for them; any other name is unknown. The rules that use them are rigpack-io's.
fn system_var(name: &str) -> Option<String> {
    if matches!(name, "HOME" | "XDG_DATA_HOME" | "APPDATA") {
        std::env::var_os(name).and_then(|v| v.into_string().ok())
    } else {
        None
    }
}

/// The data base of the user on this machine, from the real environment; the rules live in
/// `rigpack_io::backup_dir`.
pub(crate) fn system_data_base() -> Result<PathBuf, String> {
    data_base(Os::current(), &system_var).map(PathBuf::from)
}

/// The default backup folder of `product` under `base`: `base/<product>/backups`.
fn default_dir(product: &str, base: &Path) -> Result<PathBuf, String> {
    let base = base.to_str().ok_or_else(|| {
        "the data folder of the user is not valid text; name a folder with --backup-dir".to_owned()
    })?;
    default_backup_dir(Os::current(), product, base).map(PathBuf::from)
}

/// The folder for a backup: `over` (the `--backup-dir` value) or the product's default folder under the data base
/// that `io` supplies (through its default folder function). Nothing is created.
pub(crate) fn resolve(
    io: &mut RadioIo,
    product: &str,
    over: Option<&str>,
) -> Result<PathBuf, String> {
    match over {
        Some("") => Err("--backup-dir is empty".to_owned()),
        Some(d) => Ok(PathBuf::from(d)),
        None => {
            let base = (io.data_base)()?;
            default_dir(product, &base)
        }
    }
}

/// Create `dir` when it is missing (mode 0700 on unix; an existing folder keeps its mode) and prove that it accepts a
/// file: a small probe file is written and removed.
pub(crate) fn ready(dir: &Path) -> Result<(), String> {
    let fail = |what: &str| {
        format!(
            "the backup folder {} {what}; free it or name another folder with --backup-dir",
            dir.display()
        )
    };
    if dir.exists() && !dir.is_dir() {
        return Err(fail("is not a folder"));
    }
    if !dir.is_dir() {
        create(dir).map_err(|e| fail(&format!("cannot be created ({e})")))?;
    }
    let probe = dir.join(format!(".rigpack-probe-{}", std::process::id()));
    std::fs::write(&probe, b"")
        .and_then(|()| std::fs::remove_file(&probe))
        .map_err(|e| fail(&format!("does not accept files ({e})")))
}

#[cfg(unix)]
fn create(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

#[cfg(not(unix))]
fn create(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}

/// The folder for a backup, resolved and ready: what a live write and a read pass to the driver.
pub(crate) fn prepare(
    io: &mut RadioIo,
    product: &str,
    over: Option<&str>,
) -> Result<PathBuf, String> {
    let dir = resolve(io, product, over)?;
    ready(&dir)?;
    Ok(dir)
}

#[cfg(test)]
#[path = "backup_dir_tests.rs"]
mod tests;
