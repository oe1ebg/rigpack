//! The padded request form in the gate (schema 0.3.22, capability P38, ADR 0033 WP13, approval (a)) on the testkit demo
//! protocol with one made-up `fixed_padded` framing: the loader refusals of `request_framing`, the strict check, the
//! decision on the valid bytes, the deny rule on both the whole frame and the valid bytes, and `explain`.

use serde_json::{json, Value};

use crate::error::ProtoError;
use crate::fixed_padded::FixedPadded;
use crate::gate::rules::Rules;
use crate::gate::{Explanation, Gate, GatePack, GatePath, Refusal, Session};
use crate::testkit::{demo_json, DemoPack};
use crate::Protocol;

use GatePath::{Read, Write};

/// The framing: 16 bytes, the length field at offset 1 is the valid length itself, pad byte `5a`, a sum8 of everything
/// before the last byte.
fn framing(coverage: &str) -> Value {
    json!({
        "key": "pad", "kind": "fixed_padded", "size": 16, "length_offset": 1, "length_width": 1,
        "byte_order": "be", "adjust": 0, "pad_byte": "5a",
        "checksum": {"kind": "sum8", "start": 0, "coverage": coverage},
        "evidence": "?", "source": ["capture"]
    })
}

/// The demo dictionary at 0.3.22 with the padded framing, two layouts for its valid bytes and the padded entries.
fn padded_json(coverage: &str) -> Value {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.22");
    v["framings"]
        .as_array_mut()
        .unwrap()
        .push(framing(coverage));
    let ev = json!({"evidence": "?", "source": ["capture"]});
    let mut layouts = vec![
        json!({"key": "pad_req", "kind": "binary", "fields": [
            {"name": "op", "offset": 0, "width": 1}, {"name": "vlen", "offset": 1, "width": 1},
            {"name": "addr", "offset": 2, "width": 1}, {"name": "len", "offset": 3, "width": 1}]}),
        json!({"key": "pad_wr", "kind": "binary", "fields": [
            {"name": "op", "offset": 0, "width": 1}, {"name": "vlen", "offset": 1, "width": 1},
            {"name": "addr", "offset": 2, "width": 1}, {"name": "len", "offset": 3, "width": 1}],
            "length": {"field": "len", "adjust": 4}}),
        json!({"key": "pad_val", "kind": "binary", "fields": [
            {"name": "op", "offset": 0, "width": 1}, {"name": "vlen", "offset": 1, "width": 1},
            {"name": "value", "offset": 2, "width": 1}]}),
    ];
    for l in &mut layouts {
        l["evidence"] = json!("?");
        l["source"] = json!(["capture"]);
    }
    v["frame_layouts"].as_array_mut().unwrap().extend(layouts);
    let entry = |id: &str, m: Value, extra: Value| {
        let mut e =
            json!({"id": id, "match": m, "evidence": ev["evidence"], "source": ev["source"]});
        for (k, x) in extra.as_object().unwrap() {
            e[k] = x.clone();
        }
        e
    };
    let structured = |layout: &str, preds: Value| json!({"kind": "structured", "layout": layout, "where": preds});
    let read_block = json!([
        {"field": "op", "equals": 82}, {"frame_length": [4, 4]},
        {"address_range": {"address": "addr", "length": "len", "lo": 0, "hi": 10, "bound": "image_length"}}
    ]);
    v["read_allowlist"].as_array_mut().unwrap().extend([
        entry(
            "p_read",
            structured("pad_req", read_block),
            json!({"request_framing": "pad"}),
        ),
        entry(
            "p_diag",
            structured(
                "pad_req",
                json!([{"field": "op", "equals": 68}, {"frame_length": [4, 4]}]),
            ),
            json!({"request_framing": "pad", "opt_in": "diag"}),
        ),
    ]);
    v["write_set"].as_array_mut().unwrap().extend([
        entry(
            "p_write",
            structured(
                "pad_wr",
                json!([
                    {"field": "op", "equals": 87}, {"frame_length": [5, 8]},
                    {"address_range": {"address": "addr", "length": "len", "lo": 0, "hi": 10, "bound": "image_length"}}
                ]),
            ),
            json!({"request_framing": "pad", "targets": ["DEMO1"]}),
        ),
        entry(
            "p_even",
            structured("pad_val", json!([{"field": "op", "equals": 77}, {"frame_length": [3, 3]}])),
            json!({"request_framing": "pad", "refinement": "demo_even"}),
        ),
    ]);
    v["deny"].as_array_mut().unwrap().extend([
        // on the valid bytes: a read of address 9, which p_read would admit
        entry(
            "d_pad_tail",
            structured(
                "pad_req",
                json!([{"field": "op", "equals": 82}, {"field": "addr", "equals": 9}]),
            ),
            json!({}),
        ),
        // on the whole frame: a regex over the padded frame of a read at address 5 of one byte
        entry(
            "d_pad_whole",
            json!({"kind": "regex", "pattern": "R\\x04\\x05\\x01Z{11}."}),
            json!({}),
        ),
        // lifted for p_read only
        entry(
            "d_pad_lift",
            structured(
                "pad_req",
                json!([{"field": "op", "equals": 82}, {"field": "addr", "equals": 3}]),
            ),
            json!({"except": ["p_read"]}),
        ),
        entry(
            "d_pad_diag",
            structured(
                "pad_req",
                json!([{"field": "op", "equals": 68}, {"field": "addr", "equals": 7}]),
            ),
            json!({"except": ["p_read"]}),
        ),
    ]);
    v
}

