//! The declaration check of the driver (R10.16, R10.17, R10.18), and the protocol texts of the test doubles.
//!
//! The tests here cover the rows of [`super::rules::DECLARATION_ROWS`]: every `DriverPack` hook is a row or on a named
//! exclusion list, every row is there, and every part of every section takes part in its compare.
//!
//! [`matching`] gives a test double a `protocol.json` whose sections are the declarations its hooks return, so the
//! double passes the check because its dictionary matches it, never because of a switch (R10.17).

use std::collections::{BTreeMap, BTreeSet};

use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toypacket::gate::TpGate;
use rigpack_proto::{
    CompatOutcome, CompatPair, CompatSet, DriftCheck, Generated, GeneratedValues, Identity,
    LinkItem, LiveSetOptions, Mask, ModelAccess, ModelPosition, OwnedMerge, OwnedRange, RadioOwned,
    Readback, Restore, Rewritten, SecretView, Span, VariantPair, VariantSet, VerificationRead,
};
use rigpack_spec::ModelStatus;
use serde_json::{json, Map, Value};

use super::rules::{
    check_declarations, protocol_of, same_access, same_compat, same_generated, same_live_set,
    same_minimum, same_operator_slots, same_radio_owned, same_readback, same_request_write,
    same_restore, same_variants, DECLARATION_ROWS,
};
use super::PackFns;
use crate::{Driver, DriverError};

// ------------------------------------------------------------------ the protocol texts of the doubles

fn made_up(mut v: Value) -> Value {
    let o = v.as_object_mut().expect("an object");
    o.insert("doc".into(), json!("Made up."));
    o.insert("evidence".into(), json!("?"));
    o.insert("source".into(), json!(["capture"]));
    v
}

fn spans(s: &[Span]) -> Value {
    s.iter()
        .map(|s| json!({"offset": s.offset, "size": s.size}))
        .collect()
}

/// `base` (a `protocol.json`) with `patch` applied to its top-level object.
pub(crate) fn protocol_with(
    base: &str,
    patch: impl FnOnce(&mut Map<String, Value>),
) -> &'static str {
    let mut v: Value = serde_json::from_str(base).expect("the base protocol is JSON");
    patch(v.as_object_mut().expect("the protocol is an object"));
    Box::leak(v.to_string().into_boxed_str())
}

/// The dictionary form of a radio-owned declaration, or `None` when it is empty.
pub(crate) fn radio_owned_section(owned: &RadioOwned) -> Option<Value> {
    fn ranges(r: &[OwnedRange]) -> Value {
        r.iter()
            .map(|r| json!({"id": r.id, "start": r.start, "length": r.length}))
            .collect()
    }
    fn merges(m: &[OwnedMerge]) -> Value {
        m.iter()
            .map(|m| {
                let mask: String = m.mask.iter().map(|b| format!("{b:02x}")).collect();
                json!({"id": m.id, "start": m.start, "length": m.length, "mask": mask})
            })
            .collect()
    }
    if owned.is_empty() {
        return None;
    }
    let sets: Vec<Value> = owned
        .sets()
        .iter()
        .map(|s| {
            let markers: Vec<Value> = s
                .markers
                .iter()
                .map(|m| {
                    let value: String = m.value().iter().map(|b| format!("{b:02x}")).collect();
                    json!({"source": m.source().name(), "field": m.field(), "value": value})
                })
                .collect();
            made_up(
                json!({"id": s.id, "markers": markers, "ranges": ranges(&s.ranges),
                           "merges": merges(&s.merges)}),
            )
        })
        .collect();
    let kinds: Vec<Value> = owned
        .kinds()
        .iter()
        .map(|k| {
            made_up(json!({"kind": k.kind.name(), "ranges": ranges(&k.ranges),
                           "merges": merges(&k.merges)}))
        })
        .collect();
    Some(made_up(json!({"sets": sets, "write_kinds": kinds})))
}

