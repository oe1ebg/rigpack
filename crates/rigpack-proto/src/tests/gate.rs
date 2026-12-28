//! Unit tier of the gate (SPEC R9, ADR 0012) on the testkit demo protocol: the loader's refusals, every match kind
//! and predicate at and around its edges, framing, refinements, deny with except, opt-ins and paths, and the
//! narrowing inputs.

use serde_json::{json, Value};

use crate::error::ProtoError;
use crate::gate::rules::Rules;
use crate::gate::{
    load_rules, FieldValue, Gate, GatePack, GatePath, GatedAction, Refinement, Refusal, Session,
    VendorData, VendorDirection, VendorRequest,
};
use crate::testkit::{demo_json, DemoPack, DEMO_PROTOCOL};
use crate::write_policy::Resolver;
use crate::Action;

use GatePath::{Read, Write};

// ---------------------------------------------------------------------------------------------- helpers

fn sum(b: &[u8]) -> u8 {
    b.iter().fold(0u8, |a, &x| a.wrapping_add(x))
}

fn sealed(mut f: Vec<u8>) -> Vec<u8> {
    f.push(sum(&f));
    f
}

fn rd(addr: u8, len: u8) -> Vec<u8> {
    sealed(vec![0x52, addr, len])
}

fn wr(addr: u8, data: &[u8]) -> Vec<u8> {
    let mut f = vec![0x57, addr, data.len() as u8];
    f.extend_from_slice(data);
    sealed(f)
}

/// An envelope `aa size(2, le) payload chk` whose checksum covers everything after the head byte.
fn env(payload: &[u8]) -> Vec<u8> {
    let n = payload.len() as u16;
    let mut f = vec![0xaa, n as u8, (n >> 8) as u8];
    f.extend_from_slice(payload);
    let chk = sum(&f[1..]);
    f.push(chk);
    f
}

/// The inner message of the envelope: cmd(2, be) sel mode addr(4, le) n(2, le).
fn inner(cmd: u16, sel: u8, mode: u8, addr: u32, n: u16) -> Vec<u8> {
    let mut p = cmd.to_be_bytes().to_vec();
    p.extend([sel, mode]);
    p.extend(addr.to_le_bytes());
    p.extend(n.to_le_bytes());
    p
}

fn ctl(sel: u8, mode: u8, addr: u32, n: u16) -> Vec<u8> {
    env(&inner(0x0102, sel, mode, addr, n))
}

fn session<'a>(opt_ins: &'a [&'a str], target: Option<&'a str>, bound: Option<u64>) -> Session<'a> {
    static B10: [(&str, u64); 1] = [("image_length", 10)];
    static B6: [(&str, u64); 1] = [("image_length", 6)];
    Session {
        opt_ins,
        target,
        bounds: match bound {
            Some(10) => &B10,
            Some(_) => &B6,
            None => &[],
        },
    }
}

fn demo(path: GatePath, opt_ins: &[&str]) -> Gate<DemoPack> {
    Gate::new(path, &session(opt_ins, None, Some(10))).unwrap()
}

fn admits(g: &Gate<DemoPack>, frame: &[u8]) -> String {
    match g.check(frame) {
        Ok(f) => {
            assert_eq!(f.bytes(), frame);
            assert_eq!(f.path(), g.path());
            f.entry().to_string()
        }
        Err(r) => panic!("{frame:02x?} refused: {r}"),
    }
}

fn refuses(g: &Gate<DemoPack>, frame: &[u8]) -> Refusal {
    match g.check(frame) {
        Ok(f) => panic!("{frame:02x?} admitted by {}", f.entry()),
        Err(r) => r,
    }
}

fn not_admitted(path: GatePath) -> Refusal {
    Refusal::NotAdmitted { path }
}

fn denied(id: &str) -> Refusal {
    Refusal::Denied {
        deny: id.to_string(),
    }
}

/// The demo dictionary after `f`, loaded.
fn load_with(f: impl FnOnce(&mut Value)) -> crate::Result<Rules> {
    let mut v = demo_json();
    f(&mut v);
    Rules::load(&v)
}

/// The demo dictionary after `f` must be refused; returns (id, message).
fn refused(f: impl FnOnce(&mut Value)) -> (String, String) {
    match load_with(f) {
        Err(ProtoError::Rules { id, message }) => (id, message),
        other => panic!("not refused by the rules check: {other:?}"),
    }
}

fn entry_mut<'a>(v: &'a mut Value, id: &str) -> &'a mut Value {
    for list in ["read_allowlist", "write_set", "deny"] {
        if let Some(i) = v[list]
            .as_array()
            .unwrap()
            .iter()
            .position(|e| e["id"] == id)
        {
            return &mut v[list][i];
        }
    }
    panic!("no entry {id}")
}

fn layout_mut<'a>(v: &'a mut Value, key: &str) -> &'a mut Value {
    let i = v["frame_layouts"]
        .as_array()
        .unwrap()
        .iter()
        .position(|l| l["key"] == key)
        .unwrap();
    &mut v["frame_layouts"][i]
}

fn set_where(v: &mut Value, id: &str, preds: Value) {
    entry_mut(v, id)["match"]["where"] = preds;
}

/// A gate over the demo dictionary after `f` (the refinements of the demo pack type).
fn variant(path: GatePath, f: impl FnOnce(&mut Value)) -> Gate<DemoPack> {
    let rules = load_with(f).unwrap();
    Gate::with_rules(
        rules,
        DemoPack::REFINEMENTS,
        path,
        &session(&[], None, Some(10)),
    )
    .unwrap()
}

// ---------------------------------------------------------------------------------------------- the loader

#[test]
fn the_demo_dictionary_loads_and_binds() {
    let r = load_rules(DEMO_PROTOCOL, DemoPack::REFINEMENTS, DemoPack::RESOLVERS).unwrap();
    assert_eq!(r.read.len(), 6);
    assert_eq!(r.write.len(), 5);
    assert_eq!(r.deny.len(), 3);
    assert_eq!(r.opt_ins["diag"], vec![Read]);
    assert!(r.policy.is_some());
}

#[test]
fn an_unknown_match_kind_is_refused_with_the_entry_id() {
    let (id, m) =
        refused(|v| entry_mut(v, "r_ident")["match"] = json!({"kind": "glob", "bytes": "00"}));
    assert_eq!(
        (id.as_str(), m.as_str()),
        ("r_ident", "unknown match kind glob")
    );
    let (id, m) =
        refused(|v| entry_mut(v, "r_ident")["match"] = json!({"kind": "literal", "pattern": "x"}));
    assert_eq!(id, "r_ident");
    assert!(m.contains("exactly the keys bytes, kind"), "{m}");
}

#[test]
fn literal_bytes_must_be_lower_case_hex() {
    for bad in [json!(""), json!("abc"), json!("4G"), json!("4A"), json!(7)] {
        let (id, m) = refused(|v| entry_mut(v, "r_ident")["match"]["bytes"] = bad.clone());
        assert_eq!(id, "r_ident");
        assert!(m.contains("lower-case hex"), "{bad}: {m}");
    }
}

#[test]
fn an_unknown_predicate_is_refused_with_the_entry_id() {
    for p in [
        json!({"field": "op", "gt": 1}),
        json!({"field": "op", "equals": 1, "range": [0, 1]}),
        json!({"field": "op"}),
        json!({"size": [1, 2]}),
        json!({"frame_length": [1, 2], "payload_length": [1, 2]}),
        json!({}),
    ] {
        let (id, m) = refused(|v| set_where(v, "r_block", json!([p.clone()])));
        assert_eq!(id, "r_block");
        assert!(m.starts_with("unknown predicate"), "{p}: {m}");
    }
    let (_, m) = refused(|v| set_where(v, "r_block", json!([7])));
    assert_eq!(m, "a predicate must be an object");
    let (_, m) = refused(|v| set_where(v, "r_block", json!({"field": "op"})));
    assert_eq!(m, "where must be a list of predicates");
}

#[test]
fn predicate_values_are_checked() {
    for (p, want) in [
        (json!({"field": "op", "equals": true}), "a bad equals value"),
        (json!({"field": "op", "equals": 1.5}), "a bad equals value"),
        (json!({"field": "op", "one_of": []}), "a bad one_of value"),
        (
            json!({"field": "op", "one_of": [1, null]}),
            "a bad one_of value",
        ),
        (json!({"field": "op", "one_of": 1}), "a bad one_of value"),
        (json!({"field": "op", "range": [2, 1]}), "a bad range value"),
        (
            json!({"field": "op", "range": [1, 2, 3]}),
            "a bad range value",
        ),
        (
            json!({"field": "op", "range": [-1, 2]}),
            "a bad range value",
        ),
        (json!({"field": "op", "range": 1}), "a bad range value"),
        (json!({"frame_length": [5, 4]}), "a bad frame_length value"),
    ] {
        let (id, m) = refused(|v| set_where(v, "r_block", json!([p.clone()])));
        assert_eq!((id.as_str(), m.as_str()), ("r_block", want), "{p}");
    }
    let (_, m) = refused(|v| set_where(v, "w_block", json!([{"payload_length": [3]}])));
    assert_eq!(m, "a bad payload_length value");
    // negative and text values are valid (they never equal a field of the other kind)
    assert!(load_with(|v| set_where(v, "r_block", json!([{"field": "op", "equals": -1}]))).is_ok());
    assert!(
        load_with(|v| set_where(v, "r_block", json!([{"field": "op", "one_of": ["x", 1]}])))
            .is_ok()
    );
}

