//! The default folder of the backups (SPEC R10, G3; ADR 0022), the pure part. The default backup folder of a
//! product is `<data base of the user>/<product name>/backups`. The data base is located by hand, per OS family,
//! with no crate and no file system access:
//!
//! * macOS: `$HOME/Library/Application Support`;
//! * other unix: `$XDG_DATA_HOME` when it is set, not empty and absolute, else `$HOME/.local/share`;
//! * Windows: `%APPDATA%`.
//!
//! A missing, empty or relative `HOME` or `APPDATA` is an error and never a reason to fall back to another place.
//! The module reads no environment: the caller injects a lookup, which must answer only `HOME`, `XDG_DATA_HOME` and
//! `APPDATA`. Paths are judged and joined by the [`Os`] family that is given, not by the build target, so a Windows
//! `APPDATA` value resolves correctly in a wasm build. The module builds without any feature, also for wasm32.

/// The family of an operating system for the place of the user's data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Darwin,
    Unix,
    Windows,
}

impl Os {
    /// The OS this build runs on. A wasm build has no OS: it is judged as unix.
    pub fn current() -> Os {
        if cfg!(target_os = "macos") {
            Os::Darwin
        } else if cfg!(windows) {
            Os::Windows
        } else {
            Os::Unix
        }
    }

    /// The OS family of a `process.platform` style name (`darwin`, `win32`; anything else is unix).
    pub fn from_platform(name: &str) -> Os {
        match name {
            "darwin" => Os::Darwin,
            "win32" => Os::Windows,
            _ => Os::Unix,
        }
    }

    fn separator(self) -> char {
        match self {
            Os::Windows => '\\',
            _ => '/',
        }
    }

    /// Whether `value` is an absolute path on this OS family.
    pub fn is_absolute(self, value: &str) -> bool {
        match self {
            Os::Windows => {
                let b = value.as_bytes();
                let drive = b.len() >= 3
                    && b[0].is_ascii_alphabetic()
                    && b[1] == b':'
                    && (b[2] == b'\\' || b[2] == b'/');
                drive || value.starts_with("\\\\")
            }
            _ => value.starts_with('/'),
        }
    }

    /// `base` and `part` joined with this family's separator.
    pub fn join(self, base: &str, part: &str) -> String {
        let sep = self.separator();
        let mut out = base.to_owned();
        if !out.ends_with(sep) && !(self == Os::Windows && out.ends_with('/')) {
            out.push(sep);
        }
        out.push_str(part);
        out
    }
}

fn absolute(os: Os, value: Option<String>) -> Option<String> {
    value.filter(|v| !v.is_empty() && os.is_absolute(v))
}

/// The data base of the user on `os`, with the variables read through `var`.
pub fn data_base(os: Os, var: &dyn Fn(&str) -> Option<String>) -> Result<String, String> {
    let no = |name: &str| {
        format!("the data folder of the user is not known ({name} is missing or not an absolute path); name a folder with --backup-dir")
    };
    match os {
        Os::Windows => absolute(os, var("APPDATA")).ok_or_else(|| no("APPDATA")),
        Os::Darwin => absolute(os, var("HOME"))
            .map(|h| os.join(&os.join(&h, "Library"), "Application Support"))
            .ok_or_else(|| no("HOME")),
        Os::Unix => match absolute(os, var("XDG_DATA_HOME")) {
            Some(x) => Ok(x),
            None => absolute(os, var("HOME"))
                .map(|h| os.join(&os.join(&h, ".local"), "share"))
                .ok_or_else(|| no("HOME")),
        },
    }
}

/// The default backup folder of `product` under `base`: `base/<product>/backups`.
pub fn default_backup_dir(os: Os, product: &str, base: &str) -> Result<String, String> {
    let bad = product.is_empty()
        || product == "."
        || product == ".."
        || product.contains(['/', '\\', '\0']);
    if bad {
        return Err(format!(
            "the product name {product:?} is not usable as a folder name; name a folder with --backup-dir"
        ));
    }
    Ok(os.join(&os.join(base, product), "backups"))
}

/// The default backup folder of `product` for `os`, from the injected variables.
pub fn default_dir_for(
    os: Os,
    product: &str,
    var: &dyn Fn(&str) -> Option<String>,
) -> Result<String, String> {
    let base = data_base(os, var)?;
    default_backup_dir(os, product, &base)
}
