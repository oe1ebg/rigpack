//! The admitted unlock frame carries the byte ranges of the secret (SPEC G3, R9, R10; ADR 0040 WP-A3, capability row
//! P62) on the made-up toypacket protocol: the pack's own declaration is read, nothing is changed.

use rigpack_pack_toypacket::proto::{relock_request, unlock_request};
use rigpack_pack_toypacket::tp_spec;
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::{Gate, GatePath, Protocol, SecretValue, Session};

fn admit(path: GatePath, frame: &[u8], secret: &SecretValue) -> rigpack_proto::GatedFrame {
    Gate::<TpGate>::new_with_secret(path, &Session::default(), secret)
        .unwrap()
        .check(frame)
        .unwrap()
}

fn filled(secret: &SecretValue) -> Vec<u8> {
    let p = Protocol::from_value(tp_spec().dictionary("protocol.json").unwrap()).unwrap();
    p.unlock()
        .entry("tp_unlock_rw")
        .unwrap()
        .fill_secret(&unlock_request(), secret)
        .unwrap()
}

#[test]
fn the_unlock_frame_reports_the_field_and_the_checksum_and_its_debug_text_shows_the_placeholder() {
    for text in ["ok", "kx9", "Zq7m"] {
        let secret = SecretValue::new(text);
        let bytes = filled(&secret);
        let f = admit(GatePath::Read, &bytes, &secret);
        assert_eq!(f.bytes(), bytes);
        assert_eq!(f.secret_ranges(), [1..5, 5..6], "{text}");
        let debug = format!("{f:?}");
        let hex: String = bytes[1..5].iter().map(|b| format!("{b:02x}")).collect();
        assert!(debug.contains("<secret>"), "{debug}");
        assert!(!debug.contains(&hex) && !debug.contains(text), "{debug}");
    }
}

#[test]
fn a_relock_frame_reports_no_secret_range() {
    let secret = SecretValue::new("ok");
    let f = admit(GatePath::Read, &relock_request(), &secret);
    assert!(f.secret_ranges().is_empty());
}
