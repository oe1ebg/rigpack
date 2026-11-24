//! The test product, the runner and the fixture lists.

use std::path::{Path, PathBuf};

use serde_json::Value;

use rigpack_cli::{Extension, Product};
use rigpack_codec::Kit;
use rigpack_conformance::fixtures;
use rigpack_pack_toyclone::TOYCLONE;
use rigpack_pack_toypacket::TOYPACKET;

pub static KIT: Kit = Kit::new(&[&TOYCLONE, &TOYPACKET]);

pub static PRODUCT: Product = Product {
    name: "toykit",
    version: "0.0.1",
    about: "The integration test product",
    kit: &KIT,
    extensions: &[&crate::extension::HELLO as &dyn Extension],
};

/// The two packs: the directory of their fixtures and the extensions of their byte files.
pub const PACKS: [(&str, &[&str]); 2] = [
    ("toyclone", &["tcimg", "tcx"]),
    ("toypacket", &["tpimg", "tpc"]),
];

pub struct Out {
    pub code: u8,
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

pub fn cli(args: &[&str]) -> Out {
    let mut full = vec!["toykit".to_owned()];
    full.extend(args.iter().map(|s| (*s).to_owned()));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = rigpack_cli::run(&PRODUCT, &full, &mut out, &mut err);
    Out {
        code,
        out: String::from_utf8(out).unwrap(),
        err: String::from_utf8(err).unwrap(),
    }
}

pub fn root(pack: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../conformance")
        .join(pack)
}

/// The file fixtures of a pack: (name, path).
pub fn files(pack: &str, exts: &[&str]) -> Vec<(String, PathBuf)> {
    fixtures(&root(pack).join("files"), exts)
}

pub fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// A temporary directory, removed at the end.
pub struct Dir(pub PathBuf);

impl Dir {
    pub fn new(name: &str) -> Dir {
        let p = std::env::temp_dir().join(format!("rigpack-cli-it-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Dir(p)
    }
    pub fn path(&self, name: &str) -> String {
        s(&self.0.join(name))
    }
    pub fn get(&self, name: &str) -> Vec<u8> {
        std::fs::read(self.0.join(name)).unwrap()
    }
    pub fn has(&self, name: &str) -> bool {
        self.0.join(name).exists()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