fn f(coverage: &str) -> FixedPadded {
    let p = Protocol::from_value(&padded_json(coverage)).unwrap();
    FixedPadded::from_def(p.framing("pad").unwrap()).unwrap()
}

/// The padded frame of `valid` (the length field set to its length), the declared coverage.
fn pad(valid: &[u8]) -> Vec<u8> {
    f("padded").build(valid).unwrap()
}

fn read(addr: u8, len: u8) -> Vec<u8> {
    vec![0x52, 4, addr, len]
}

fn write(addr: u8, data: &[u8]) -> Vec<u8> {
    let mut v = vec![0x57, 4 + data.len() as u8, addr, data.len() as u8];
    v.extend_from_slice(data);
    v
}

/// A frame of 16 bytes with a changed byte and a recomputed checksum.
fn resum(mut frame: Vec<u8>) -> Vec<u8> {
    let n = frame.len();
    frame[n - 1] = frame[..n - 1].iter().fold(0u8, |a, &b| a.wrapping_add(b));
    frame
}

fn gate(path: GatePath, opt_ins: &[&str], bound: u64) -> Gate<DemoPack> {
    gate_of(&padded_json("padded"), path, opt_ins, bound)
}

fn gate_of(v: &Value, path: GatePath, opt_ins: &[&str], bound: u64) -> Gate<DemoPack> {
    let bounds = [("image_length", bound)];
    let session = Session {
        opt_ins,
        target: None,
        bounds: &bounds,
    };
    Gate::with_rules(
        Rules::load(v).unwrap(),
        DemoPack::REFINEMENTS,
        path,
        &session,
    )
    .unwrap()
}

fn admits(g: &Gate<DemoPack>, frame: &[u8]) -> String {
    let admitted = g
        .check(frame)
        .unwrap_or_else(|r| panic!("{frame:02x?}: {r}"));
    assert_eq!(
        admitted.bytes(),
        frame,
        "the gated frame is the whole padded frame"
    );
    assert_eq!(
        g.explain(frame),
        Explanation::Admitted {
            entry: admitted.entry().to_string()
        }
    );
    admitted.entry().to_string()
}

fn refuses(g: &Gate<DemoPack>, frame: &[u8]) -> Refusal {
    let r = g.check(frame).map(|f| f.entry().to_string()).unwrap_err();
    assert_eq!(
        g.explain(frame),
        Explanation::Refused(r.clone()),
        "{frame:02x?}"
    );
    r
}

fn not_admitted(path: GatePath) -> Refusal {
    Refusal::NotAdmitted { path }
}

// ---------------------------------------------------------------------------------------------- the loader

fn refused(edit: impl FnOnce(&mut Value)) -> (String, String) {
    let mut v = padded_json("padded");
    edit(&mut v);
    match Rules::load(&v) {
        Err(ProtoError::Rules { id, message }) => (id, message),
        other => panic!("not refused by the rules check: {other:?}"),
    }
}

fn entry<'a>(v: &'a mut Value, list: &str, id: &str) -> &'a mut Value {
    let i = v[list]
        .as_array()
        .unwrap()
        .iter()
        .position(|e| e["id"] == id)
        .unwrap();
    &mut v[list][i]
}

#[test]
fn a_request_framing_naming_a_fixed_padded_framing_loads_on_both_allow_lists() {
    for coverage in ["padded", "unpadded"] {
        let r = Rules::load(&padded_json(coverage)).unwrap();
        assert_eq!(r.read.len(), 8);
        assert_eq!(r.write.len(), 7);
        assert_eq!(r.deny.len(), 7);
    }
}