#[test]
fn address_ranges_are_checked() {
    let ar = |a: Value| json!([{ "address_range": a }]);
    for (a, want) in [
        (
            json!(1),
            "address_range needs address, length, lo, hi and an optional bound",
        ),
        (
            json!({"address": "addr", "length": "len", "lo": 0}),
            "address_range needs",
        ),
        (
            json!({"address": "addr", "length": "len", "lo": 0, "hi": 1, "cap": "x"}),
            "address_range needs",
        ),
        (
            json!({"address": "addr", "length": "len", "lo": 2, "hi": 1}),
            "a bad address_range value",
        ),
        (
            json!({"address": "addr", "length": "len", "lo": 0, "hi": 1, "bound": 3}),
            "a bad address_range value",
        ),
        (
            json!({"address": "nope", "length": "len", "lo": 0, "hi": 1}),
            "the layout blk_req has no field nope",
        ),
        (
            json!({"address": "addr", "length": "nope", "lo": 0, "hi": 1}),
            "the layout blk_req has no field nope",
        ),
    ] {
        let (id, m) = refused(|v| set_where(v, "r_block", ar(a.clone())));
        assert_eq!(id, "r_block");
        assert!(m.starts_with(want), "{a}: {m}");
    }
}

#[test]
fn an_undeclared_opt_in_layout_or_field_is_refused() {
    let (id, m) = refused(|v| entry_mut(v, "r_get")["opt_in"] = json!("nope"));
    assert_eq!(
        (id.as_str(), m.as_str()),
        ("r_get", "names the undeclared opt-in nope")
    );
    let (id, m) = refused(|v| entry_mut(v, "r_block")["match"]["layout"] = json!("nope"));
    assert_eq!(
        (id.as_str(), m.as_str()),
        ("r_block", "names the undeclared layout nope")
    );
    let (id, m) = refused(|v| set_where(v, "r_block", json!([{"field": "nope", "equals": 1}])));
    assert_eq!(
        (id.as_str(), m.as_str()),
        ("r_block", "the layout blk_req has no field nope")
    );
    let (_, m) = refused(|v| set_where(v, "r_name", json!([{"field": "size", "equals": 1}])));
    assert_eq!(m, "the layout tline has no field size");
    // nested: a field of the inner layout
    let (id, m) = refused(|v| {
        set_where(
            v,
            "r_ctl",
            json!([{"payload": [{"field": "head", "equals": 1}]}]),
        )
    });
    assert_eq!(
        (id.as_str(), m.as_str()),
        ("r_ctl", "the layout inner has no field head")
    );
}

#[test]
fn payload_predicates_need_a_payload_and_a_nested_layout() {
    let (id, m) = refused(|v| set_where(v, "r_block", json!([{"payload_length": [1, 2]}])));
    assert_eq!(
        (id.as_str(), m.as_str()),
        (
            "r_block",
            "payload_length on the layout blk_req, which has no payload"
        )
    );
    let (_, m) = refused(|v| set_where(v, "r_name", json!([{"payload": []}])));
    assert_eq!(m, "payload on the layout tline, which has no payload");
    let (_, m) = refused(|v| set_where(v, "w_block", json!([{"payload": []}])));
    assert_eq!(
        m,
        "payload on the layout blk_write, whose payload has no layout"
    );
    let (_, m) = refused(|v| set_where(v, "r_ctl", json!([{"payload": 1}])));
    assert_eq!(m, "where must be a list of predicates");
}

#[test]
fn a_deny_entry_carries_no_refinement_opt_in_or_targets() {
    for (k, val) in [
        ("refinement", json!("demo_even")),
        ("opt_in", json!("diag")),
        ("targets", json!(["X"])),
    ] {
        let (id, m) = refused(|v| entry_mut(v, "d_erase")[k] = val.clone());
        assert_eq!(
            (id.as_str(), m),
            ("d_erase", format!("a deny entry cannot carry {k}"))
        );
    }
}

#[test]
fn except_names_allow_entries_only_and_only_deny_entries_have_it() {
    let (id, m) = refused(|v| entry_mut(v, "d_set")["except"] = json!(["w_gain", "d_erase"]));
    assert_eq!(
        (id.as_str(), m.as_str()),
        ("d_set", "except names d_erase, which is not an allow entry")
    );
    let (_, m) = refused(|v| entry_mut(v, "d_set")["except"] = json!(["nope"]));
    assert_eq!(m, "except names nope, which is not an allow entry");
    let (id, m) = refused(|v| entry_mut(v, "w_gain")["except"] = json!(["w_mode"]));
    assert_eq!(
        (id.as_str(), m.as_str()),
        ("w_gain", "except is only for deny entries")
    );
}

#[test]
fn an_id_is_unique_across_the_four_lists() {
    for (from, to) in [
        ("r_get", "w_gain"),
        ("d_erase", "r_ident"),
        ("w_end", "diag"),
    ] {
        let (id, m) = refused(|v| {
            if to == "diag" {
                v["opt_ins"][0]["id"] = json!(from);
            } else {
                entry_mut(v, to)["id"] = json!(from);
            }
        });
        assert_eq!(id, from);
        assert!(m.starts_with("the id is used twice"), "{m}");
    }
}

#[test]
fn a_regex_outside_the_portable_subset_is_refused() {
    let bad = [
        "(?=G)G\\?\\n",
        "(?!x)x",
        "(?<=a)b",
        "(G)\\1",
        "(?P<k>G)",
        "(?i)g",
        "^G",
        "G$",
        "\\w+",
        "\\s",
        "\\bG",
        "\\x4",
        "\\xZZ",
        "\\",
        "*G",
        "G{2",
        "G{,3}",
        "G{3,1}",
        "G{1001}",
        "G{99999}",
        "G{1,x}",
        "G*?",
        "G++",
        "G{2}{3}",
        "(G",
        "(*G)",
        "G|*",
        "G)",
        "G]",
        "G}",
        "[G",
        "[]",
        "[[]",
        "[a-]",
        "[a&&b]",
        "[a~~b]",
        "[^^]",
        "[z-a]",
        "[\\d-z]",
        "[a-\\d]",
        "[\\q]",
        "\u{e9}",
        "\t",
        "(?:(?:(?:(?:G{1000}){1000}){1000}){1000})",
    ];
    for p in bad {
        let (id, m) = refused(|v| entry_mut(v, "r_get")["match"]["pattern"] = json!(p));
        assert_eq!(id, "r_get");
        assert!(
            m.starts_with("the regex is outside the portable subset"),
            "{p:?}: {m}"
        );
    }
    let (_, m) = refused(|v| entry_mut(v, "r_get")["match"]["pattern"] = json!(1));
    assert!(m.ends_with("the pattern is not a text"), "{m}");
    let good = [
        "",
        "G|M",
        "(G|)M",
        "(?:G)+",
        "[GM]\\?\\n",
        "[^\\x00-\\x1f]{1,3}",
        "\\d{2,}\\.\\-\\/\\{\\}\\[\\]\\(\\)\\|\\*\\+\\?\\^\\$\\\\",
        "[\\]\\[\\-\\^\\d]",
        "\\x7f\\xFF.\\r\\t",
        "a{0}b{3}c{1,1000}",
    ];
    for p in good {
        assert!(
            load_with(|v| entry_mut(v, "r_get")["match"]["pattern"] = json!(p)).is_ok(),
            "{p:?}"
        );
    }
}

#[test]
fn layouts_are_checked() {
    let (id, m) = refused(|v| {
        let copy = v["frame_layouts"][0].clone();
        v["frame_layouts"].as_array_mut().unwrap().push(copy);
    });
    assert_eq!(
        (id.as_str(), m.as_str()),
        ("blk_req", "the layout is defined twice")
    );
    let (id, m) = refused(|v| layout_mut(v, "blk_req")["fields"][1]["name"] = json!("op"));
    assert_eq!(
        (id.as_str(), m.as_str()),
        ("blk_req", "a field name is used twice")
    );
    let (_, m) = refused(|v| layout_mut(v, "blk_write")["length"]["field"] = json!("size"));
    assert_eq!(m, "the length field size is not a field of the layout");
    let (id, m) = refused(|v| layout_mut(v, "env")["payload"]["layout"] = json!("nope"));
    assert_eq!(
        (id.as_str(), m.as_str()),
        ("env", "the payload names the undeclared layout nope")
    );
    let (_, m) = refused(|v| layout_mut(v, "env")["payload"]["layout"] = json!("env"));
    assert_eq!(m, "the payload layouts form a cycle");
    // a schema-valid number that no layout field can hold
    let e =
        load_with(|v| layout_mut(v, "blk_req")["fields"][0]["offset"] = json!(1e20)).unwrap_err();
    assert!(matches!(e, ProtoError::Spec { .. }), "{e}");
    // the schema first
    let e = load_with(|v| layout_mut(v, "blk_req")["kind"] = json!("ternary")).unwrap_err();
    assert!(matches!(e, ProtoError::Spec { .. }), "{e}");
}