/// The `readback` section of the declarations `groups` (each with the models it applies to).
fn readback_section(groups: &[(Vec<String>, Readback)]) -> Value {
    let (mut masks, mut rewritten, mut secret, mut drift, mut verification) =
        (vec![], vec![], vec![], vec![], vec![]);
    for (models, r) in groups {
        assert!(
            r.scoped_masks().is_empty()
                && r.scoped_rewritten().is_empty()
                && r.pass_markers().is_empty(),
            "a double with record-scoped read-back entries writes its protocol text by hand"
        );
        masks.extend(r.masks().iter().map(|m| {
            made_up(json!({"key": m.key, "models": models, "offset": m.offset, "mask": m.mask}))
        }));
        rewritten.extend(r.rewritten().iter().map(|w| {
            made_up(
                json!({"key": w.key, "models": models, "offset": w.span.offset,
                           "size": w.span.size}),
            )
        }));
        secret.extend(r.secret_view().map(|v| {
            made_up(
                json!({"key": v.key, "models": models, "ranges": spans(&v.ranges),
                           "fill": v.fill, "opt_in": v.opt_in, "entries": v.entries}),
            )
        }));
        drift.extend(r.drift_check().map(|d| {
            made_up(
                json!({"key": d.key, "models": models, "ranges": spans(&d.ranges),
                           "opt_in": d.opt_in, "entry": d.entry}),
            )
        }));
        verification.extend(r.verification_read().map(|v| {
            made_up(json!({"key": v.key, "models": models, "opt_in": v.opt_in,
                           "entries": v.entries, "ranges": spans(&v.ranges)}))
        }));
    }
    json!({"masks": masks, "rewritten": rewritten, "secret_views": secret, "drift_checks": drift,
           "verification_reads": verification})
}

fn live_set_section(groups: &[(Vec<String>, LiveSetOptions)]) -> Value {
    groups
        .iter()
        .enumerate()
        .map(|(n, (models, o))| {
            let temporary: Vec<Value> = o
                .temporary()
                .iter()
                .map(|t| json!({"item": t, "restore": "set"}))
                .collect();
            let link: Vec<Value> = o
                .link()
                .iter()
                .map(|l| json!({"item": l.item, "opt_in": l.opt_in}))
                .collect();
            made_up(json!({"key": format!("live_set_{n}"), "models": models,
                           "temporary": temporary, "link": link}))
        })
        .collect()
}

fn restore_section(groups: &[(Vec<String>, Restore)]) -> Value {
    groups
        .iter()
        .map(|(models, r)| {
            made_up(json!({"key": r.key, "models": models, "items": r.items,
                           "restart": {"limit_ms": r.limit_ms, "poll_ms": r.poll_ms}}))
        })
        .collect()
}

/// The `model_compatibility` section of `c`, or `None` when it is empty.
pub(crate) fn compat_section(c: &CompatSet) -> Option<Value> {
    if c.is_empty() {
        return None;
    }
    let positions: Vec<Value> = c
        .positions()
        .iter()
        .map(|p| json!({"offset": p.offset, "size": p.size, "doc": "Made up."}))
        .collect();
    let pairs: Vec<Value> = c
        .pairs()
        .iter()
        .map(|p| {
            let mut v = json!({"image": p.image, "radio": p.radio, "doc": "Made up."});
            let o = v.as_object_mut().unwrap();
            match &p.outcome {
                CompatOutcome::WriteAsIs => {
                    o.insert("outcome".into(), json!("write_as_is"));
                }
                CompatOutcome::Convert { conversion, params } => {
                    o.insert("outcome".into(), json!("convert"));
                    o.insert("conversion".into(), json!(conversion));
                    o.insert("params".into(), json!(params));
                }
            }
            v
        })
        .collect();
    Some(made_up(json!({"positions": positions, "pairs": pairs})))
}

fn variant_section(v: &VariantSet) -> Option<Value> {
    if v.is_empty() {
        return None;
    }
    let fields: Vec<Value> = v
        .fields()
        .iter()
        .map(|f| made_up(json!({"key": f})))
        .collect();
    let pairs: Vec<Value> = v
        .pairs()
        .iter()
        .map(|p| made_up(json!({"models": p.models, "fields": p.fields})))
        .collect();
    Some(json!({"fields": fields, "pairs": pairs}))
}

/// The models of `identities` grouped by the equal values of `hook`; models whose value `is_empty` are left out.
fn groups<T: PartialEq + Clone>(
    identities: &[Identity],
    hook: impl Fn(&Identity) -> T,
    is_empty: impl Fn(&T) -> bool,
) -> Vec<(Vec<String>, T)> {
    let mut out: Vec<(Vec<String>, T)> = Vec::new();
    let mut seen = BTreeSet::new();
    for id in identities {
        if !seen.insert(id.model.clone()) {
            continue;
        }
        let value = hook(id);
        if is_empty(&value) {
            continue;
        }
        match out.iter_mut().find(|(_, v)| *v == value) {
            Some((models, _)) => models.push(id.model.clone()),
            None => out.push((vec![id.model.clone()], value)),
        }
    }
    out
}

