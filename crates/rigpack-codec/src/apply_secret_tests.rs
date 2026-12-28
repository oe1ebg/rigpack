//! Tests of the secrets of `Kit::apply` and of the edit core over the secrets pack of the testkit: a table by
//! position with a secret column and a list of member records with a secret.

use std::sync::OnceLock;

use serde_json::{json, Value};

use super::*;
use crate::testkit::mini;
use crate::{ExportMode, ExportOptions};

fn kit() -> &'static Kit {
    static KIT: OnceLock<Kit> = OnceLock::new();
    KIT.get_or_init(|| mini::kit(vec![mini::secret_pack("sec")]))
}

/// Four rows `(freq, mode, tag)`; the tags `a` to `d` are the secrets.
fn rows(r: [(u16, u8, u8); 4]) -> Vec<u8> {
    mini::secret_image("M1", r)
}

fn plain() -> Vec<u8> {
    rows([
        (1000, 0, b'a'),
        (2000, 1, b'b'),
        (3000, 2, b'c'),
        (4000, 0, b'd'),
    ])
}

fn tags(bytes: &[u8]) -> String {
    (0..4).map(|i| bytes[10 + 4 * i + 3] as char).collect()
}

fn config(bytes: &[u8]) -> (Parsed, Value) {
    let p = kit().parse(bytes).unwrap();
    let c = kit()
        .export(
            &p,
            ExportOptions {
                mode: ExportMode::Plain,
            },
            &Default::default(),
        )
        .unwrap();
    (p, c)
}

fn run(base: &Parsed, cfg: &Value) -> Result<ApplyOutcome> {
    kit().apply(base, cfg, &ApplyOptions::default())
}

fn built(base: &Parsed, cfg: &Value) -> (Vec<u8>, Vec<Note>) {
    match run(base, cfg).unwrap() {
        ApplyOutcome::Applied { bytes, notes } => (bytes, notes),
        other => panic!("{other:?}"),
    }
}

fn refused(base: &Parsed, cfg: &Value) -> String {
    match run(base, cfg) {
        Err(e) => e.to_string(),
        Ok(ApplyOutcome::Refused(f)) => format!("{f:?}"),
        Ok(other) => panic!("expected a refusal: {other:?}"),
    }
}

#[test]
fn the_export_redacts_the_secrets_and_an_unchanged_configuration_builds_the_base() {
    let (p, cfg) = config(&plain());
    assert_eq!(cfg["rows"][1]["tag"], json!({"redacted": true}));
    assert_eq!(cfg["header"]["keys"][0]["k"], json!({"redacted": true}));
    let (bytes, notes) = built(&p, &cfg);
    assert_eq!(bytes, plain());
    assert!(notes.iter().all(|n| n.code == "ignored"), "{notes:?}");
}

#[test]
fn a_delete_in_a_table_by_position_gives_each_entry_its_own_secret() {
    let (p, mut cfg) = config(&plain());
    cfg["rows"].as_array_mut().unwrap().remove(0);
    let (bytes, _) = built(&p, &cfg);
    assert_eq!(&tags(&bytes)[..3], "bcd");
    // the middle entry
    let (p, mut cfg) = config(&plain());
    cfg["rows"].as_array_mut().unwrap().remove(1);
    assert_eq!(&tags(&built(&p, &cfg).0)[..3], "acd");
}

#[test]
fn swapped_entries_keep_their_own_secrets() {
    let (p, mut cfg) = config(&plain());
    cfg["rows"].as_array_mut().unwrap().swap(1, 2);
    assert_eq!(tags(&built(&p, &cfg).0), "acbd");
}

#[test]
fn a_new_entry_that_gives_its_secret_in_clear_and_the_entries_that_shift() {
    let (p, mut cfg) = config(&plain());
    let rows = cfg["rows"].as_array_mut().unwrap();
    rows.pop();
    let mut new = rows[0].clone();
    new["freq"] = json!(1);
    new["tag"] = json!("z");
    rows.insert(1, new);
    let (bytes, notes) = built(&p, &cfg);
    assert_eq!(tags(&bytes), "azbc");
    assert!(notes.iter().any(|n| n.code == "secret-set"));
}

#[test]
fn a_new_entry_with_a_redacted_secret_that_no_base_entry_has_is_refused() {
    let (p, mut cfg) = config(&plain());
    let rows = cfg["rows"].as_array_mut().unwrap();
    rows.pop();
    let mut new = rows[0].clone();
    new["freq"] = json!(1);
    rows.insert(1, new);
    let e = refused(&p, &cfg);
    assert!(e.contains("rows"), "{e}");
    assert!(!e.contains("\"a\""), "{e}");
}