#[test]
fn the_image_policy_is_checked_against_the_block_plan() {
    let (id, m) = refused(|v| v["image_policy"]["writable"][0]["length"] = json!(9));
    assert_eq!(
        (id.as_str(), m.as_str()),
        ("body", "the range 2..11 leaves the 10-byte image")
    );
    let (id, m) = refused(|v| v["image_policy"]["preserved"][0]["length"] = json!(3));
    assert_eq!(
        (id.as_str(), m.as_str()),
        (
            "body",
            "the writable range overlaps the preserved range head"
        )
    );
    let (id, m) = refused(|v| {
        let w =
            json!({"id": "more", "start": 9, "length": 1, "evidence": "?", "source": ["capture"]});
        v["image_policy"]["writable"]
            .as_array_mut()
            .unwrap()
            .push(w);
    });
    assert_eq!(
        (id.as_str(), m.as_str()),
        (
            "more",
            "the writable range overlaps the writable range body"
        )
    );
    let (id, _) = refused(|v| v["image_policy"]["preserved"][1]["id"] = json!("body"));
    assert_eq!(id, "body");
    let (id, m) = refused(|v| {
        v.as_object_mut().unwrap().remove("block_plan");
    });
    assert_eq!(
        (id.as_str(), m.as_str()),
        ("image_policy", "needs a block_plan (the image size)")
    );
    // static preserved parts may overlap each other
    assert!(load_with(|v| {
        let p =
            json!({"id": "head2", "start": 1, "length": 1, "evidence": "?", "source": ["capture"]});
        v["image_policy"]["preserved"]
            .as_array_mut()
            .unwrap()
            .push(p);
    })
    .is_ok());
}

#[test]
fn refinements_and_resolvers_must_fit_the_pack_type() {
    let rules = load_with(|_| {}).unwrap();
    assert!(rules.bind(&["demo_even"], &["demo_marked"]).is_ok());
    let err = |r: crate::Result<()>| match r {
        Err(ProtoError::Rules { id, message }) => (id, message),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        err(rules.bind(&[], &["demo_marked"])),
        (
            "demo_even".into(),
            "the pack type provides no refinement demo_even".into()
        )
    );
    assert_eq!(
        err(rules.bind(&["demo_even", "extra"], &["demo_marked"])),
        (
            "extra".into(),
            "the pack type provides the refinement extra, which no entry names".into()
        )
    );
    assert_eq!(
        err(rules.bind(&["demo_even"], &[])),
        (
            "demo_marked".into(),
            "the pack type provides no resolver demo_marked".into()
        )
    );
    assert_eq!(
        err(rules.bind(&["demo_even"], &["demo_marked", "more"])),
        (
            "more".into(),
            "the pack type provides the resolver more, which no entry names".into()
        )
    );
}

struct Broken;

impl GatePack for Broken {
    const ID: &'static str = "broken";
    const PROTOCOL: &'static str = "{ not json";
    const REFINEMENTS: &'static [Refinement] = &[];
    const RESOLVERS: &'static [Resolver] = &[];
}

struct Empty;

impl GatePack for Empty {
    const ID: &'static str = "empty";
    const PROTOCOL: &'static str = "{}";
    const REFINEMENTS: &'static [Refinement] = &[];
    const RESOLVERS: &'static [Resolver] = &[];
}

struct Unbound;

impl GatePack for Unbound {
    const ID: &'static str = "unbound";
    const PROTOCOL: &'static str = DEMO_PROTOCOL;
    const REFINEMENTS: &'static [Refinement] = &[];
    const RESOLVERS: &'static [Resolver] = &[];
}

#[test]
fn a_pack_type_with_a_broken_dictionary_or_missing_names_gets_no_gate() {
    assert!(matches!(
        Gate::<Broken>::new(Read, &Session::default()),
        Err(ProtoError::Spec { .. })
    ));
    assert!(matches!(
        Gate::<Unbound>::new(Read, &Session::default()),
        Err(ProtoError::Rules { id, .. }) if id == "demo_even"
    ));
    assert!(crate::ImagePolicy::<Broken>::load().is_err());
    assert!(matches!(
        Gate::<Empty>::new(Read, &Session::default()),
        Err(ProtoError::Spec { .. })
    ));
}

#[test]
fn the_protocol_of_the_machines_refuses_broken_rules_too() {
    let mut v = demo_json();
    entry_mut(&mut v, "r_get")["match"]["pattern"] = json!("(?=x)");
    assert!(matches!(
        crate::Protocol::from_value(&v),
        Err(ProtoError::Rules { id, .. }) if id == "r_get"
    ));
}

// ---------------------------------------------------------------------------------------------- deciding

#[test]
fn each_match_kind_admits() {
    let g = demo(Read, &[]);
    assert_eq!(admits(&g, b"ID\n"), "r_ident");
    assert_eq!(admits(&g, b"G?\n"), "r_get");
    assert_eq!(admits(&g, &rd(0, 4)), "r_block");
    assert_eq!(admits(&g, &ctl(1, 0, 16, 1)), "r_ctl");
    assert_eq!(admits(&g, b"NAME=A\n"), "r_name");
    let w = demo(Write, &[]);
    assert_eq!(admits(&w, &wr(0, &[1, 2, 3, 4])), "w_block");
    assert_eq!(admits(&w, b"G 5\n"), "w_gain");
    assert_eq!(admits(&w, b"END\n"), "w_end");
    // the write path includes the read path; the write set is tried first
    assert_eq!(admits(&w, b"ID\n"), "r_ident");
    assert_eq!(admits(&w, &rd(4, 4)), "r_block");
}

#[test]
fn literal_and_regex_match_the_whole_frame() {
    let g = demo(Read, &[]);
    for f in [
        &b"ID\n\n"[..],
        b"ID",
        b"xID\n",
        b"G?\nG?\n",
        b"g?\n",
        b"G?\r",
    ] {
        assert_eq!(refuses(&g, f), not_admitted(Read), "{f:02x?}");
    }
}

#[test]
fn equals_one_of_and_range_at_and_around_their_edges() {
    let g = demo(Read, &[]);
    // equals: op 0x52
    let mut f = rd(0, 4);
    f[0] = 0x53;
    *f.last_mut().unwrap() = sum(&f[..3]);
    assert_eq!(refuses(&g, &f), not_admitted(Read));
    // equals on a nested 2-byte big-endian field
    assert_eq!(
        refuses(&g, &env(&inner(0x0201, 1, 0, 16, 1))),
        not_admitted(Read)
    );
    // one_of: sel 1 or 2
    for (sel, ok) in [(0, false), (1, true), (2, true), (3, false)] {
        assert_eq!(g.check(&ctl(sel, 0, 16, 1)).is_ok(), ok, "sel {sel}");
    }
    // range: mode 0..=3
    for (mode, ok) in [(0, true), (3, true), (4, false), (255, false)] {
        assert_eq!(g.check(&ctl(1, mode, 16, 1)).is_ok(), ok, "mode {mode}");
    }
    // text one_of
    assert_eq!(admits(&g, b"NAME=B\n"), "r_name");
    assert_eq!(refuses(&g, b"NAME=C\n"), not_admitted(Read));
    assert_eq!(refuses(&g, b"NAME\n"), not_admitted(Read));
    assert_eq!(refuses(&g, b"NAMX=A\n"), not_admitted(Read));
    // decimal range 0..=15
    let w = demo(Write, &[]);
    assert_eq!(admits(&w, b"G 0\n"), "w_gain");
    assert_eq!(admits(&w, b"G 15\n"), "w_gain");
    assert_eq!(admits(&w, b"G 015\n"), "w_gain");
    assert_eq!(refuses(&w, b"G 16\n"), denied("d_set"));
}

#[test]
fn address_ranges_at_and_around_their_edges() {
    let g = demo(Read, &[]);
    assert_eq!(admits(&g, &rd(6, 4)), "r_block");
    assert_eq!(admits(&g, &rd(0, 10)), "r_block");
    assert_eq!(refuses(&g, &rd(7, 4)), not_admitted(Read));
    assert_eq!(refuses(&g, &rd(0, 11)), not_admitted(Read));
    // the nested range: 16 <= addr and addr + n <= 4096 (4-byte and 2-byte little-endian fields)
    assert!(g.check(&ctl(1, 0, 16, 0)).is_ok());
    assert!(g.check(&ctl(1, 0, 15, 1)).is_err());
    assert!(g.check(&ctl(1, 0, 4090, 6)).is_ok());
    assert!(g.check(&ctl(1, 0, 4090, 7)).is_err());
    assert!(g.check(&ctl(1, 0, 0xffff_ffff, 0xffff)).is_err());
}

#[test]
fn frame_and_payload_lengths_at_and_around_their_edges() {
    let g = demo(Read, &[]);
    // frame_length 4..=4: a fifth byte before the checksum still parses, but is too long
    let five = sealed(vec![0x52, 0, 4, 0]);
    assert_eq!(refuses(&g, &five), not_admitted(Read));
    // payload_length 10..=10
    let mut p = inner(0x0102, 1, 0, 16, 1);
    p.push(0);
    assert_eq!(refuses(&g, &env(&p)), not_admitted(Read));
    let w = demo(Write, &[]);
    assert_eq!(admits(&w, &wr(0, &[9])), "w_block");
    assert_eq!(refuses(&w, &wr(0, &[])), not_admitted(Write));
    assert_eq!(refuses(&w, &wr(0, &[1, 2, 3, 4, 5])), not_admitted(Write));
}