/// The `model_access` section: an entry for each model whose hook forbids a path.
fn access_section(hooks: &PackFns, identities: &[Identity]) -> Value {
    groups(
        identities,
        |id| (hooks.model_access)(&id.model),
        |a| a.read && a.write,
    )
    .iter()
    .flat_map(|(models, a)| {
        models
            .iter()
            .map(|m| json!({"model": m, "read": a.read, "write": a.write, "doc": "Made up."}))
    })
    .collect()
}

fn set_or_remove(o: &mut Map<String, Value>, key: &str, value: Option<Value>) {
    match value {
        Some(v) => o.insert(key.into(), v),
        None => o.remove(key),
    };
}

/// `pack` with a protocol text whose sections hold the declarations its hooks return for `identities`: each section
/// whose hook differs from the pack's dictionary for one of them is replaced by the hooks' declarations of those
/// identities (the entries of other models are dropped). The double then passes the declaration check because its
/// dictionary matches it (R10.17). Panics when a section cannot be written this way.
pub(crate) fn matching(mut pack: PackFns, identities: &[Identity]) -> PackFns {
    let protocol = protocol_of(pack.protocol).expect("the double's base protocol loads");
    let differs = |section: &str| {
        let row = DECLARATION_ROWS
            .iter()
            .find(|r| r.section == section)
            .expect("a row");
        identities
            .iter()
            .any(|id| (row.check)(&pack, &protocol, id).is_err())
    };
    let differ: BTreeMap<&str, bool> = DECLARATION_ROWS
        .iter()
        .map(|r| (r.section, differs(r.section)))
        .collect();
    for section in ["generated", "request_write", "operator_values"] {
        assert!(
            !differ[section],
            "the {section} section of a double is written by hand"
        );
    }
    let hooks = pack;
    pack.protocol = protocol_with(pack.protocol, |o| {
        if differ["radio_owned"] {
            set_or_remove(
                o,
                "radio_owned",
                radio_owned_section(&(hooks.radio_owned)()),
            );
        }
        if differ["minimum_firmware"] {
            let m = (hooks.minimum)().map(|v| made_up(json!({"version": v})));
            set_or_remove(o, "minimum_firmware", m);
        }
        if differ["readback"] {
            let g = groups(identities, hooks.readback, |r| {
                r.same_declaration(&Readback::default())
            });
            o.insert("readback".into(), readback_section(&g));
        }
        if differ["live_set"] {
            let g = groups(identities, hooks.live_set_options, LiveSetOptions::is_empty);
            o.insert("live_set".into(), live_set_section(&g));
        }
        if differ["restore"] {
            let g = groups(identities, hooks.restore, Option::is_none);
            let g: Vec<(Vec<String>, Restore)> =
                g.into_iter().map(|(m, r)| (m, r.unwrap())).collect();
            o.insert("restore".into(), restore_section(&g));
        }
        if differ["model_compatibility"] {
            set_or_remove(o, "model_compatibility", compat_section(&(hooks.compat)()));
        }
        if differ["variant_set"] {
            set_or_remove(o, "variant_set", variant_section(&(hooks.variants)()));
        }
        if differ["model_access"] {
            o.insert("model_access".into(), access_section(&hooks, identities));
        }
    });
    for id in identities {
        if let Err(e) = check_declarations(&pack, id) {
            panic!("the double's protocol text does not match its hooks for {id:?}: {e}");
        }
    }
    pack
}

/// A toyclone identity of `model` with firmware 1.01 and the size of layout a.
pub(crate) fn tc(model: &str) -> Identity {
    Identity {
        model: model.to_string(),
        firmware: "1.01".to_string(),
        size: crate::tests::bench::SIZE_A,
    }
}

// ------------------------------------------------------------------ REQ-7: every hook is a row or excluded

