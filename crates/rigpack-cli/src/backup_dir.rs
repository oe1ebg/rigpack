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

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use crate::RadioIo;

/// The family of an operating system for the place of the user's data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Os {
    Darwin,
    Unix,
    Windows,
}

impl Os {
    /// The OS this build runs on.
    pub(crate) fn current() -> Os {
        if cfg!(target_os = "macos") {
            Os::Darwin
        } else if cfg!(windows) {
            Os::Windows
        } else {
            Os::Unix
        }
    }
}

/// An absolute path from a variable's value, or `None` when it is empty or relative.
fn absolute(value: Option<OsString>) -> Option<PathBuf> {
    value
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty() && p.is_absolute())
}

/// The data base of the user on `os`, with the variables read through `var`.
pub(crate) fn data_base(os: Os, var: &dyn Fn(&str) -> Option<OsString>) -> Result<PathBuf, String> {
    let no = |name: &str| {
        format!("the data folder of the user is not known ({name} is missing or not an absolute path); name a folder with --backup-dir")
    };
    match os {
        Os::Windows => absolute(var("APPDATA")).ok_or_else(|| no("APPDATA")),
        Os::Darwin => absolute(var("HOME"))
            .map(|h| h.join("Library").join("Application Support"))
            .ok_or_else(|| no("HOME")),
        Os::Unix => match absolute(var("XDG_DATA_HOME")) {
            Some(x) => Ok(x),
            None => absolute(var("HOME"))
                .map(|h| h.join(".local").join("share"))
                .ok_or_else(|| no("HOME")),
        },
    }
}

/// The value of one of the three variables that locate the user's folder; any other name is unknown.
fn system_var(name: &str) -> Option<OsString> {
    if matches!(name, "HOME" | "XDG_DATA_HOME" | "APPDATA") {
        std::env::var_os(name)
    } else {
        None
    }
}

/// The data base of the user on this machine, from the real environment.
pub(crate) fn system_data_base() -> Result<PathBuf, String> {
    data_base(Os::current(), &system_var)
}

/// The default backup folder of `product` under `base`: `base/<product>/backups`.
pub(crate) fn default_backup_dir(product: &str, base: &Path) -> Result<PathBuf, String> {
    let mut parts = Path::new(product).components();
    let single = matches!(
        (parts.next(), parts.next()),
        (Some(Component::Normal(n)), None) if n == product
    );
    if !single || product.contains(['/', '\\']) {
        return Err(format!(
            "the product name {product:?} is not usable as a folder name; name a folder with --backup-dir"
        ));
    }
    Ok(base.join(product).join("backups"))
}

/// The folder for a backup: `over` (the `--backup-dir` value) or the product's default folder under the data base
/// that `io` supplies. Nothing is created.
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
            default_backup_dir(product, &base)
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