#[test]
fn a_frame_with_broken_framing_does_not_match() {
    let g = demo(Read, &[]);
    let mut bad = rd(0, 4);
    *bad.last_mut().unwrap() ^= 1;
    let mut bad_env = ctl(1, 0, 16, 1);
    bad_env[0] = 0xaa;
    *bad_env.last_mut().unwrap() ^= 0x80;
    let mut long_env = ctl(1, 0, 16, 1);
    long_env[1] = 11;
    for f in [
        &bad[..],
        &[0x52, 0],
        &bad_env,
        &long_env,
        b"NAME=A",
        b"NAME=A\n\n",
        b"NAME=A\nX\n",
    ] {
        assert_eq!(refuses(&g, f), not_admitted(Read), "{f:02x?}");
    }
    let w = demo(Write, &[]);
    // the length field says 3 data bytes, there are 2
    let mut short = vec![0x57, 0, 3, 1, 2];
    short.push(sum(&short));
    for f in [
        &short[..],
        b"G 5",
        b"G 5x\n",
        b"G \n",
        b"G -1\n",
        b"G 1234567890123456789\n",
    ] {
        assert!(w.check(f).is_err(), "{f:02x?}");
    }
}

#[test]
fn checksum_and_payload_spans_that_leave_the_frame_do_not_match() {
    for (ck, payload) in [
        (
            json!({"kind": "sum8", "start": 3, "end": 1, "at": -1}),
            None,
        ),
        (
            json!({"kind": "sum8", "start": 0, "end": -1, "at": 99}),
            None,
        ),
        (
            json!({"kind": "sum8", "start": 0, "end": -1, "at": -99}),
            None,
        ),
        (
            json!({"kind": "sum8", "start": 0, "end": 99, "at": -1}),
            None,
        ),
        (
            json!({"kind": "sum8", "start": 0, "end": -1, "at": -1}),
            Some(json!({"start": 5, "end": 3})),
        ),
    ] {
        let g = variant(Read, |v| {
            layout_mut(v, "blk_req")["checksum"] = ck.clone();
            if let Some(p) = &payload {
                layout_mut(v, "blk_req")["payload"] = p.clone();
            }
        });
        assert_eq!(
            refuses(&g, &rd(0, 4)),
            not_admitted(Read),
            "{ck} {payload:?}"
        );
    }
    // a checksum from a positive index
    let g = variant(Read, |v| {
        layout_mut(v, "blk_req")["checksum"] =
            json!({"kind": "sum8", "start": 0, "end": 3, "at": 3})
    });
    assert_eq!(admits(&g, &rd(0, 4)), "r_block");
}

// ---- the checksum kinds of schema 1.2.0 (issue 473)

/// The two checksum bytes of `span` as ones16: written here with plain loops, apart from the gate's arithmetic.
fn ones16(span: &[u8], le: bool) -> [u8; 2] {
    let mut data = span.to_vec();
    if data.len() % 2 == 1 {
        data.push(0);
    }
    let mut total: u32 = 0;
    for w in data.chunks(2) {
        total += if le {
            u32::from(w[1]) << 8 | u32::from(w[0])
        } else {
            u32::from(w[0]) << 8 | u32::from(w[1])
        };
    }
    while total > 0xffff {
        total = (total & 0xffff) + (total >> 16);
    }
    let ck = !(total as u16);
    if le {
        ck.to_le_bytes()
    } else {
        ck.to_be_bytes()
    }
}

/// A read request `52 addr len` sealed with a ones16 checksum over `start..3`, in the order `le`.
fn rd_ones16(addr: u8, len: u8, start: usize, le: bool) -> Vec<u8> {
    let mut f = vec![0x52, addr, len];
    f.extend(ones16(&f[start..], le));
    f
}

/// A read request sealed with an inv_sum8_plus byte.
fn rd_inv(addr: u8, len: u8, constant: u8) -> Vec<u8> {
    let mut f = vec![0x52, addr, len];
    f.push((255 - sum(&f)).wrapping_add(constant));
    f
}

/// A gate whose `blk_req` layout has the checksum `ck` at schema `version`; `r_block` takes frames of `len` bytes.
fn with_kind(path: GatePath, ck: Value, len: u64) -> Gate<DemoPack> {
    variant(path, |v| {
        v["schema_version"] = json!("1.2.0");
        layout_mut(v, "blk_req")["checksum"] = ck;
        entry_mut(v, "r_block")["match"]["where"][1] = json!({"frame_length": [len, len]});
    })
}

#[test]
fn a_ones16_checksum_decides_the_match_for_both_orders_and_span_lengths() {
    for le in [false, true] {
        let order = if le { "le" } else { "be" };
        // the span of three bytes (odd) and of two (even)
        for start in [0usize, 1] {
            let ck =
                json!({"kind": "ones16", "start": start, "end": -2, "at": -2, "byte_order": order});
            let g = with_kind(Read, ck, 5);
            let good = rd_ones16(0, 4, start, le);
            assert_eq!(admits(&g, &good), "r_block", "{order} {start}");
            // one changed checksum byte, one changed span byte, the checksum bytes in the other order
            for at in [3, 4] {
                let mut bad = good.clone();
                bad[at] ^= 1;
                assert_eq!(
                    refuses(&g, &bad),
                    not_admitted(Read),
                    "{order} {start} {at}"
                );
            }
            let mut bad = good.clone();
            bad[2] ^= 1;
            assert_eq!(refuses(&g, &bad), not_admitted(Read));
            let mut swapped = good.clone();
            swapped.swap(3, 4);
            assert_ne!(good, swapped);
            assert_eq!(refuses(&g, &swapped), not_admitted(Read));
        }
    }
}

#[test]
fn a_ones16_checksum_folds_every_carry_and_counts_a_stored_checksum_inside_the_span_as_zero() {
    // 0xffff + 0xffff + 0x0001 = 0x1ffff needs a second fold; the sum 0 and the sum 0xffff have no special case
    for (frame, ok) in [
        (vec![0xff, 0xff, 0xff, 0xff, 0x00, 0x01, 0xff, 0xfe], true),
        (vec![0x00, 0x00, 0xff, 0xff], true),
        (vec![0xff, 0xff, 0x00, 0x00], true),
        (vec![0xff, 0xff, 0xff, 0xff], false),
    ] {
        let n = frame.len() as i64;
        for order in ["be", "le"] {
            let ck =
                json!({"kind": "ones16", "start": 0, "end": -2, "at": -2, "byte_order": order});
            let g = variant(Read, |v| {
                v["schema_version"] = json!("1.2.0");
                layout_mut(v, "blk_req")["checksum"] = ck;
                set_where(v, "r_block", json!([{"frame_length": [n, n]}]));
            });
            assert_eq!(g.check(&frame).is_ok(), ok, "{frame:02x?} {order}");
        }
    }
    // the stored checksum is the third and fourth byte of a span that covers the whole frame
    let g = variant(Read, |v| {
        v["schema_version"] = json!("1.2.0");
        layout_mut(v, "blk_req")["checksum"] =
            json!({"kind": "ones16", "start": 0, "end": -1, "at": 2, "byte_order": "be"});
        set_where(v, "r_block", json!([{"frame_length": [5, 5]}]));
    });
    // the span is the first four bytes: 0x5201 + 0x0000 (the stored bytes count as zero) = 0x5201, stored as 0xadfe
    assert_eq!(admits(&g, &[0x52, 0x01, 0xad, 0xfe, 0x04]), "r_block");
    assert_eq!(
        refuses(&g, &[0x52, 0x01, 0xad, 0xfd, 0x04]),
        not_admitted(Read)
    );
}

#[test]
fn an_odd_ones16_span_ends_with_a_zero_byte_and_not_with_the_next_byte_of_the_frame() {
    for order in ["be", "le"] {
        // the span is the first three bytes, then one byte that no checksum covers, then the checksum
        let ck = json!({"kind": "ones16", "start": 0, "end": 3, "at": -2, "byte_order": order});
        let g = with_kind(Read, ck, 6);
        let mut good = vec![0x52, 0, 4, 9];
        good.extend(ones16(&good[..3], order == "le"));
        assert_eq!(admits(&g, &good), "r_block");
        let mut next_byte_added = vec![0x52, 0, 4, 9];
        next_byte_added.extend(ones16(&next_byte_added[..4], order == "le"));
        assert_eq!(refuses(&g, &next_byte_added), not_admitted(Read));
    }
}

#[test]
fn an_inv_sum8_plus_checksum_inverts_the_sum_first_and_then_adds_the_constant() {
    for constant in [0u8, 1, 90, 255] {
        let ck =
            json!({"kind": "inv_sum8_plus", "start": 0, "end": -1, "at": -1, "constant": constant});
        let g = with_kind(Read, ck, 4);
        let good = rd_inv(0, 4, constant);
        assert_eq!(admits(&g, &good), "r_block", "{constant}");
        // the plain sum8 byte, the byte of NOT(sum + constant), one changed span byte
        let mut plain = good.clone();
        plain[3] = sum(&good[..3]);
        let mut not_plus = good.clone();
        not_plus[3] = !sum(&good[..3]).wrapping_add(constant);
        let mut span = good.clone();
        span[2] ^= 1;
        for bad in [plain, not_plus, span] {
            if bad != good {
                assert_eq!(refuses(&g, &bad), not_admitted(Read), "{constant}");
            }
        }
    }
    // a span of the first byte only
    let ck = json!({"kind": "inv_sum8_plus", "start": 0, "end": 1, "at": -1, "constant": 5});
    let g = variant(Read, |v| {
        v["schema_version"] = json!("1.2.0");
        layout_mut(v, "blk_req")["checksum"] = ck;
        set_where(v, "r_block", json!([{"frame_length": [4, 4]}]));
    });
    // the span is the first byte only (0x52): 0x52 inverts to 0xad, plus 5 is 0xb2
    assert_eq!(admits(&g, &[0x52, 0, 0, 0xb2]), "r_block");
    assert_eq!(refuses(&g, &[0x52, 0, 0, 0xad]), not_admitted(Read));
    // the stored byte inside the span is summed as it is: 0x52 + 0x00 + 0x00 + x, x = !(0x52 + x)
    // is 0xff - 0x52 - x, so 2x = 0xad (odd): no byte satisfies it and no frame matches
    let g = with_kind(
        Read,
        json!({"kind": "inv_sum8_plus", "start": 0, "end": 4, "at": 3, "constant": 0}),
        4,
    );
    let g1 = variant(Read, |v| {
        v["schema_version"] = json!("1.2.0");
        layout_mut(v, "blk_req")["checksum"] =
            json!({"kind": "inv_sum8_plus", "start": 0, "end": 4, "at": 3, "constant": 1});
        set_where(v, "r_block", json!([{"frame_length": [4, 4]}]));
    });
    // constant 1: x = 255 - (0x52 + x) + 1, so 2x = 0xae and x = 0x57
    assert_eq!(admits(&g1, &[0x52, 0, 0, 0x57]), "r_block");
    assert_eq!(refuses(&g1, &[0x52, 0, 0, 0xb2]), not_admitted(Read));
    for x in 0..=255u8 {
        assert!(g.check(&[0x52, 0, 0, x]).is_err(), "{x}");
    }
}