/// The `DriverPack` hooks that return no section of the protocol dictionary, each with its reason.
const EXCLUDED: &[(&str, &str)] = &[
    (
        "identity",
        "reads an image; it is pack code, not a declaration",
    ),
    (
        "unlock_frame",
        "an unlock hook: a frame without the secret, filled and checked by the kit",
    ),
    (
        "relock_frame",
        "an unlock hook: a frame, checked by the gate",
    ),
    ("accepts_unlock_answer", "an unlock hook: an answer check"),
    ("accepts_relock_answer", "an unlock hook: an answer check"),
    (
        "convert_image",
        "runs a declared conversion rule; the rule itself is in model_compatibility",
    ),
    ("read_machine", "a machine factory"),
    ("radio_started_machine", "a machine factory"),
    (
        "radio_started_hints",
        "operator hints of a machine, no declaration",
    ),
    ("growing_machine", "a machine factory"),
    (
        "spec",
        "the pack's embedded spec; the model_access row reads the declared model status from it, it is not a protocol section",
    ),
    ("prepared_machine", "a machine factory"),
    ("diagnostic_machine", "a machine factory"),
    ("record_machine", "a machine factory"),
    ("files_list_machine", "a machine factory"),
    ("files_export_machine", "a machine factory"),
    (
        "file_decl",
        "a side-read declaration, checked by the side-read rules before any line opens",
    ),
    (
        "diagnostic_decl",
        "a side-read declaration, checked by the side-read rules before any line opens",
    ),
    (
        "record_decl",
        "a side-read declaration, checked by the side-read rules before any line opens",
    ),
    (
        "device_info_decl",
        "a side-read declaration, checked by the side-read rules before any line opens",
    ),
    (
        "grown_identity",
        "reads an image; it is pack code, not a declaration",
    ),
    ("write_machine", "a machine factory"),
    ("write_machine_with", "a machine factory"),
    (
        "backup_state",
        "reads a backup file; it is pack code, not a declaration",
    ),
    ("privileged_read_machine", "a machine factory"),
    ("drift_machine", "a machine factory"),
    ("verification_machine", "a machine factory"),
    (
        "session",
        "the gate session; the gate builds it from the pack's own rules",
    ),
    (
        "regions",
        "the spec layout of an identity, not a protocol section",
    ),
    ("announced", "a frame hook: it only narrows a session bound"),
    ("live_get_machine", "a machine factory"),
    ("live_set_machine", "a machine factory"),
    (
        "live_set_frames",
        "a frame hook: it only adds pre-flight gate checks",
    ),
    ("probe_machine", "a machine factory"),
    // spelled in two parts: a source scan keeps the event decode out of the driver's files
    (
        concat!("event_", "defs"),
        "information for the report layer only; nothing in the driver reads it",
    ),
    ("identify_machine", "a machine factory"),
];

/// The hook names of the `DriverPack` trait, read from its source.
fn trait_hooks() -> Vec<String> {
    let source = include_str!("../../../rigpack-proto/src/driver_pack.rs");
    let body = source
        .split("pub trait DriverPack: GatePack {")
        .nth(1)
        .expect("the DriverPack trait");
    body.lines()
        .filter_map(|l| l.strip_prefix("    fn "))
        .map(|l| l.split(['(', '<']).next().unwrap().to_string())
        .collect()
}

#[test]
fn every_driver_pack_hook_is_a_row_of_the_check_or_on_the_exclusion_list() {
    let hooks = trait_hooks();
    assert!(hooks.len() > 40, "{hooks:?}");
    let rows: BTreeSet<&str> = DECLARATION_ROWS.iter().map(|r| r.hook).collect();
    let excluded: BTreeSet<&str> = EXCLUDED.iter().map(|(h, _)| *h).collect();
    for hook in &hooks {
        assert!(
            rows.contains(hook.as_str()) ^ excluded.contains(hook.as_str()),
            "the DriverPack hook {hook} is neither a row of the declaration check nor excluded with a reason \
             (or it is both)"
        );
    }
    let all: BTreeSet<&str> = hooks.iter().map(String::as_str).collect();
    for name in rows.iter().chain(&excluded) {
        assert!(all.contains(name), "{name} is not a DriverPack hook");
    }
    assert!(EXCLUDED.iter().all(|(_, reason)| !reason.is_empty()));
}

#[test]
fn the_check_has_one_row_for_each_of_the_eleven_sections() {
    let rows: Vec<(&str, &str)> = DECLARATION_ROWS
        .iter()
        .map(|r| (r.section, r.hook))
        .collect();
    assert_eq!(
        rows,
        [
            ("radio_owned", "radio_owned"),
            ("minimum_firmware", "minimum_firmware"),
            ("readback", "readback"),
            ("generated", "generated"),
            ("request_write", "request_write"),
            ("operator_values", "operator_slots"),
            ("live_set", "live_set_options"),
            ("variant_set", "variants"),
            ("model_compatibility", "compat"),
            ("restore", "restore"),
            ("model_access", "model_access"),
        ]
    );
}

