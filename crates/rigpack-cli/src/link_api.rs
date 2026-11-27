//! The two link functions of the binding API over a kit (ADR 0031 step 2): `classify_ports` and `link_settings`. The
//! rules are those of `rigpack_proto::link`; this module only takes the packs of the kit, so that a binding crate that
//! must not reach the protocol crate (the Python binding) has one call for each.

use rigpack_codec::{Error, Kit};
use rigpack_proto::LinkPack;
use serde_json::Value;

fn packs(kit: &Kit) -> Vec<LinkPack<'static>> {
    kit.packs()
        .iter()
        .map(|p| LinkPack {
            id: p.id(),
            spec: p.spec(),
        })
        .collect()
}

/// The class of each described serial port under the port rules of the packs of `kit`.
pub fn classify_ports(kit: &Kit, ports: &Value) -> Result<Value, Error> {
    rigpack_proto::classify_ports(&packs(kit), ports)
}

/// The serial settings of the pack `pack` of `kit`.
pub fn link_settings(kit: &Kit, pack: &str) -> Result<Value, Error> {
    rigpack_proto::link_settings(&packs(kit), pack)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn kit() -> Kit {
        static PACKS: [&dyn rigpack_codec::Pack; 1] = [&rigpack_pack_toyclone::TOYCLONE];
        Kit::new(&PACKS)
    }

    #[test]
    fn both_functions_run_over_the_packs_of_the_kit() {
        let out = classify_ports(
            &kit(),
            &json!([{"name": "a", "usb_vendor": "f00d", "usb_product": "beef"}, {"name": "b"}]),
        )
        .unwrap();
        assert_eq!(out[0]["class"], "programming");
        assert_eq!(out[1]["class"], "unclassified");
        assert_eq!(
            link_settings(&kit(), "toyclone").unwrap()["default_baud"],
            19200
        );
        assert!(matches!(
            link_settings(&kit(), "nope"),
            Err(Error::Request(_))
        ));
    }
}