#[test]
fn the_loader_refuses_each_bad_use_of_request_framing_naming_the_entry() {
    for old in ["0.3.19", "0.3.20", "0.3.21"] {
        let (id, m) = refused(|v| v["schema_version"] = json!(old));
        assert!(
            id.starts_with("p_") && m.contains("request_framing") && m.contains("0.3.22"),
            "{old} {id}: {m}"
        );
    }
    let (id, m) =
        refused(|v| entry(v, "read_allowlist", "p_read")["request_framing"] = json!("nowhere"));
    assert_eq!(id, "p_read");
    assert!(
        m.contains("request_framing") && m.contains("nowhere"),
        "{m}"
    );
    for other in ["line", "blk"] {
        // a framing of another kind: a terminator and a fixed size
        let (id, m) = refused(|v| {
            if other == "blk" {
                v["framings"].as_array_mut().unwrap().push(json!({
                    "key": "blk", "kind": "fixed_size", "size": 4, "evidence": "?", "source": ["capture"]
                }));
            }
            entry(v, "write_set", "p_write")["request_framing"] = json!(other);
        });
        assert_eq!(id, "p_write");
        assert!(
            m.contains("request_framing") && m.contains("fixed_padded"),
            "{m}"
        );
    }
    let (id, m) = refused(|v| entry(v, "deny", "d_pad_tail")["request_framing"] = json!("pad"));
    assert_eq!(id, "d_pad_tail");
    assert!(m.contains("request_framing") && m.contains("deny"), "{m}");
}

// ---------------------------------------------------------------------------------------------- admission

#[test]
fn a_padded_frame_of_valid_bytes_the_entry_admits_is_admitted_and_gated_whole() {
    let g = gate(Read, &[], 10);
    assert_eq!(admits(&g, &pad(&read(2, 3))), "p_read");
    let frame = pad(&read(2, 3));
    assert_eq!(frame.len(), 16);
    let gw = gate(Write, &[], 10);
    assert_eq!(admits(&gw, &pad(&write(4, &[1, 2, 3]))), "p_write");
    // the write path still admits the read path
    assert_eq!(admits(&gw, &pad(&read(2, 3))), "p_read");
}

#[test]
fn the_unpadded_valid_bytes_are_never_admitted_by_an_entry_with_a_request_framing() {
    for (path, valid) in [(Read, read(2, 3)), (Write, write(4, &[1, 2, 3]))] {
        let g = gate(path, &[], 10);
        assert_eq!(refuses(&g, &valid), not_admitted(path));
    }
    // a frame of the framing's size that is not padded form
    let g = gate(Read, &[], 10);
    assert_eq!(
        refuses(&g, &[read(2, 3), vec![0; 12]].concat()),
        not_admitted(Read)
    );
}

#[test]
fn every_failed_strict_check_means_the_entry_does_not_match() {
    let good = pad(&read(2, 3));
    let g = gate(Read, &[], 10);
    let mut cases: Vec<(&str, Vec<u8>)> = Vec::new();
    // one pad byte changed, the checksum recomputed
    let mut c = good.clone();
    c[7] = 0x00;
    cases.push(("pad byte", resum(c)));
    // a length field one higher and one lower than the valid bytes, the checksum recomputed
    for len in [5u8, 3] {
        let mut c = good.clone();
        c[1] = len;
        cases.push(("length", resum(c)));
    }
    // a length below the end of the length field, and at or beyond the size
    for len in [1u8, 0, 15, 16, 255] {
        let mut c = good.clone();
        c[1] = len;
        cases.push(("length range", resum(c)));
    }
    // a wrong checksum, and the checksum of the other coverage
    let mut c = good.clone();
    c[15] ^= 1;
    cases.push(("checksum", c));
    cases.push(("other coverage", f("unpadded").build(&read(2, 3)).unwrap()));
    // one byte shorter or longer than the size
    cases.push(("short", good[..15].to_vec()));
    cases.push(("long", [good.clone(), vec![0x5a]].concat()));
    for (what, frame) in cases {
        assert_eq!(refuses(&g, &frame), not_admitted(Read), "{what}");
    }
}

#[test]
fn an_unpadded_coverage_framing_accepts_only_its_own_checksum() {
    let v = padded_json("unpadded");
    let g = gate_of(&v, Read, &[], 10);
    let own = f("unpadded").build(&read(2, 3)).unwrap();
    assert_eq!(admits(&g, &own), "p_read");
    let other = f("padded").build(&read(2, 3)).unwrap();
    assert_ne!(own, other);
    assert_eq!(refuses(&g, &other), not_admitted(Read));
}

#[test]
fn a_padded_write_frame_is_refused_on_the_read_path() {
    let g = gate(Read, &[], 10);
    assert_eq!(refuses(&g, &pad(&write(4, &[1, 2, 3]))), not_admitted(Read));
}