#[test]
fn a_frame_too_short_for_the_span_or_the_stored_checksum_does_not_match() {
    let ones = with_kind(
        Read,
        json!({"kind": "ones16", "start": 0, "end": -2, "at": -2, "byte_order": "be"}),
        5,
    );
    // a frame that is cut leaves the span or the stored checksum
    let good = rd_ones16(0, 4, 0, false);
    assert_eq!(admits(&ones, &good), "r_block");
    for cut in 0..good.len() {
        assert!(ones.check(&good[..cut]).is_err(), "{cut}");
    }
    for ck in [
        json!({"kind": "ones16", "start": 0, "end": 99, "at": -2, "byte_order": "be"}),
        json!({"kind": "ones16", "start": 0, "end": -2, "at": -1, "byte_order": "be"}),
        json!({"kind": "ones16", "start": 0, "end": -2, "at": 99, "byte_order": "be"}),
        json!({"kind": "ones16", "start": 3, "end": 1, "at": -2, "byte_order": "be"}),
        json!({"kind": "inv_sum8_plus", "start": 0, "end": 99, "at": -1, "constant": 0}),
        json!({"kind": "inv_sum8_plus", "start": 0, "end": -1, "at": 99, "constant": 0}),
    ] {
        for f in [rd_ones16(0, 4, 0, false), rd_inv(0, 4, 0)] {
            let g = with_kind(Read, ck.clone(), f.len() as u64);
            assert_eq!(refuses(&g, &f), not_admitted(Read), "{ck} {f:02x?}");
        }
    }
}

#[test]
fn the_new_kinds_admit_nothing_that_no_entry_admits_and_deny_still_wins() {
    let ck = json!({"kind": "ones16", "start": 0, "end": -2, "at": -2, "byte_order": "be"});
    // a correct checksum of a new kind, but no entry matches the op byte
    let g = with_kind(Read, ck.clone(), 5);
    let mut other = vec![0x41, 0, 4];
    other.extend(ones16(&other, false));
    assert_eq!(refuses(&g, &other), not_admitted(Read));
    // a deny entry on the same layout wins over the allow entry whose layout uses the new kind
    let g = variant(Read, |v| {
        v["schema_version"] = json!("1.2.0");
        layout_mut(v, "blk_req")["checksum"] = ck.clone();
        entry_mut(v, "r_block")["match"]["where"][1] = json!({"frame_length": [5, 5]});
        v["deny"].as_array_mut().unwrap().push(json!({
            "id": "d_new_kind",
            "match": {"kind": "structured", "layout": "blk_req", "where": [{"field": "addr", "equals": 0}]},
            "evidence": "?", "source": ["capture"]
        }));
    });
    assert_eq!(
        refuses(&g, &rd_ones16(0, 4, 0, false)),
        denied("d_new_kind")
    );
    assert_eq!(admits(&g, &rd_ones16(1, 4, 0, false)), "r_block");
    // a frame of the write set only is refused on the read path, with a new kind as well
    let inv = |path| {
        variant(path, |v| {
            v["schema_version"] = json!("1.2.0");
            layout_mut(v, "blk_write")["checksum"] =
                json!({"kind": "inv_sum8_plus", "start": 0, "end": -1, "at": -1, "constant": 3});
        })
    };
    let mut f = vec![0x57, 0, 2, 1, 2];
    f.push((255 - sum(&f)).wrapping_add(3));
    assert_eq!(admits(&inv(Write), &f), "w_block");
    assert_eq!(refuses(&inv(Read), &f), not_admitted(Read));
}

/// The loader checks the kinds of schema 1.2.0: they need that version, an unknown kind never loads, and both
/// refusals name the layout, also for a layout that no entry names.
#[test]
fn the_loader_needs_schema_1_2_0_for_a_new_kind_and_refuses_an_unknown_kind() {
    let kinds = [
        json!({"kind": "ones16", "start": 0, "end": -2, "at": -2, "byte_order": "be"}),
        json!({"kind": "inv_sum8_plus", "start": 0, "end": -1, "at": -1, "constant": 1}),
    ];
    let with = |version: &str, ck: &Value| {
        let mut v = demo_json();
        v["schema_version"] = json!(version);
        let mut unused = layout_mut(&mut v, "blk_req").clone();
        unused["key"] = json!("unused");
        unused["checksum"] = ck.clone();
        v["frame_layouts"].as_array_mut().unwrap().push(unused);
        v
    };
    for ck in &kinds {
        let kind = ck["kind"].as_str().unwrap();
        let ok = with("1.2.0", ck);
        assert!(Rules::load(&ok).is_ok(), "{kind}");
        assert!(crate::Protocol::from_value(&ok).is_ok(), "{kind}");
        let old = with("1.1.0", ck);
        for e in [
            Rules::load(&old).unwrap_err(),
            crate::Protocol::from_value(&old).unwrap_err(),
        ] {
            let ProtoError::Rules { id, message } = e else {
                panic!("not refused by the rules check: {e:?}")
            };
            assert_eq!(id, "unused");
            assert!(
                message.contains(kind) && message.contains("1.2.0"),
                "{message}"
            );
            assert!(!message.contains("not supported yet"), "{message}");
        }
    }
    for version in ["1.1.0", "1.2.0"] {
        let bad = with(
            version,
            &json!({"kind": "crc8", "start": 0, "end": -1, "at": -1}),
        );
        for e in [
            Rules::load(&bad).unwrap_err(),
            crate::Protocol::from_value(&bad).unwrap_err(),
        ] {
            let ProtoError::Rules { id, message } = e else {
                panic!("not refused by the rules check: {e:?}")
            };
            assert_eq!(id, "unused");
            assert!(message.contains("crc8"), "{message}");
        }
    }
}

#[test]
fn a_nested_payload_that_does_not_parse_does_not_match() {
    let g = variant(Read, |v| {
        set_where(
            v,
            "r_ctl",
            json!([{"payload": [{"field": "sel", "equals": 1}]}]),
        );
    });
    assert_eq!(admits(&g, &ctl(1, 0, 0, 0)), "r_ctl");
    assert_eq!(refuses(&g, &env(&[1, 2, 1])), not_admitted(Read));
}

#[test]
fn a_predicate_of_the_wrong_value_kind_never_matches() {
    let g = variant(Write, |v| {
        set_where(
            v,
            "w_gain",
            json!([{"field": "key", "equals": 7}, {"field": "value", "range": [0, 15]}]),
        );
        set_where(v, "w_end", json!([{"field": "op", "equals": "W"}]));
        entry_mut(v, "w_end")["match"]["layout"] = json!("blk_write");
        entry_mut(v, "w_end")["match"]["kind"] = json!("structured");
        entry_mut(v, "w_end")["match"]
            .as_object_mut()
            .unwrap()
            .remove("bytes");
        set_where(v, "w_any_mode", json!([{"field": "key", "range": [0, 9]}]));
        entry_mut(v, "w_any_mode")
            .as_object_mut()
            .unwrap()
            .remove("opt_in");
        set_where(
            v,
            "w_mode",
            json!([{"address_range": {"address": "key", "length": "value", "lo": 0, "hi": 99}}]),
        );
        entry_mut(v, "w_mode")
            .as_object_mut()
            .unwrap()
            .remove("refinement");
        v.as_object_mut().unwrap().remove("deny");
    });
    for f in [&b"G 5\n"[..], &wr(0, &[1]), b"M 3\n"] {
        let r = g.check(f);
        assert!(
            r.is_err() || r.as_ref().unwrap().entry() == "w_block",
            "{f:02x?}: {r:?}"
        );
    }
    assert_eq!(refuses(&g, b"G 5\n"), not_admitted(Write));
    assert_eq!(refuses(&g, b"M 3\n"), not_admitted(Write));
}