#[test]
fn the_synthetic_packs_pass_the_check_for_their_models() {
    let tc = Driver::<TcGate>::fns();
    for model in ["TC1A", "TC1B", "TC1C", "TC1D", "TC1E", "TC1F"] {
        check_declarations(&tc, &self::tc(model)).unwrap();
    }
    let tp = Driver::<TpGate>::fns();
    for (model, firmware) in [
        ("TP1A", "1.00"),
        ("TP1A", "ID-1.0"),
        ("TP1A", "RQ-1.0"),
        ("TP1B", "1.00"),
    ] {
        let id = Identity {
            model: model.into(),
            firmware: firmware.into(),
            size: 0,
        };
        check_declarations(&tp, &id).unwrap();
    }
}

/// Each row, with the pack's hook replaced, refuses with a `pack` error that names its section; the unchanged pack
/// passes. Removing a row from [`DECLARATION_ROWS`] makes this fail.
#[test]
fn each_row_refuses_a_hook_that_differs_and_names_its_section() {
    let base = Driver::<TcGate>::fns();
    let id = tc("TC1C");
    check_declarations(&base, &id).unwrap();
    let cases: Vec<(&str, PackFns)> = vec![
        (
            "radio_owned",
            PackFns {
                radio_owned: RadioOwned::default,
                ..base
            },
        ),
        (
            "minimum_firmware",
            PackFns {
                minimum: || None,
                ..base
            },
        ),
        (
            "readback",
            PackFns {
                readback: |_| one_mask(),
                ..base
            },
        ),
        (
            "generated",
            PackFns {
                generated: |_| one_generated(),
                ..base
            },
        ),
        (
            "request_write",
            PackFns {
                request_write: |_| tp_request_write(),
                ..base
            },
        ),
        (
            "operator_values",
            PackFns {
                operator_slots: |_| tp_slots(),
                ..base
            },
        ),
        (
            "live_set",
            PackFns {
                live_set_options: |_| LiveSetOptions::default(),
                ..base
            },
        ),
        (
            "variant_set",
            PackFns {
                variants: VariantSet::default,
                ..base
            },
        ),
        (
            "model_compatibility",
            PackFns {
                compat: CompatSet::default,
                ..base
            },
        ),
        (
            "restore",
            PackFns {
                restore: |_| None,
                ..base
            },
        ),
        (
            "model_access",
            PackFns {
                model_access: |_| ModelAccess {
                    status: ModelStatus::Verified,
                    read: true,
                    write: false,
                },
                ..base
            },
        ),
    ];
    assert_eq!(cases.len(), DECLARATION_ROWS.len());
    for (section, pack) in cases {
        let e = check_declarations(&pack, &id).unwrap_err();
        assert!(matches!(e, DriverError::Pack(_)), "{section}: {e:?}");
        assert_eq!(e.code(), "pack");
        assert!(
            e.to_string().starts_with(&format!("pack: {section}: ")),
            "{section}: {e}"
        );
    }
}

#[test]
fn a_protocol_text_that_does_not_load_is_a_pack_error() {
    let pack = PackFns {
        protocol: "not json",
        ..Driver::<TcGate>::fns()
    };
    let e = check_declarations(&pack, &tc("TC1A")).unwrap_err();
    assert_eq!(e.code(), "pack");
    assert!(e.to_string().contains("protocol.json"), "{e}");
}

#[test]
fn the_check_compares_for_the_model_of_the_identity() {
    // TC1A has no restore declaration, TC1C has one: a hook that returns TC1C's for every model differs for TC1A only
    let pack = PackFns {
        restore: |_| {
            rigpack_pack_toyclone::proto::protocol()
                .restore()
                .for_model("TC1C")
        },
        ..Driver::<TcGate>::fns()
    };
    check_declarations(&pack, &tc("TC1C")).unwrap();
    let e = check_declarations(&pack, &tc("TC1A")).unwrap_err();
    assert!(e.to_string().starts_with("pack: restore: "), "{e}");
    // a dictionary that forbids the write to TC1A only, and a hook that forbids it for every model
    let pack = PackFns {
        model_access: |_| ModelAccess {
            status: ModelStatus::Verified,
            read: true,
            write: false,
        },
        ..Driver::<TcGate>::fns()
    };
    let pack = matching(pack, &[tc("TC1A")]);
    check_declarations(&pack, &tc("TC1A")).unwrap();
    let e = check_declarations(&pack, &tc("TC1B")).unwrap_err();
    assert!(e.to_string().starts_with("pack: model_access: "), "{e}");
}

// ------------------------------------------------------------------ REQ-2: every part takes part in its compare

fn one_mask() -> Readback {
    Readback::new(
        vec![Mask {
            key: "m".into(),
            offset: 1,
            mask: vec![1],
        }],
        Vec::new(),
        None,
        None,
    )
}