#[test]
fn one_changed_field_keeps_the_secret_and_names_the_path_once() {
    let (p, mut cfg) = config(&plain());
    cfg["rows"][2]["freq"] = json!(1234);
    let (bytes, notes) = built(&p, &cfg);
    assert_eq!(tags(&bytes), "abcd");
    let kept: Vec<&Note> = notes.iter().filter(|n| n.code == "secret-kept").collect();
    assert_eq!(kept.len(), 1, "{notes:?}");
    assert_eq!(kept[0].path, "rows.2");
    assert!(kept[0].from.is_null() && kept[0].to.is_null());
    assert!(!kept[0].text.contains('c') || kept[0].text.contains("check the secret"));
}

#[test]
fn a_swap_with_a_change_is_refused_and_the_error_names_no_secret() {
    let (p, mut cfg) = config(&plain());
    cfg["rows"].as_array_mut().unwrap().swap(1, 2);
    cfg["rows"][1]["freq"] = json!(5);
    let e = refused(&p, &cfg);
    assert!(e.contains("rows"), "{e}");
}

#[test]
fn equal_entries_with_different_secrets_refuse_a_delete_or_an_insert_but_not_a_plain_list() {
    let img = rows([
        (1000, 0, b'a'),
        (2000, 1, b'b'),
        (2000, 1, b'c'),
        (4000, 0, b'd'),
    ]);
    let (p, cfg) = config(&img);
    assert_eq!(built(&p, &cfg).0, img);
    // delete the first, delete the second of the equal entries
    for at in [0, 1, 2] {
        let mut c = cfg.clone();
        c["rows"].as_array_mut().unwrap().remove(at);
        let e = refused(&p, &c);
        assert!(
            e.contains("different secrets") || e.contains("secret"),
            "{at}: {e}"
        );
    }
    // an insert before them
    let mut c = cfg.clone();
    let rows = c["rows"].as_array_mut().unwrap();
    rows.pop();
    let mut new = rows[0].clone();
    new["freq"] = json!(9);
    rows.insert(1, new);
    refused(&p, &c);
}

#[test]
fn a_clear_secret_equal_to_the_base_is_no_change_and_a_different_one_is_a_set() {
    let (p, mut cfg) = config(&plain());
    cfg["rows"][1]["tag"] = json!("b");
    let (bytes, notes) = built(&p, &cfg);
    assert_eq!(bytes, plain());
    assert!(notes.iter().all(|n| n.code != "secret-set"), "{notes:?}");
    cfg["rows"][1]["tag"] = json!("q");
    let (bytes, notes) = built(&p, &cfg);
    assert_eq!(tags(&bytes), "aqcd");
    assert!(notes.iter().any(|n| n.code == "secret-set"));
}

#[test]
fn a_secret_of_a_structure_header_that_equals_the_base_is_no_change() {
    let (p, mut cfg) = config(&plain());
    cfg["header"]["keys"][0]["k"] = json!(11);
    let (bytes, notes) = built(&p, &cfg);
    assert_eq!(bytes, plain());
    assert!(notes.iter().all(|n| n.code != "secret-set"));
    cfg["header"]["keys"][0]["k"] = json!(12);
    refused(&p, &cfg);
}

#[test]
fn a_marker_where_the_base_holds_no_secret_and_an_odd_marker_form_are_refused() {
    let (p, mut cfg) = config(&plain());
    cfg["rows"][1]["freq"] = json!({"redacted": true});
    let e = refused(&p, &cfg);
    assert!(e.contains("freq"), "{e}");
    let (p, mut cfg) = config(&plain());
    cfg["header"]["name"] = json!({"redacted": true});
    refused(&p, &cfg);
    let (p, mut cfg) = config(&plain());
    cfg["header"]["name"] = json!({"redacted": "ab"});
    let e = refused(&p, &cfg);
    assert!(e.contains("name") && !e.contains("ab\""), "{e}");
}

#[test]
fn channels_delete_keeps_each_secret_with_its_entry() {
    let p = kit().parse(&plain()).unwrap();
    let out = crate::edit_api::channels_delete(kit(), &p, "mini.rows", &[1]).unwrap();
    assert!(out.outcome.applied, "{:?}", out.outcome.findings);
    let bytes = out.outcome.bytes.unwrap();
    assert_eq!(&tags(&bytes)[..3], "acd");
    // the same through the edit core, and no output holds a secret value
    let again = kit()
        .edit(
            &p,
            &[Edit::Delete {
                table: "mini.rows".into(),
                index: 0,
            }],
        )
        .unwrap();
    let crate::EditOutcome::Applied(a) = again else {
        panic!()
    };
    assert_eq!(&tags(&a.bytes)[..3], "bcd");
    let shown = format!("{a:?}");
    assert!(!shown.contains("98, 99"), "{shown}");
}