#[test]
fn a_refinement_narrows_what_the_kit_matcher_accepts() {
    let w = demo(Write, &[]);
    assert_eq!(admits(&w, b"M 4\n"), "w_mode");
    // the kit matcher of w_mode accepts 3; the refinement does not; the deny entry then refuses it
    assert_eq!(refuses(&w, b"M 3\n"), denied("d_set"));
    let rules = load_with(|v| {
        v.as_object_mut().unwrap().remove("deny");
    })
    .unwrap();
    let w = Gate::<DemoPack>::with_rules(
        rules,
        DemoPack::REFINEMENTS,
        Write,
        &session(&[], None, Some(10)),
    )
    .unwrap();
    // without the deny entry, the refusal names the entry that matched but whose opt-in is off
    assert_eq!(
        refuses(&w, b"M 3\n"),
        Refusal::OptInDisabled {
            entry: "w_any_mode".into(),
            opt_in: "expert".into()
        }
    );
    assert_eq!(admits(&w, b"M 0\n"), "w_mode");
}

#[test]
fn deny_wins_and_is_lifted_only_when_every_admitter_is_excepted() {
    let r = demo(Read, &[]);
    // r_get admits "M?", d_mode_query denies it
    assert_eq!(admits(&r, b"G?\n"), "r_get");
    assert_eq!(refuses(&r, b"M?\n"), denied("d_mode_query"));
    assert_eq!(refuses(&r, b"ERASE\n"), denied("d_erase"));
    let w = demo(Write, &[]);
    assert_eq!(admits(&w, b"M 2\n"), "w_mode");
    // with expert, w_any_mode admits too and is not excepted: still denied
    let x = demo(Write, &["expert"]);
    assert_eq!(refuses(&x, b"M 2\n"), denied("d_set"));
    assert_eq!(refuses(&x, b"M 5\n"), denied("d_set"));
    // a frame no entry admits but a deny entry matches
    assert_eq!(refuses(&w, b"Q 1\n"), denied("d_set"));
}

#[test]
fn write_set_frames_are_refused_on_the_read_path() {
    let r = demo(Read, &["expert"]);
    assert_eq!(refuses(&r, b"END\n"), not_admitted(Read));
    assert_eq!(refuses(&r, &wr(0, &[1])), not_admitted(Read));
    assert_eq!(refuses(&r, b"G 5\n"), denied("d_set"));
}

#[test]
fn a_read_only_opt_in_never_opens_on_the_write_path() {
    let disabled = Refusal::OptInDisabled {
        entry: "r_diag".into(),
        opt_in: "diag".into(),
    };
    assert_eq!(refuses(&demo(Read, &[]), b"DIAG\n"), disabled);
    assert_eq!(admits(&demo(Read, &["diag"]), b"DIAG\n"), "r_diag");
    assert_eq!(refuses(&demo(Write, &["diag"]), b"DIAG\n"), disabled);
    // a read and write opt-in opens on both
    let any = |path| {
        Gate::<DemoPack>::new(path, &session(&["expert"], None, Some(10)))
            .unwrap()
            .check(b"M 77\n")
    };
    assert!(matches!(any(Write), Err(Refusal::Denied { .. })));
    let wide = variant(Write, |v| {
        v.as_object_mut().unwrap().remove("deny");
    });
    assert!(matches!(
        wide.check(b"M 77\n"),
        Err(Refusal::OptInDisabled { entry, opt_in }) if entry == "w_any_mode" && opt_in == "expert"
    ));
}

#[test]
fn enabling_an_undeclared_opt_in_is_an_error() {
    let e = Gate::<DemoPack>::new(Read, &session(&["diag", "nope"], None, None))
        .err()
        .unwrap();
    assert_eq!(e.to_string(), "nope: enabling an undeclared opt-in");
}

#[test]
fn a_missing_or_low_session_bound_refuses_with_the_bound() {
    let exceeded = Refusal::BoundExceeded {
        entry: "r_block".into(),
        bound: "image_length".into(),
    };
    let g = |bound| Gate::<DemoPack>::new(Read, &session(&[], None, bound)).unwrap();
    assert_eq!(admits(&g(Some(10)), &rd(6, 4)), "r_block");
    assert_eq!(refuses(&g(Some(6)), &rd(6, 4)), exceeded);
    assert_eq!(admits(&g(Some(6)), &rd(2, 4)), "r_block");
    assert_eq!(refuses(&g(None), &rd(0, 1)), exceeded);
    // a failing predicate after the bound still means no match; two bounds name the first
    let v = variant(Read, |v| {
        set_where(
            v,
            "r_block",
            json!([
                {"address_range": {"address": "addr", "length": "len", "lo": 0, "hi": 10, "bound": "first"}},
                {"address_range": {"address": "addr", "length": "len", "lo": 0, "hi": 10, "bound": "second"}},
                {"field": "op", "equals": 82}
            ]),
        )
    });
    assert_eq!(
        refuses(&v, &rd(0, 4)),
        Refusal::BoundExceeded {
            entry: "r_block".into(),
            bound: "first".into()
        }
    );
    let mut f = rd(0, 4);
    f[0] = 0x51;
    *f.last_mut().unwrap() = sum(&f[..3]);
    assert_eq!(refuses(&v, &f), not_admitted(Read));
    // a bound never lifts a deny
    let d = variant(Read, |v| {
        entry_mut(v, "d_erase")["match"] = entry_mut(v, "r_block")["match"].clone();
    });
    assert_eq!(refuses(&d, &rd(0, 4)), denied("d_erase"));
}

#[test]
fn a_target_identity_and_a_session_bound_only_narrow() {
    let frames: Vec<Vec<u8>> = vec![
        b"ID\n".to_vec(),
        b"G?\n".to_vec(),
        b"M?\n".to_vec(),
        b"DIAG\n".to_vec(),
        b"END\n".to_vec(),
        b"G 5\n".to_vec(),
        b"M 4\n".to_vec(),
        b"M 3\n".to_vec(),
        b"NAME=A\n".to_vec(),
        rd(0, 4),
        rd(4, 4),
        rd(6, 4),
        rd(8, 2),
        wr(0, &[1, 2]),
        wr(6, &[1, 2, 3, 4]),
        wr(8, &[1]),
        ctl(1, 2, 16, 4),
    ];
    let (mut by_target, mut by_bound) = (0, 0);
    for path in [Read, Write] {
        for opt_ins in [&[][..], &["diag"], &["expert"]] {
            let base = Gate::<DemoPack>::new(path, &session(opt_ins, None, Some(10))).unwrap();
            for (target, bound) in [
                (Some("DEMO1"), Some(10)),
                (Some("OTHER"), Some(10)),
                (None, Some(6)),
                (Some("OTHER"), Some(6)),
                (None, None),
            ] {
                let narrow = Gate::<DemoPack>::new(path, &session(opt_ins, target, bound)).unwrap();
                for f in &frames {
                    match (base.check(f), narrow.check(f)) {
                        (Ok(a), Ok(b)) => assert_eq!(a.entry(), b.entry()),
                        (Err(_), Ok(b)) => panic!("{f:02x?}: narrowing admitted {}", b.entry()),
                        (Ok(_), Err(_)) if bound == Some(10) => by_target += 1,
                        (Ok(_), Err(_)) => by_bound += 1,
                        (Err(_), Err(_)) => {}
                    }
                }
            }
        }
    }
    assert!(by_target > 0 && by_bound > 0, "{by_target} {by_bound}");
}

#[test]
fn refusals_and_paths_have_readable_texts() {
    assert_eq!(denied("d").to_string(), "denied by d");
    assert_eq!(
        not_admitted(Read).to_string(),
        "not admitted on the read path"
    );
    assert_eq!(
        not_admitted(Write).to_string(),
        "not admitted on the write path"
    );
    let o = Refusal::OptInDisabled {
        entry: "e".into(),
        opt_in: "o".into(),
    };
    assert_eq!(o.to_string(), "e needs the opt-in o on this path");
    let b = Refusal::BoundExceeded {
        entry: "e".into(),
        bound: "b".into(),
    };
    assert_eq!(b.to_string(), "e exceeds the session bound b");
    let e = ProtoError::Rules {
        id: "x".into(),
        message: "y".into(),
    };
    assert_eq!(e.to_string(), "x: y");
}

#[test]
fn gate_actions_turn_sends_into_gated_frames_and_stop_at_a_refusal() {
    let g = demo(Read, &[]);
    let out = g
        .gate_actions(vec![Action::Wait(5), Action::Send(b"ID\n".to_vec())])
        .unwrap();
    assert!(matches!(&out[0], GatedAction::Other(Action::Wait(5))));
    let GatedAction::Send(f) = out.into_iter().nth(1).unwrap() else {
        panic!("not a send");
    };
    assert_eq!(f.entry(), "r_ident");
    assert_eq!(f.into_send(), b"ID\n");
    let e = g
        .gate_actions(vec![Action::Send(b"END\n".to_vec()), Action::Wait(1)])
        .unwrap_err();
    assert_eq!(e, not_admitted(Read));
}

#[test]
fn a_refinement_sees_the_fields_of_the_entry_layout() {
    fn seen(v: &crate::FrameView<'_>) -> bool {
        v.field("key") == Some(&FieldValue::Text("M".into()))
            && v.int("key").is_none()
            && v.payload().is_none()
            && v.bytes().ends_with(b"\n")
    }
    static SEEN: [Refinement; 1] = [Refinement {
        name: "demo_even",
        accepts: seen,
    }];
    let rules = load_with(|_| {}).unwrap();
    let g =
        Gate::<DemoPack>::with_rules(rules, &SEEN, Write, &session(&[], None, Some(10))).unwrap();
    assert_eq!(admits(&g, b"M 3\n"), "w_mode");
    // a refinement on a literal entry sees the bytes and no field
    fn plain(v: &crate::FrameView<'_>) -> bool {
        v.field("key").is_none() && v.bytes() == b"END\n"
    }
    static PLAIN: [Refinement; 1] = [Refinement {
        name: "demo_even",
        accepts: plain,
    }];
    let rules = load_with(|v| {
        entry_mut(v, "w_mode")
            .as_object_mut()
            .unwrap()
            .remove("refinement");
        entry_mut(v, "w_end")["refinement"] = json!("demo_even");
    })
    .unwrap();
    let g =
        Gate::<DemoPack>::with_rules(rules, &PLAIN, Write, &session(&[], None, Some(10))).unwrap();
    assert_eq!(admits(&g, b"END\n"), "w_end");
}