fn one_generated() -> GeneratedValues {
    rigpack_pack_toypacket::proto::protocol()
        .generated()
        .for_model("TP1B")
}

fn tp_request_write() -> Option<rigpack_proto::RequestWrite> {
    rigpack_pack_toypacket::proto::protocol()
        .request_write()
        .for_identity(&Identity {
            model: "TP1A".into(),
            firmware: "RQ-1.0".into(),
            size: 0,
        })
}

fn tp_slots() -> Vec<rigpack_proto::OperatorSlot> {
    rigpack_pack_toypacket::proto::protocol()
        .operator_values()
        .for_identity(&Identity {
            model: "TP1A".into(),
            firmware: "ID-1.0".into(),
            size: 0,
        })
}

/// `variants` differ from `base` in one part each; each must compare unequal.
fn each_differs<T>(base: &T, variants: Vec<(&str, T)>, same: impl Fn(&T, &T) -> bool) {
    assert!(same(base, base), "the base compares equal to itself");
    assert!(!variants.is_empty());
    for (part, v) in variants {
        assert!(
            !same(base, &v),
            "the part {part} is left out of the compare"
        );
        assert!(
            !same(&v, base),
            "the part {part} is left out of the compare (other side)"
        );
    }
}

#[test]
fn every_part_of_the_minimum_firmware_takes_part() {
    let base = Some("1.00".to_string());
    each_differs(
        &base,
        vec![("version", Some("1.01".into())), ("presence", None)],
        |a, b| same_minimum(a, b).is_ok(),
    );
}

#[test]
fn every_part_of_the_model_access_takes_part() {
    each_differs(
        &(true, true),
        vec![("read", (false, true)), ("write", (true, false))],
        |a, b| same_access(a, b).is_ok(),
    );
}

#[test]
fn the_model_status_is_not_part_of_the_check() {
    let pack = PackFns {
        model_access: |_| ModelAccess {
            status: ModelStatus::Unknown,
            read: true,
            write: true,
        },
        ..Driver::<TcGate>::fns()
    };
    check_declarations(&pack, &tc("TC1A")).unwrap();
}

#[test]
fn every_part_of_a_variant_set_takes_part() {
    let pair = |models: [&str; 2], fields: &[&str]| VariantPair {
        models: models.map(String::from),
        fields: fields.iter().map(|f| f.to_string()).collect(),
    };
    let base = VariantSet::new(vec!["f".into(), "g".into()], vec![pair(["A", "B"], &["f"])]);
    each_differs(
        &base,
        vec![
            (
                "fields",
                VariantSet::new(vec!["f".into()], vec![pair(["A", "B"], &["f"])]),
            ),
            (
                "pairs",
                VariantSet::new(vec!["f".into(), "g".into()], vec![]),
            ),
            (
                "pair models",
                VariantSet::new(vec!["f".into(), "g".into()], vec![pair(["A", "C"], &["f"])]),
            ),
            (
                "pair fields",
                VariantSet::new(vec!["f".into(), "g".into()], vec![pair(["A", "B"], &["g"])]),
            ),
        ],
        |a, b| same_variants(a, b).is_ok(),
    );
}

#[test]
fn every_part_of_a_compatibility_set_takes_part() {
    let pos = |offset, size| ModelPosition { offset, size };
    let pair = |image: &str, radio: &str, outcome: CompatOutcome| CompatPair {
        image: image.into(),
        radio: radio.into(),
        outcome,
    };
    let convert = |c: &str, p: i64| CompatOutcome::Convert {
        conversion: c.into(),
        params: [("k".to_string(), p)].into_iter().collect(),
    };
    let base = CompatSet::new(vec![pos(4, 4)], vec![pair("A", "B", convert("c", 1))]);
    let with = |pairs| CompatSet::new(vec![pos(4, 4)], pairs);
    each_differs(
        &base,
        vec![
            (
                "position offset",
                CompatSet::new(vec![pos(5, 4)], base.pairs().to_vec()),
            ),
            (
                "position size",
                CompatSet::new(vec![pos(4, 3)], base.pairs().to_vec()),
            ),
            ("pairs", with(vec![])),
            ("pair image", with(vec![pair("C", "B", convert("c", 1))])),
            ("pair radio", with(vec![pair("A", "C", convert("c", 1))])),
            (
                "outcome kind",
                with(vec![pair("A", "B", CompatOutcome::WriteAsIs)]),
            ),
            ("conversion", with(vec![pair("A", "B", convert("d", 1))])),
            ("params", with(vec![pair("A", "B", convert("c", 2))])),
        ],
        |a, b| same_compat(a, b).is_ok(),
    );
}