#[test]
fn opt_in_targets_bounds_and_refinement_decide_on_the_valid_bytes_as_for_an_unpadded_frame() {
    let diag = pad(&[0x44, 4, 0, 0]);
    let closed = gate(Read, &[], 10);
    assert_eq!(
        refuses(&closed, &diag),
        Refusal::OptInDisabled {
            entry: "p_diag".into(),
            opt_in: "diag".into()
        }
    );
    assert_eq!(admits(&gate(Read, &["diag"], 10), &diag), "p_diag");
    // a session bound: a block that ends past the bound
    let g = gate(Write, &[], 6);
    let over = pad(&write(4, &[1, 2, 3]));
    assert_eq!(
        refuses(&g, &over),
        Refusal::BoundExceeded {
            entry: "p_write".into(),
            bound: "image_length".into()
        }
    );
    assert_eq!(admits(&g, &pad(&write(3, &[1, 2, 3]))), "p_write");
    // the range of the match itself
    assert_eq!(
        refuses(&gate(Write, &[], 10), &pad(&write(9, &[1, 2]))),
        not_admitted(Write)
    );
    // targets: another target identity is refused, as for the unpadded entry
    let bounds = [("image_length", 10u64)];
    let other = Gate::<DemoPack>::with_rules(
        Rules::load(&padded_json("padded")).unwrap(),
        DemoPack::REFINEMENTS,
        Write,
        &Session {
            opt_ins: &[],
            target: Some("DEMO2"),
            bounds: &bounds,
        },
    )
    .unwrap();
    assert_eq!(
        refuses(&other, &pad(&write(4, &[1, 2, 3]))),
        not_admitted(Write)
    );
    // a refinement sees the valid bytes: an even value is admitted, an odd one is not
    let g = gate(Write, &[], 10);
    assert_eq!(admits(&g, &pad(&[0x4d, 3, 4])), "p_even");
    assert_eq!(refuses(&g, &pad(&[0x4d, 3, 5])), not_admitted(Write));
}

// ---------------------------------------------------------------------------------------------- deny

#[test]
fn a_deny_entry_matching_the_valid_bytes_denies_the_padded_frame_on_both_paths() {
    for path in [Read, Write] {
        let g = gate(path, &[], 10);
        assert_eq!(
            refuses(&g, &pad(&read(9, 1))),
            Refusal::Denied {
                deny: "d_pad_tail".into()
            }
        );
        assert_eq!(admits(&g, &pad(&read(8, 1))), "p_read");
    }
}

#[test]
fn a_deny_entry_matching_the_whole_padded_frame_denies_it_too() {
    for path in [Read, Write] {
        let g = gate(path, &[], 10);
        let whole = pad(&read(5, 1));
        assert_eq!(
            refuses(&g, &whole),
            Refusal::Denied {
                deny: "d_pad_whole".into()
            }
        );
        assert_eq!(admits(&g, &pad(&read(6, 1))), "p_read");
    }
}

#[test]
fn an_except_list_lifts_a_deny_on_a_padded_frame_only_when_every_admitting_entry_is_listed() {
    let g = gate(Read, &["diag"], 10);
    assert_eq!(admits(&g, &pad(&read(3, 1))), "p_read");
    // p_diag admits it, but is not in the except list of d_pad_diag
    assert_eq!(admits(&g, &pad(&[0x44, 4, 0, 0])), "p_diag");
    assert_eq!(
        refuses(&g, &pad(&[0x44, 4, 7, 0])),
        Refusal::Denied {
            deny: "d_pad_diag".into()
        }
    );
}

#[test]
fn padding_can_neither_carry_nor_hide_a_command() {
    let g = gate(Write, &[], 10);
    // a command in the padding: every byte before the checksum that is not the pad byte fails the strict check
    let mut carried = pad(&read(1, 1));
    carried[4..8].copy_from_slice(b"END\n");
    let carried = resum(carried);
    assert_eq!(refuses(&g, &carried), not_admitted(Write));
    // bytes in the padding do not make a frame admitted: any refusal
    let mut hidden = pad(&read(8, 1));
    hidden[8] = 0x52;
    refuses(&g, &resum(hidden));
    // the valid bytes of a deny entry stay denied whatever the padding length
    assert_eq!(
        refuses(&g, &pad(&read(9, 1))),
        Refusal::Denied {
            deny: "d_pad_tail".into()
        }
    );
}

#[test]
fn a_pack_without_request_framing_decides_every_frame_as_before() {
    let plain = gate_of(&demo_json(), Read, &[], 10);
    let with_padding_entries = gate(Read, &[], 10);
    for frame in [&b"ID\n"[..], b"G?\n", b"nonsense", b"", b"ERASE\n"] {
        assert_eq!(
            plain.explain(frame),
            with_padding_entries.explain(frame),
            "{frame:02x?}"
        );
    }
    // the demo's own block read still admits its unpadded form
    assert_eq!(admits(&plain, &[0x52, 0, 1, 0x53]), "r_block");
}