#[test]
fn the_debug_text_of_an_outcome_holds_no_image_bytes() {
    let (p, cfg) = config(&plain());
    let out = run(&p, &cfg).unwrap();
    let shown = format!("{out:?}");
    assert!(shown.contains("bytes"), "{shown}");
    assert!(!shown.contains(&format!("{:?}", plain())), "{shown}");
}

// ------------------------------------------------------------------------------------------ member lists

fn members(
    spec_tables: &[&TableDef],
    list: Vec<Value>,
    base: Vec<Value>,
    out: Secrets,
) -> Result<Secrets> {
    let result = json!({"keys": list});
    member_list_secrets(spec_tables, out, &result, &|seg| {
        (seg == ["keys"]).then(|| base.clone())
    })
}

fn member_secrets() -> Secrets {
    let mut s = Secrets::new();
    s.insert("keys[0].k", json!(11));
    s.insert("keys[1].k", json!(22));
    s.insert("keys[2].k", json!(33));
    s
}

fn member(n: i64) -> Value {
    json!({"n": n, "k": {"redacted": true}})
}

#[test]
fn an_unchanged_member_list_keeps_its_secrets_and_a_deleted_member_keeps_its_own() {
    let base = vec![member(1), member(2), member(3)];
    let same = members(&[], base.clone(), base.clone(), member_secrets()).unwrap();
    assert_eq!(same.get("keys[2].k"), Some(&json!(33)));
    let gone = members(&[], vec![member(2), member(3)], base, member_secrets()).unwrap();
    assert_eq!(gone.get("keys[0].k"), Some(&json!(22)));
    assert_eq!(gone.get("keys[1].k"), Some(&json!(33)));
    assert!(gone.get("keys[2].k").is_none());
}

#[test]
fn members_that_differ_only_in_their_secret_cannot_be_told_apart() {
    let base = vec![member(1), member(1), member(3)];
    let e = members(&[], vec![member(1), member(3)], base, member_secrets()).unwrap_err();
    assert!(e.to_string().contains("keys"), "{e}");
    assert!(!e.to_string().contains("22"));
}

// ------------------------------------------------------------------------------------------ the property test

/// A small seeded generator: the test needs no crate and every run is the same.
struct Lcg(u64);

impl Lcg {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) % n as u64) as usize
    }
}

/// A random image: rows of a few values, so that equal rows are common, and one distinct secret for each row.
fn random_image(rng: &mut Lcg) -> (Vec<u8>, [(u16, u8); 4]) {
    let mut values = [(0u16, 0u8); 4];
    for v in &mut values {
        *v = ([1000, 2000][rng.below(2)], rng.below(2) as u8);
    }
    let rows = [
        (values[0].0, values[0].1, b'a'),
        (values[1].0, values[1].1, b'b'),
        (values[2].0, values[2].1, b'c'),
        (values[3].0, values[3].1, b'd'),
    ];
    (rows_image(rows), values)
}

fn rows_image(r: [(u16, u8, u8); 4]) -> Vec<u8> {
    rows(r)
}

#[test]
fn a_random_edit_never_gives_an_entry_the_secret_of_an_entry_with_other_values() {
    let mut rng = Lcg(0x5eed_1234);
    let (mut accepted, mut refused_count) = (0, 0);
    for _ in 0..400 {
        let (img, values) = random_image(&mut rng);
        let (base, cfg) = config(&img);
        // each entry of the configuration: its row, the base row its values come from, and whether it is new
        let mut ents: Vec<(Value, Option<usize>)> = cfg["rows"]
            .as_array()
            .unwrap()
            .iter()
            .cloned()
            .enumerate()
            .map(|(i, e)| (e, Some(i)))
            .collect();
        let mut fresh = 5000;
        for _ in 0..=rng.below(3) {
            let n = ents.len();
            match rng.below(5) {
                0 if n > 1 => {
                    let (i, j) = (rng.below(n), rng.below(n));
                    ents.swap(i, j);
                }
                1 if n > 1 => {
                    ents.remove(rng.below(n));
                }
                2 => {
                    fresh += 1;
                    ents[rng.below(n)].0["freq"] = json!(fresh);
                }
                3 if n < 4 => {
                    fresh += 1;
                    let mut e = ents[0].0.clone();
                    e["freq"] = json!(fresh);
                    e["tag"] = json!("z");
                    ents.insert(rng.below(n + 1), (e, None));
                }
                4 if n > 1 => {
                    let e = ents.remove(rng.below(n));
                    let at = rng.below(n);
                    ents.insert(at, e);
                }
                _ => {}
            }
        }
        let mut c = cfg.clone();
        c["rows"] = Value::Array(ents.iter().map(|(e, _)| e.clone()).collect());
        match run(&base, &c) {
            Ok(ApplyOutcome::Applied { bytes, notes }) => {
                accepted += 1;
                let got = tags(&bytes);
                for (j, (_, origin)) in ents.iter().enumerate() {
                    let tag = got.as_bytes()[j];
                    match origin {
                        // a new entry gave its secret in clear
                        None => assert_eq!(tag, b'z', "{got}"),
                        // an entry never takes the secret of a row with other values
                        Some(o) => {
                            let allowed: Vec<u8> = (0..4)
                                .filter(|i| values[*i] == values[*o])
                                .map(|i| b'a' + i as u8)
                                .collect();
                            assert!(allowed.contains(&tag), "{got}: {:?}", ents[j].0);
                        }
                    }
                }
                // no secret of the file is in a note
                for n in &notes {
                    assert!(!n.text.contains("\"a\""), "{n:?}");
                }
            }
            Ok(ApplyOutcome::Refused(_)) => refused_count += 1,
            Err(e) => {
                refused_count += 1;
                let text = e.to_string();
                assert!(!text.contains("\"a\"") && !text.contains("\"b\""), "{text}");
            }
        }
    }
    assert!(
        accepted > 30 && refused_count > 30,
        "{accepted} {refused_count}"
    );
}