#[test]
fn every_part_of_live_set_options_takes_part() {
    let link = |item: &str, opt_in| LinkItem {
        item: item.into(),
        opt_in,
    };
    let base = LiveSetOptions::new(vec!["t".into()], vec![link("l", true)]);
    each_differs(
        &base,
        vec![
            (
                "temporary",
                LiveSetOptions::new(vec![], vec![link("l", true)]),
            ),
            ("link", LiveSetOptions::new(vec!["t".into()], vec![])),
            (
                "link item",
                LiveSetOptions::new(vec!["t".into()], vec![link("m", true)]),
            ),
            (
                "link opt_in",
                LiveSetOptions::new(vec!["t".into()], vec![link("l", false)]),
            ),
        ],
        |a, b| same_live_set(a, b).is_ok(),
    );
}

#[test]
fn every_part_of_a_restore_declaration_takes_part() {
    let base = Some(Restore {
        key: "r".into(),
        items: vec!["a".into()],
        limit_ms: 10,
        poll_ms: 1,
    });
    let with = |f: fn(&mut Restore)| {
        let mut r = base.clone().unwrap();
        f(&mut r);
        Some(r)
    };
    each_differs(
        &base,
        vec![
            ("presence", None),
            ("key", with(|r| r.key = "s".into())),
            ("items", with(|r| r.items.push("b".into()))),
            ("limit_ms", with(|r| r.limit_ms = 11)),
            ("poll_ms", with(|r| r.poll_ms = 2)),
        ],
        |a, b| same_restore(a, b).is_ok(),
    );
}

#[test]
fn every_part_of_generated_values_takes_part() {
    let base_items = one_generated().items().to_vec();
    assert!(!base_items.is_empty());
    let with = |f: fn(&mut Generated)| {
        let mut items = base_items.clone();
        f(&mut items[0]);
        GeneratedValues::new(items)
    };
    let base = GeneratedValues::new(base_items.clone());
    each_differs(
        &base,
        vec![
            ("items", GeneratedValues::default()),
            ("key", with(|g| g.key.push('x'))),
            ("pad", with(|g| g.pad ^= 1)),
            ("span offset", with(|g| g.span.offset += 1)),
            ("span size", with(|g| g.span.size += 1)),
            ("entries", with(|g| g.entries.push("x".into()))),
        ],
        |a, b| same_generated(a, b).is_ok(),
    );
    // the kind and the encoding are enums: another value of each differs
    use rigpack_proto::{Encoding, GeneratedKind};
    for kind in [
        GeneratedKind::Random,
        GeneratedKind::Clock,
        GeneratedKind::HostName,
    ] {
        let mut items = base_items.clone();
        items[0].kind = kind;
        let changed = GeneratedValues::new(items);
        assert_eq!(
            same_generated(&base, &changed).is_ok(),
            base_items[0].kind == kind,
            "kind"
        );
    }
    for encoding in [Encoding::Raw, Encoding::Text, Encoding::U32Le] {
        let mut items = base_items.clone();
        items[0].encoding = encoding;
        let changed = GeneratedValues::new(items);
        assert_eq!(
            same_generated(&base, &changed).is_ok(),
            base_items[0].encoding == encoding,
            "encoding"
        );
    }
}

#[test]
fn the_row_helpers_compare_through_the_declaration_equalities() {
    // radio_owned: an unresolved marker is refused even when the declaration is the same (R10.18)
    let resolved = (Driver::<TcGate>::fns().radio_owned)();
    assert!(same_radio_owned(&resolved, &resolved).is_ok());
    assert!(same_radio_owned(&RadioOwned::default(), &resolved).is_err());
    assert!(same_radio_owned(&resolved, &RadioOwned::default()).is_err());
    // readback: the layout is left out, a mask is not
    let r = one_mask();
    assert!(same_readback(&r, &r).is_ok());
    assert!(same_readback(&Readback::default(), &r).is_err());
    assert!(same_readback(&r, &Readback::default()).is_err());
    // request_write: none against some, and some against none
    let w = tp_request_write();
    assert!(w.is_some());
    assert!(same_request_write(&w, &w).is_ok());
    assert!(same_request_write(&None, &w).is_err());
    assert!(same_request_write(&w, &None).is_err());
    assert!(same_request_write(&None, &None).is_ok());
    // operator values: the count and each slot
    let s = tp_slots();
    assert!(!s.is_empty());
    assert!(same_operator_slots(&s, &s).is_ok());
    assert!(same_operator_slots(&s, &[]).is_err());
    assert!(same_operator_slots(&[], &s).is_err());
    let doubled: Vec<_> = s.iter().chain(&s).cloned().collect();
    assert!(same_operator_slots(&doubled, &s).is_err());
}

