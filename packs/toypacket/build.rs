//! Derives the spec of the Bluetooth-only variant (`src/ble_only.rs`) from toypacket's own spec files into `OUT_DIR`,
//! so there is no second hand-written copy of any of them.
//!
//! * `ble_only/`: the six files of the variant's spec, built by one `embed_spec!` call: `fields.json`, `check.json` and
//!   `undecoded.json` with the format names (and the region keys under them) renamed, `enums.json` and `version.json`
//!   as they are, and `protocol.json` without `usb` and without `ports` (a radio that is reached only over Bluetooth
//!   owns no serial port, so it adds nothing to the port classes of a kit that also holds toypacket).
//! * `ble_only_gate.json`: the protocol without `usb`; the compiled-in gate protocol of the variant. It stays apart
//!   from the spec's `protocol.json`.

use std::path::{Path, PathBuf};
use std::{env, fs};

use serde_json::Value;

/// The format names of toypacket and those of the variant.
const FORMATS: [(&str, &str); 7] = [
    ("tp_image", "tpble_image"),
    ("tp_container", "tpble_container"),
    ("tp_sealed", "tpble_sealed"),
    ("tp_named", "tpble_named"),
    ("tp_masked", "tpble_masked"),
    ("tp_dual", "tpble_dual"),
    ("tp_numbered", "tpble_numbered"),
];

/// `text` renamed when it is a format name or a key below one (`<format>.<region>`).
fn renamed(text: &str) -> Option<String> {
    FORMATS.iter().find_map(|(from, to)| {
        let rest = text.strip_prefix(from)?;
        (rest.is_empty() || rest.starts_with('.')).then(|| format!("{to}{rest}"))
    })
}

fn rename(value: &mut Value) {
    match value {
        Value::String(s) => {
            if let Some(new) = renamed(s) {
                *s = new;
            }
        }
        Value::Array(items) => items.iter_mut().for_each(rename),
        Value::Object(map) => {
            *map = std::mem::take(map)
                .into_iter()
                .map(|(key, mut v)| {
                    rename(&mut v);
                    (renamed(&key).unwrap_or(key), v)
                })
                .collect();
        }
        _ => {}
    }
}

fn read(name: &str) -> Value {
    let path = Path::new("spec").join(name);
    println!("cargo:rerun-if-changed={}", path.display());
    let text = fs::read_to_string(&path).expect("a toypacket spec file");
    serde_json::from_str(&text).expect("a toypacket spec file is JSON")
}

fn write(out: &Path, name: &str, value: &Value) {
    let text = serde_json::to_string_pretty(value).expect("JSON");
    fs::write(out.join(name), text).expect("OUT_DIR accepts files");
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let base = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    let out = base.join("ble_only");
    fs::create_dir_all(&out).expect("OUT_DIR accepts folders");

    let mut protocol = read("protocol.json");
    let map = protocol.as_object_mut().expect("the protocol is an object");
    map.remove("usb")
        .expect("toypacket's protocol declares usb");
    assert!(map.contains_key("ble"), "toypacket's protocol declares ble");
    write(&base, "ble_only_gate.json", &protocol);
    if let Some(map) = protocol.as_object_mut() {
        map.remove("ports");
    }
    write(&out, "protocol.json", &protocol);

    for name in ["fields.json", "check.json", "undecoded.json"] {
        let mut value = read(name);
        rename(&mut value);
        write(&out, name, &value);
    }
    for name in ["enums.json", "version.json"] {
        write(&out, name, &read(name));
    }
}