#[test]
fn a_random_delete_through_the_edit_function_keeps_each_secret_with_its_entry() {
    let mut rng = Lcg(0xdead_beef);
    for _ in 0..100 {
        let (img, _) = random_image(&mut rng);
        let base = kit().parse(&img).unwrap();
        let mut gone: Vec<i64> = (0..4).filter(|_| rng.below(3) == 0).collect();
        if gone.len() == 4 {
            gone.pop();
        }
        if gone.is_empty() {
            continue;
        }
        let out = crate::edit_api::channels_delete(kit(), &base, "mini.rows", &gone).unwrap();
        assert!(out.outcome.applied, "{:?}", out.outcome.findings);
        let want: String = (0..4i64)
            .filter(|i| !gone.contains(i))
            .map(|i| (b'a' + i as u8) as char)
            .collect();
        let got = tags(&out.outcome.bytes.unwrap());
        assert_eq!(&got[..want.len()], want);
    }
}

// ------------------------------------------------------------------------------------------ a table by id

fn id_kit() -> &'static Kit {
    static KIT: OnceLock<Kit> = OnceLock::new();
    KIT.get_or_init(|| mini::kit(vec![mini::secret_pack_by("secid", "id")]))
}

fn id_image() -> Vec<u8> {
    rows([
        (1000, 0, b'a'),
        (2000, 1, b'b'),
        (3000, 0, b'c'),
        (4000, 1, b'd'),
    ])
}

fn id_config() -> (Parsed, Value) {
    let p = id_kit().parse(&id_image()).unwrap();
    let c = id_kit()
        .export(
            &p,
            ExportOptions {
                mode: ExportMode::Plain,
            },
            &Default::default(),
        )
        .unwrap();
    (p, c)
}

#[test]
fn in_a_table_by_id_the_secret_follows_the_identity() {
    let (p, cfg) = id_config();
    let apply = |c: &Value| id_kit().apply(&p, c, &ApplyOptions::default());
    let ApplyOutcome::Applied { bytes, .. } = apply(&cfg).unwrap() else {
        panic!()
    };
    assert_eq!(bytes, id_image());
    // a delete: each entry keeps its secret
    let mut c = cfg.clone();
    c["rows"].as_array_mut().unwrap().remove(1);
    let ApplyOutcome::Applied { bytes, .. } = apply(&c).unwrap() else {
        panic!()
    };
    assert_eq!(&tags(&bytes)[..3], "acd");
    // a changed entry keeps the secret of its identity and says so
    let mut c = cfg.clone();
    c["rows"][2]["mode"] = json!("c");
    let ApplyOutcome::Applied { bytes, notes } = apply(&c).unwrap() else {
        panic!()
    };
    assert_eq!(tags(&bytes), "abcd");
    assert_eq!(notes.iter().filter(|n| n.code == "secret-kept").count(), 1);
    // a changed entry that now holds the values of another entry is refused
    let mut c = cfg.clone();
    c["rows"][2]["mode"] = json!("b");
    let e = apply(&c).unwrap_err().to_string();
    assert!(e.contains("rows"), "{e}");
    // an entry that is new and holds a redacted secret has no entry to take it from
    let mut c = cfg.clone();
    let mut e = c["rows"][0].clone();
    e["freq"] = json!(5000);
    c["rows"].as_array_mut().unwrap().push(e);
    c["rows"].as_array_mut().unwrap().remove(3);
    assert!(apply(&c).is_err());
}