/// No public item takes rules, a matcher, a refinement or a protocol dictionary at run time: the public functions of
/// the gate and the write policy are exactly these, and the only way from bytes to a `GatedFrame` is `Gate::check`
/// (and `Gate::gate_actions`, which calls it).
#[test]
fn the_public_api_of_the_gate_takes_no_rules_at_run_time() {
    let sources = [
        include_str!("../gate/mod.rs"),
        include_str!("../gate/frame.rs"),
        include_str!("../gate/layout.rs"),
        include_str!("../gate/matcher.rs"),
        include_str!("../gate/rules.rs"),
        include_str!("../write_policy/mod.rs"),
        include_str!("../gate/vendor.rs"),
        include_str!("../gate/explain.rs"),
    ];
    let mut public: Vec<String> = sources
        .iter()
        .flat_map(|s| s.lines())
        .map(str::trim)
        .filter(|l| l.starts_with("pub fn "))
        .map(|l| l.trim_end_matches(" {").to_string())
        .collect();
    public.sort();
    let want = [
        "pub fn all_blocks(mut self) -> ApprovedImage",
        "pub fn approve(",
        "pub fn backup(&self) -> &[u8]",
        "pub fn bytes(&self) -> &[u8]",
        "pub fn bytes(&self) -> &[u8]",
        "pub fn check(&self, frame: &[u8]) -> std::result::Result<GatedFrame, Refusal>",
        "pub fn check_vendor(",
        "pub fn data(&self) -> &VendorData",
        "pub fn direction(&self) -> VendorDirection",
        "pub fn direction(&self) -> VendorDirection",
        "pub fn entry(&self) -> &str",
        "pub fn entry(&self) -> &str",
        "pub fn explain(&self, frame: &[u8]) -> Explanation",
        "pub fn field(&self, name: &str) -> Option<&FieldValue>",
        "pub fn gate_actions(",
        "pub fn image(&self) -> &[u8]",
        "pub fn index(&self) -> u16",
        "pub fn int(&self, name: &str) -> Option<u64>",
        "pub fn into_send(self) -> Vec<u8>",
        "pub fn is_all_blocks(&self) -> bool",
        "pub fn length(&self) -> usize",
        "pub fn load() -> Result<ImagePolicy<P>>",
        "pub fn new(path: GatePath, session: &Session<'_>) -> Result<Gate<P>>",
        "pub fn out(request: u8, value: u16, index: u16, data: Vec<u8>) -> VendorRequest",
        "pub fn path(&self) -> GatePath",
        "pub fn path(&self) -> GatePath",
        "pub fn path(&self) -> GatePath",
        "pub fn payload(&self) -> Option<&[u8]>",
        "pub fn read(request: u8, value: u16, index: u16, length: u16) -> VendorRequest",
        "pub fn request(&self) -> u8",
        "pub fn value(&self) -> u16",
    ];
    assert_eq!(public, want);
    // the two multi-line signatures: approve(&self, backup, image) and gate_actions(&self, actions)
    let all = sources.concat();
    assert!(all.contains(
        "pub fn approve(\n        &self,\n        backup: &[u8],\n        image: Vec<u8>,\n    )"
    ));
    assert!(
        all.contains("pub fn gate_actions(\n        &self,\n        actions: Vec<Action>,\n    )")
    );
    assert!(all
        .contains("pub fn check_vendor(\n        &self,\n        request: &VendorRequest,\n    )"));
    for s in &public {
        for word in [
            "Value",
            "Rules",
            "Matcher",
            "Refinement",
            "Entry",
            "PROTOCOL",
            "&str) ->",
        ] {
            assert!(
                !s.contains(word) || s.starts_with("pub fn field") || s.starts_with("pub fn int"),
                "{s}"
            );
        }
    }
    // the items of the compiled-in pack type: its id, its dictionary, its refinements and its resolvers
    let trait_body = sources[0]
        .split("pub trait GatePack {")
        .nth(1)
        .and_then(|rest| rest.split("\n}").next())
        .unwrap();
    let items: Vec<&str> = trait_body
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("const "))
        .collect();
    assert_eq!(
        items,
        [
            "const ID: &'static str;",
            "const PROTOCOL: &'static str;",
            "const REFINEMENTS: &'static [Refinement];",
            "const RESOLVERS: &'static [Resolver];",
        ]
    );
    assert_eq!(<DemoPack as GatePack>::ID, "demo");
    // the GatedFrame and GatedVendorRequest constructors are private to the gate module
    assert!(
        sources[1].contains("    pub(super) fn new(bytes: Vec<u8>, path: GatePath, entry: String)")
    );
    assert!(sources[6].contains(
        "    pub(super) fn new(request: VendorRequest, path: GatePath, entry: String) -> GatedVendorRequest"
    ));
}

// ---------------------------------------------------------------------------------------------- vendor requests

/// A made-up vendor table on the demo dictionary: two requests on both paths, one read-only request behind the
/// read-only opt-in `diag`, one request behind `expert` (read and write), one write-only request, and two deny entries.
fn vendor_table() -> Value {
    let m = |v: Value| {
        let mut v = v;
        v["evidence"] = json!("?");
        v["source"] = json!(["capture"]);
        v
    };
    json!({
        "requests": [
            m(json!({"id": "v_rate", "direction": "out", "request": 1, "value": {"lo": 0, "hi": 100}, "index": 0,
                     "length": {"min": 0, "max": 0}, "paths": ["read", "write"]})),
            m(json!({"id": "v_rate_wide", "direction": "out", "request": 1, "value": {"lo": 0, "hi": 200}, "index": 0,
                     "length": {"min": 0, "max": 0}, "paths": ["write"]})),
            m(json!({"id": "v_status", "direction": "in", "request": 2, "value": 0, "index": {"lo": 1, "hi": 3},
                     "length": {"min": 1, "max": 4}, "paths": ["read"], "opt_in": "diag"})),
            m(json!({"id": "v_expert", "direction": "out", "request": 3, "value": 7, "index": 0,
                     "length": {"min": 2, "max": 2}, "paths": ["read", "write"], "opt_in": "expert"})),
            m(json!({"id": "v_expert_plain", "direction": "out", "request": 3, "value": 7, "index": 0,
                     "length": {"min": 2, "max": 2}, "paths": ["write"]})),
        ],
        "deny": [
            m(json!({"id": "v_no_zero", "direction": "out", "request": 1, "value": 0, "index": 0,
                     "length": {"min": 0, "max": 0}})),
            m(json!({"id": "v_no_erase", "direction": "out", "request": 9, "value": {"lo": 0, "hi": 65535},
                     "index": {"lo": 0, "hi": 65535}, "length": {"min": 0, "max": 65535}})),
        ],
    })
}

fn with_vendor(v: &mut Value) {
    v["vendor_control"] = vendor_table();
}

fn vendor_gate(path: GatePath, opt_ins: &[&str]) -> Gate<DemoPack> {
    let rules = load_with(with_vendor).unwrap();
    Gate::with_rules(
        rules,
        DemoPack::REFINEMENTS,
        path,
        &session(opt_ins, None, None),
    )
    .unwrap()
}

fn vendor_mut<'a>(v: &'a mut Value, id: &str) -> &'a mut Value {
    for list in ["requests", "deny"] {
        if let Some(i) = v["vendor_control"][list]
            .as_array()
            .unwrap()
            .iter()
            .position(|e| e["id"] == id)
        {
            return &mut v["vendor_control"][list][i];
        }
    }
    panic!("no vendor entry {id}")
}

/// A refusal of the demo dictionary with the vendor table after `f`.
fn vendor_refused(f: impl FnOnce(&mut Value)) -> (String, String) {
    refused(|v| {
        with_vendor(v);
        f(v);
    })
}

#[test]
fn the_vendor_table_loads_and_a_dictionary_without_one_admits_no_request() {
    let rules = load_with(with_vendor).unwrap();
    assert_eq!(rules.vendor.len(), 5);
    assert_eq!(rules.vendor_deny.len(), 2);
    assert!(rules.vendor_deny.iter().all(|d| d.paths.is_empty()));
    let plain = demo(Read, &[]);
    assert_eq!(
        plain.check_vendor(&VendorRequest::out(1, 5, 0, vec![])),
        Err(not_admitted(Read))
    );
}

#[test]
fn a_vendor_id_is_unique_across_requests_deny_and_the_gate_lists() {
    for (target, id) in [
        ("v_rate", "r_ident"),
        ("v_no_zero", "d_set"),
        ("v_status", "diag"),
        ("v_no_erase", "v_rate"),
        ("v_expert", "v_rate"),
    ] {
        let (got, m) = vendor_refused(|v| vendor_mut(v, target)["id"] = json!(id));
        assert_eq!(got, id);
        assert!(m.starts_with("the id is used twice"), "{m}");
    }
}

