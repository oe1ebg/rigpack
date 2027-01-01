//! The child process runner, the temporary folders and the fixture lists.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

use rigpack_conformance::fixtures;

pub const BIN: &str = env!("CARGO_BIN_EXE_rigpack-testkit");

/// The two packs: the directory of their fixtures and the extensions of their byte files.
pub const PACKS: [(&str, &[&str]); 2] = [
    ("toyclone", &["tcimg", "tcx", "tcb", "tcl", "tcn"]),
    ("toypacket", &["tpimg", "tpc", "tps", "tpn", "tpk", "tpq"]),
];

/// A temporary directory, removed at the end. It is the home and the data folder of the children.
pub struct Dir(pub PathBuf);

impl Dir {
    pub fn new(name: &str) -> Dir {
        let p =
            std::env::temp_dir().join(format!("rigpack-testkit-it-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Dir(p)
    }

    pub fn path(&self, name: &str) -> String {
        s(&self.0.join(name))
    }

    pub fn has(&self, name: &str) -> bool {
        self.0.join(name).exists()
    }

    /// The default backup folder of the product below the data folder the children see.
    pub fn default_backups(&self) -> PathBuf {
        let base = if cfg!(target_os = "macos") {
            self.0.join("Library").join("Application Support")
        } else if cfg!(windows) {
            self.0.join("appdata")
        } else {
            self.0.join("xdg")
        };
        base.join("rigpack-testkit").join("backups")
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// The binary with the data-folder variables of the child pointing into `home`.
pub fn command(home: &Dir) -> Command {
    let mut c = Command::new(BIN);
    c.env("HOME", &home.0)
        .env("XDG_DATA_HOME", home.0.join("xdg"))
        .env("APPDATA", home.0.join("appdata"))
        .stdin(Stdio::null());
    c
}

pub struct Out {
    pub code: i32,
    pub out: String,
    pub err: String,
}

impl Out {
    /// The lines of stdout, each one a JSON value.
    pub fn json_lines(&self) -> Vec<Value> {
        self.out
            .lines()
            .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("{l:?}: {e}")))
            .collect()
    }
}

/// Run the binary with `args` and a fresh data folder `home`.
pub fn run(home: &Dir, args: &[&str]) -> Out {
    let o = command(home).args(args).output().unwrap();
    Out {
        code: o.status.code().unwrap(),
        out: String::from_utf8(o.stdout).unwrap(),
        err: String::from_utf8(o.stderr).unwrap(),
    }
}

pub fn root(pack: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../conformance")
        .join(pack)
}

/// The byte fixtures of a pack: (name, path).
pub fn files(pack: &str, exts: &[&str]) -> Vec<(String, PathBuf)> {
    fixtures(&root(pack).join("files"), exts)
}