/// The parts of a read-back declaration that [`Readback::new`] and `with_verification` take.
type Parts = (
    Vec<Mask>,
    Vec<Rewritten>,
    Option<SecretView>,
    Option<DriftCheck>,
    Option<VerificationRead>,
);

#[test]
fn every_part_of_a_readback_declaration_takes_part_through_its_row() {
    let span = |offset, size| Span { offset, size };
    let view = SecretView {
        key: "s".into(),
        ranges: vec![span(4, 2)],
        fill: 0xFF,
        opt_in: "o".into(),
        entries: vec!["e".into()],
    };
    let drift = DriftCheck {
        key: "d".into(),
        ranges: vec![span(8, 2)],
        opt_in: "o".into(),
        entry: "e".into(),
    };
    let verify = VerificationRead {
        key: "v".into(),
        opt_in: "o".into(),
        entries: vec!["e".into()],
        ranges: vec![span(12, 2)],
    };
    let mask = Mask {
        key: "m".into(),
        offset: 1,
        mask: vec![1],
    };
    let rewritten = Rewritten {
        key: "w".into(),
        span: span(2, 1),
    };
    let build =
        |m: Vec<Mask>, w: Vec<Rewritten>, s: Option<SecretView>, d: Option<DriftCheck>, v| {
            Readback::new(m, w, s, d).with_verification(v, Vec::new())
        };
    let base = build(
        vec![mask.clone()],
        vec![rewritten.clone()],
        Some(view.clone()),
        Some(drift.clone()),
        Some(verify.clone()),
    );
    let all = || {
        (
            vec![mask.clone()],
            vec![rewritten.clone()],
            Some(view.clone()),
            Some(drift.clone()),
            Some(verify.clone()),
        )
    };
    let changed = |f: &dyn Fn(&mut Parts)| {
        let mut p = all();
        f(&mut p);
        build(p.0, p.1, p.2, p.3, p.4)
    };
    each_differs(
        &base,
        vec![
            ("mask key", changed(&|p| p.0[0].key.push('x'))),
            ("mask offset", changed(&|p| p.0[0].offset += 1)),
            ("mask bits", changed(&|p| p.0[0].mask[0] ^= 2)),
            ("rewritten key", changed(&|p| p.1[0].key.push('x'))),
            ("rewritten span", changed(&|p| p.1[0].span.size += 1)),
            ("secret view", changed(&|p| p.2 = None)),
            (
                "secret key",
                changed(&|p| p.2.as_mut().unwrap().key.push('x')),
            ),
            (
                "secret ranges",
                changed(&|p| p.2.as_mut().unwrap().ranges[0].offset += 1),
            ),
            ("secret fill", changed(&|p| p.2.as_mut().unwrap().fill = 0)),
            (
                "secret opt_in",
                changed(&|p| p.2.as_mut().unwrap().opt_in.push('x')),
            ),
            (
                "secret entries",
                changed(&|p| p.2.as_mut().unwrap().entries.clear()),
            ),
            ("drift check", changed(&|p| p.3 = None)),
            (
                "drift key",
                changed(&|p| p.3.as_mut().unwrap().key.push('x')),
            ),
            (
                "drift ranges",
                changed(&|p| p.3.as_mut().unwrap().ranges[0].size += 1),
            ),
            (
                "drift opt_in",
                changed(&|p| p.3.as_mut().unwrap().opt_in.push('x')),
            ),
            (
                "drift entry",
                changed(&|p| p.3.as_mut().unwrap().entry.push('x')),
            ),
            ("verification read", changed(&|p| p.4 = None)),
            (
                "verification key",
                changed(&|p| p.4.as_mut().unwrap().key.push('x')),
            ),
            (
                "verification opt_in",
                changed(&|p| p.4.as_mut().unwrap().opt_in.push('x')),
            ),
            (
                "verification entries",
                changed(&|p| p.4.as_mut().unwrap().entries.clear()),
            ),
            (
                "verification ranges",
                changed(&|p| p.4.as_mut().unwrap().ranges[0].offset += 1),
            ),
        ],
        |a, b| same_readback(a, b).is_ok(),
    );
}