#[test]
fn a_vendor_entry_with_an_undeclared_opt_in_is_refused() {
    let (id, m) = vendor_refused(|v| vendor_mut(v, "v_status")["opt_in"] = json!("nope"));
    assert_eq!(
        (id.as_str(), m.as_str()),
        ("v_status", "names the undeclared opt-in nope")
    );
}

#[test]
fn a_vendor_range_with_lo_above_hi_is_refused() {
    let (id, m) = vendor_refused(|v| vendor_mut(v, "v_rate")["value"] = json!({"lo": 9, "hi": 8}));
    assert_eq!(
        (id.as_str(), m.as_str()),
        ("v_rate", "the value range has lo 9 above hi 8")
    );
    let (id, m) =
        vendor_refused(|v| vendor_mut(v, "v_no_erase")["index"] = json!({"lo": 2, "hi": 1}));
    assert_eq!(
        (id.as_str(), m.as_str()),
        ("v_no_erase", "the index range has lo 2 above hi 1")
    );
}

#[test]
fn vendor_length_bounds_with_min_above_max_are_refused() {
    let (id, m) =
        vendor_refused(|v| vendor_mut(v, "v_status")["length"] = json!({"min": 5, "max": 4}));
    assert_eq!(
        (id.as_str(), m.as_str()),
        ("v_status", "the length bounds have min 5 above max 4")
    );
}

#[test]
fn an_empty_or_duplicated_vendor_path_list_is_refused() {
    let (id, m) = vendor_refused(|v| vendor_mut(v, "v_rate")["paths"] = json!([]));
    assert_eq!(
        (id.as_str(), m.as_str()),
        ("v_rate", "paths must name at least one path")
    );
    let (id, m) =
        vendor_refused(|v| vendor_mut(v, "v_rate")["paths"] = json!(["read", "write", "read"]));
    assert_eq!(
        (id.as_str(), m.as_str()),
        ("v_rate", "paths names read twice")
    );
}

#[test]
fn an_in_header_that_fills_the_in_buffer_is_refused() {
    let usb = |header: u64| {
        json!({"match": {"vendor_id": 1, "product_id": 2}, "interface": 0, "endpoint_out": 1, "endpoint_in": 129,
               "in_buffer_size": 8, "in_header_bytes": header, "send_timeout_ms": 1, "recv_timeout_ms": 1,
               "evidence": "?", "source": ["capture"]})
    };
    assert!(load_with(|v| v["usb"] = usb(7)).is_ok());
    for header in [8, 9] {
        let (id, m) = refused(|v| v["usb"] = usb(header));
        assert_eq!(id, "usb");
        assert_eq!(
            m,
            format!("in_header_bytes {header} must be below in_buffer_size 8")
        );
    }
}

#[test]
fn a_listed_vendor_request_is_admitted_with_its_fields_path_and_entry() {
    let g = vendor_gate(Read, &[]);
    let r = VendorRequest::out(1, 100, 0, vec![]);
    let gated = g.check_vendor(&r).unwrap();
    assert_eq!(gated.entry(), "v_rate");
    assert_eq!(gated.path(), Read);
    assert_eq!(gated.direction(), VendorDirection::Out);
    assert_eq!((gated.request(), gated.value(), gated.index()), (1, 100, 0));
    assert_eq!(gated.data(), &VendorData::Out(vec![]));
    let r = VendorRequest::read(2, 0, 3, 4);
    assert_eq!((r.direction(), r.length()), (VendorDirection::In, 4));
    let gated = vendor_gate(Read, &["diag"]).check_vendor(&r).unwrap();
    assert_eq!(gated.entry(), "v_status");
    assert_eq!(gated.data(), &VendorData::In(4));
    assert_eq!(VendorDirection::In.to_string(), "in");
    assert_eq!(VendorDirection::Out.to_string(), "out");
}

#[test]
fn every_vendor_field_must_be_inside_the_entry() {
    let g = vendor_gate(Read, &["diag"]);
    let refused = |r: VendorRequest| g.check_vendor(&r).unwrap_err();
    // value and index at and past their edges
    assert!(g.check_vendor(&VendorRequest::out(1, 1, 0, vec![])).is_ok());
    assert_eq!(
        refused(VendorRequest::out(1, 101, 0, vec![])),
        not_admitted(Read)
    );
    assert_eq!(
        refused(VendorRequest::out(1, 50, 1, vec![])),
        not_admitted(Read)
    );
    assert!(g.check_vendor(&VendorRequest::read(2, 0, 1, 1)).is_ok());
    assert_eq!(refused(VendorRequest::read(2, 0, 0, 1)), not_admitted(Read));
    assert_eq!(refused(VendorRequest::read(2, 0, 4, 1)), not_admitted(Read));
    assert_eq!(refused(VendorRequest::read(2, 1, 1, 1)), not_admitted(Read));
    // the request number, the direction and the length bounds
    assert_eq!(
        refused(VendorRequest::out(4, 50, 0, vec![])),
        not_admitted(Read)
    );
    assert_eq!(
        refused(VendorRequest::read(1, 50, 0, 0)),
        not_admitted(Read)
    );
    assert_eq!(
        refused(VendorRequest::out(2, 0, 1, vec![0])),
        not_admitted(Read)
    );
    assert_eq!(
        refused(VendorRequest::out(1, 50, 0, vec![0])),
        not_admitted(Read)
    );
    assert_eq!(refused(VendorRequest::read(2, 0, 1, 0)), not_admitted(Read));
    assert_eq!(refused(VendorRequest::read(2, 0, 1, 5)), not_admitted(Read));
}

#[test]
fn a_vendor_entry_admits_on_exactly_its_own_paths() {
    // v_rate_wide is on the write path only: the read path does not see it, and the write path does not add the
    // read-only v_status
    let wide = VendorRequest::out(1, 150, 0, vec![]);
    assert_eq!(
        vendor_gate(Read, &[]).check_vendor(&wide),
        Err(not_admitted(Read))
    );
    assert_eq!(
        vendor_gate(Write, &[]).check_vendor(&wide).unwrap().entry(),
        "v_rate_wide"
    );
    let status = VendorRequest::read(2, 0, 1, 1);
    assert_eq!(
        vendor_gate(Write, &["diag"]).check_vendor(&status),
        Err(not_admitted(Write))
    );
    // the first admitting entry in dictionary order is named
    let narrow = VendorRequest::out(1, 50, 0, vec![]);
    assert_eq!(
        vendor_gate(Write, &[])
            .check_vendor(&narrow)
            .unwrap()
            .entry(),
        "v_rate"
    );
}

#[test]
fn a_vendor_entry_behind_an_opt_in_needs_it_on_the_path() {
    let status = VendorRequest::read(2, 0, 2, 2);
    let disabled = |entry: &str, opt_in: &str| Refusal::OptInDisabled {
        entry: entry.to_string(),
        opt_in: opt_in.to_string(),
    };
    assert_eq!(
        vendor_gate(Read, &[]).check_vendor(&status),
        Err(disabled("v_status", "diag"))
    );
    assert_eq!(
        vendor_gate(Read, &["expert"]).check_vendor(&status),
        Err(disabled("v_status", "diag"))
    );
    assert!(vendor_gate(Read, &["diag"]).check_vendor(&status).is_ok());
    // v_expert needs `expert`; on the write path the plain v_expert_plain admits it without
    let expert = VendorRequest::out(3, 7, 0, vec![1, 2]);
    assert_eq!(
        vendor_gate(Read, &[]).check_vendor(&expert),
        Err(disabled("v_expert", "expert"))
    );
    assert_eq!(
        vendor_gate(Read, &["expert"])
            .check_vendor(&expert)
            .unwrap()
            .entry(),
        "v_expert"
    );
    assert_eq!(
        vendor_gate(Write, &[])
            .check_vendor(&expert)
            .unwrap()
            .entry(),
        "v_expert_plain"
    );
    assert_eq!(
        vendor_gate(Write, &["expert"])
            .check_vendor(&expert)
            .unwrap()
            .entry(),
        "v_expert"
    );
}

#[test]
fn a_vendor_deny_entry_wins_whatever_admits_the_request() {
    for (path, opt_ins) in [(Read, &[][..]), (Write, &["expert"][..])] {
        let g = vendor_gate(path, opt_ins);
        // v_rate admits value 0, the deny entry refuses it
        assert_eq!(
            g.check_vendor(&VendorRequest::out(1, 0, 0, vec![])),
            Err(denied("v_no_zero"))
        );
        assert_eq!(
            g.check_vendor(&VendorRequest::out(9, 65535, 65535, vec![0; 3])),
            Err(denied("v_no_erase"))
        );
        // the deny matcher is exact too: another direction is not denied
        assert_eq!(
            g.check_vendor(&VendorRequest::read(9, 0, 0, 0)),
            Err(not_admitted(path))
        );
    }
}

#[test]
fn a_session_opt_in_only_narrows_the_vendor_table() {
    // an undeclared opt-in gets no gate; a declared one never opens a path its declaration lacks
    let rules = load_with(with_vendor).unwrap();
    assert!(Gate::<DemoPack>::with_rules(
        rules,
        DemoPack::REFINEMENTS,
        Read,
        &session(&["v_rate"], None, None)
    )
    .is_err());
    let g = vendor_gate(Write, &["diag", "expert"]);
    assert_eq!(
        g.check_vendor(&VendorRequest::read(2, 0, 1, 1)),
        Err(not_admitted(Write))
    );
}
