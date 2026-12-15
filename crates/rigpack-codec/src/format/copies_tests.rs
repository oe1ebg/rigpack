//! Unit tests of the copies module, against a small made-up format: a word record stored twice (the copy is
//! authoritative, byte order reversed), a block with a prefix copy, four slots with a ring and a self index (the model
//! M1 regenerates, M2 keeps), and a tag per slot that holds the first character of its label.

use std::sync::OnceLock;

use serde_json::{json, Value};

use rigpack_spec::Spec;

use super::*;
use crate::field_type::FieldTypes;

const FORMAT: &str = "cp";
const LAYOUT: &str = "l";
// offsets: words 0..8, words copy 8..16, block 16..24, head 24..28, slots 28..60 (8 each), tags 60..64
const WORDS: usize = 0;
const COPY: usize = 8;
const BLOCK: usize = 16;
const HEAD: usize = 24;
const SLOTS: usize = 28;
const TAGS: usize = 60;
const SIZE: usize = 64;

fn marks(mut v: Value) -> Value {
    v["evidence"] = json!("E");
    v["source"] = json!(["capture"]);
    v
}

fn spec() -> &'static Spec {
    static SPEC: OnceLock<Spec> = OnceLock::new();
    SPEC.get_or_init(|| {
        let region = |key: &str, offset: usize, size: usize, extra: Value| {
            let mut r = marks(json!({"key": key, "format": FORMAT, "layouts": [LAYOUT], "offset": offset,
                "size": size, "kind": "structure", "name": key}));
            for (k, v) in extra.as_object().unwrap() {
                r[k] = v.clone();
            }
            r
        };
        let field = |rec: &str, name: &str, offset: usize, size: usize, ty: &str, extra: Value| {
            let mut f = marks(json!({"key": format!("{rec}.{name}"), "record": rec, "offset": offset,
                "size": size, "type": ty, "kind": "decoded", "doc_key": name}));
            for (k, v) in extra.as_object().unwrap() {
                f[k] = v.clone();
            }
            f
        };
        let fields = json!({
            "schema_version": "1.0.0", "spec_version": "1.0.0",
            "formats": [marks(json!({"key": FORMAT, "name": "CP", "radio": "Demo",
                "layouts": [{"name": LAYOUT, "size": SIZE, "models": ["M1", "M2"]}]}))],
            "regions": [
                region("cp.words", WORDS, 8, json!({"record": "cp.w"})),
                region("cp.words_copy", COPY, 8, json!({"record": "cp.w", "copy_of": "cp.words", "authority": "copy",
                    "copy_transform": {"kind": "byte_order", "width": 4}})),
                region("cp.block", BLOCK, 8, json!({"kind": "unknown"})),
                region("cp.head", HEAD, 4, json!({"copy_of": "cp.block",
                    "copy_transform": {"kind": "prefix", "length": 4}})),
                region("cp.slots", SLOTS, 32, json!({"record": "cp.s", "count": 4, "links": {"base": 1,
                    "regenerate": ["M1"], "self_index": "cp.s.own",
                    "ring": {"next": "cp.s.next", "previous": "cp.s.prev", "non_live": 0, "in_use": "cp.s.use"}}})),
                region("cp.tags", TAGS, 4, json!({"record": "cp.t", "count": 4})),
            ],
            "records": [
                marks(json!({"key": "cp.w", "name": "W", "size": 8})),
                marks(json!({"key": "cp.s", "name": "S", "size": 8})),
                marks(json!({"key": "cp.t", "name": "T", "size": 1})),
            ],
            "fields": [
                field("cp.w", "gain", 0, 4, "u32le", json!({})),
                field("cp.w", "step", 4, 4, "u32le", json!({})),
                field("cp.s", "use", 0, 1, "u8", json!({})),
                field("cp.s", "next", 1, 1, "u8", json!({})),
                field("cp.s", "prev", 2, 1, "u8", json!({})),
                field("cp.s", "own", 3, 1, "u8", json!({})),
                field("cp.s", "label", 4, 4, "ascii", json!({"padding": "0x20"})),
                field("cp.t", "tag", 0, 1, "ascii", json!({"text_copy":
                    {"of": "cp.s.label", "kind": "first_chars", "chars": 1}})),
            ],
        });
        let version = json!({"schema_version": "1.0.0", "spec_version": "1.0.0", "date": "2026-01-01", "radios": ["Demo"]});
        let files: Vec<(&'static str, &'static str)> = vec![
            ("fields.json", Box::leak(fields.to_string().into_boxed_str())),
            ("version.json", Box::leak(version.to_string().into_boxed_str())),
        ];
        Spec::new(Box::leak(files.into_boxed_slice())).expect("the copies spec loads")
    })
}

fn codec() -> Codec<'static> {
    Codec::new(spec(), FieldTypes::new(&[]))
}

/// A buffer as a build leaves it: the original words, the block, the slots (live ones given) and the labels; every
/// derived value is still zero.
fn raw(live: &[usize]) -> Vec<u8> {
    let mut b = vec![0u8; SIZE];
    b[WORDS..WORDS + 8].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
    b[BLOCK..BLOCK + 8].copy_from_slice(b"BLOCKTXT");
    for (i, label) in ["Alfa", "Brav", "Char", "Delt"].iter().enumerate() {
        let s = SLOTS + i * 8;
        b[s] = u8::from(live.contains(&i));
        b[s + 4..s + 8].copy_from_slice(label.as_bytes());
    }
    b
}

fn built(model: &str, live: &[usize]) -> Vec<u8> {
    let mut b = raw(live);
    derive(&codec(), FORMAT, LAYOUT, model, &mut b, 0, false).unwrap();
    b
}

/// (next, previous, own) of slot `i`.
fn links_of(b: &[u8], i: usize) -> (u8, u8, u8) {
    let s = SLOTS + i * 8;
    (b[s + 1], b[s + 2], b[s + 3])
}

#[test]
fn every_transform_writes_the_copy_from_the_original() {
    let b = built("M1", &[0]);
    // byte order: each 4-byte element reversed
    assert_eq!(&b[COPY..COPY + 8], &[4, 3, 2, 1, 8, 7, 6, 5]);
    // prefix: the first 4 bytes of the block
    assert_eq!(&b[HEAD..HEAD + 4], b"BLOC");
    // first characters: the first character of every label, in the tag of the same slot
    assert_eq!(&b[TAGS..TAGS + 4], b"ABCD");
    // apply_copies writes the byte copies alone
    let mut c = raw(&[0]);
    apply_copies(spec(), FORMAT, LAYOUT, &mut c).unwrap();
    assert_eq!(&c[COPY..COPY + 8], &[4, 3, 2, 1, 8, 7, 6, 5]);
    assert_eq!(&c[HEAD..HEAD + 4], b"BLOC");
    assert_eq!(&c[TAGS..TAGS + 4], &[0; 4]);
}

#[test]
fn a_parse_reads_the_authoritative_side_with_its_transform_undone() {
    let mut b = built("M1", &[0]);
    // the authoritative copy changes: a parse sees its values, the original is no longer what it says
    b[COPY..COPY + 8].copy_from_slice(&[0, 0, 0, 9, 0, 0, 0, 7]);
    let r = spec().region("cp.words").unwrap();
    let got = authoritative_bytes(spec(), FORMAT, LAYOUT, r, &b, 0).unwrap();
    assert_eq!(&*got, &[9, 0, 0, 0, 7, 0, 0, 0]);
    // a region that no copy is authoritative for reads itself
    let r = spec().region("cp.block").unwrap();
    let got = authoritative_bytes(spec(), FORMAT, LAYOUT, r, &b, 0).unwrap();
    assert_eq!(&*got, b"BLOCKTXT");
}

#[test]
fn a_copy_that_differs_is_reported_at_its_first_differing_byte_and_the_original_is_the_authority_for_the_prefix(
) {
    let clean = built("M1", &[0, 2]);
    let c = codec();
    assert!(copy_differences(&c, FORMAT, LAYOUT, "M1", &clean, 0)
        .unwrap()
        .is_empty());
    assert!(copy_mismatches(spec(), FORMAT, LAYOUT, &clean).is_empty());
    // the prefix copy differs: the non-authoritative side is the head
    let mut b = clean.clone();
    b[HEAD + 2] ^= 0x10;
    assert_eq!(
        copy_differences(&c, FORMAT, LAYOUT, "M1", &b, 0).unwrap(),
        [("cp.head".to_owned(), HEAD + 2)]
    );
    assert_eq!(
        copy_mismatches(spec(), FORMAT, LAYOUT, &b),
        [("cp.head".to_owned(), "cp.block".to_owned(), HEAD + 2)]
    );
    // the authoritative words copy wins: the original is the side that differs
    let mut b = clean.clone();
    b[WORDS + 1] ^= 0x01;
    assert_eq!(
        copy_differences(&c, FORMAT, LAYOUT, "M1", &b, 0).unwrap(),
        [("cp.words".to_owned(), WORDS + 1)]
    );
    // a first-characters field that differs
    let mut b = clean;
    b[TAGS + 3] = b'x';
    assert_eq!(
        copy_differences(&c, FORMAT, LAYOUT, "M1", &b, 0).unwrap(),
        [("cp.tags".to_owned(), TAGS + 3)]
    );
}

#[test]
fn the_ring_follows_the_live_slots_in_slot_order_and_wraps() {
    let b = built("M1", &[0, 2, 3]);
    // slot numbers are stored plus 1: live slots 0, 2, 3 are stored 1, 3, 4
    assert_eq!(links_of(&b, 0), (3, 4, 1));
    assert_eq!(links_of(&b, 2), (4, 1, 3));
    assert_eq!(links_of(&b, 3), (1, 3, 4));
    // a slot that is not live holds the non-live value in both ring fields
    assert_eq!(links_of(&b, 1), (0, 0, 2));
}

#[test]
fn one_live_record_points_to_itself_and_no_live_record_leaves_the_non_live_value() {
    let b = built("M1", &[2]);
    assert_eq!(links_of(&b, 2), (3, 3, 3));
    assert_eq!(links_of(&b, 0), (0, 0, 1));
    let b = built("M1", &[]);
    for i in 0..4 {
        assert_eq!(links_of(&b, i), (0, 0, i as u8 + 1), "slot {i}");
    }
}

#[test]
fn the_self_index_of_every_record_is_its_slot_plus_the_base_whatever_was_stored() {
    let mut b = raw(&[1]);
    for i in 0..4 {
        b[SLOTS + i * 8 + 3] = 0xEE;
    }
    derive(&codec(), FORMAT, LAYOUT, "M1", &mut b, 0, false).unwrap();
    for i in 0..4 {
        assert_eq!(links_of(&b, i).2, i as u8 + 1);
    }
}

#[test]
fn only_a_model_in_the_regenerate_list_writes_and_reports_links() {
    let r = spec().region("cp.slots").unwrap();
    assert!(regenerates(r, "M1") && !regenerates(r, "M2"));
    // M2 keeps whatever is stored
    let mut b = raw(&[0, 2]);
    for i in 0..4 {
        b[SLOTS + i * 8 + 1..SLOTS + i * 8 + 4].copy_from_slice(&[7, 8, 9]);
    }
    derive(&codec(), FORMAT, LAYOUT, "M2", &mut b, 0, false).unwrap();
    assert_eq!(links_of(&b, 0), (7, 8, 9));
    // and a stale link is reported for M1 only
    let c = codec();
    assert_eq!(
        link_differences(&c, FORMAT, LAYOUT, "M1", &b, 0)
            .unwrap()
            .len(),
        12 - links_ok(&b)
    );
    assert!(link_differences(&c, FORMAT, LAYOUT, "M2", &b, 0)
        .unwrap()
        .is_empty());
    // the doc keys that M1 leaves out of a plain document, and M2 keeps
    let keys = |m: &str| {
        derived_fields(spec(), r, m)
            .iter()
            .map(|f| f.key.as_str())
            .collect::<Vec<_>>()
    };
    assert_eq!(keys("M1"), ["cp.s.next", "cp.s.prev", "cp.s.own"]);
    assert!(keys("M2").is_empty());
    let tags = spec().region("cp.tags").unwrap();
    assert!(only_derived(spec(), tags, "M2") && only_derived(spec(), tags, "M1"));
    assert!(!only_derived(spec(), r, "M1"));
}

/// How many of the 12 link values of `b` already equal the regenerated ones for the live slots {0, 2}.
fn links_ok(b: &[u8]) -> usize {
    let want = built("M1", &[0, 2]);
    (0..4)
        .flat_map(|i| (1..4).map(move |k| SLOTS + i * 8 + k))
        .filter(|&at| b[at] == want[at])
        .count()
}

#[test]
fn the_kept_values_carry_a_differing_copy_and_a_stale_link_and_put_them_back() {
    let mut stored = built("M1", &[0, 2, 3]);
    stored[HEAD] = b'#';
    stored[SLOTS + 1] = 9; // next of slot 0
    stored[WORDS + 5] ^= 0x40;
    let c = codec();
    let kept = kept_values(&c, FORMAT, LAYOUT, "M1", &stored, 0).unwrap();
    let rows: Vec<(&str, usize, SpanKind)> = kept
        .iter()
        .map(|k| (k.region.as_str(), k.in_region, k.kind))
        .collect();
    assert_eq!(
        rows,
        [
            ("cp.words", 0, SpanKind::Copy),
            ("cp.head", 0, SpanKind::Copy),
            ("cp.slots", 1, SpanKind::Link),
        ]
    );
    // a clean build of the same values and the kept list is the stored file again
    let mut again = built("M1", &[0, 2, 3]);
    again[WORDS..WORDS + 8].copy_from_slice(&stored[WORDS..WORDS + 8]);
    let mut rebuilt = built("M1", &[0, 2, 3]);
    rebuilt[COPY..COPY + 8].copy_from_slice(&stored[COPY..COPY + 8]);
    derive(&c, FORMAT, LAYOUT, "M1", &mut rebuilt, 0, false).unwrap();
    apply_kept(spec(), &mut rebuilt, 0, Some(&kept_to_value(&kept))).unwrap();
    assert_eq!(rebuilt, stored);
    // nothing is kept for a clean file, and a bad list is refused
    assert!(kept_values(&c, FORMAT, LAYOUT, "M1", &built("M1", &[1]), 0)
        .unwrap()
        .is_empty());
    assert!(apply_kept(
        spec(),
        &mut again,
        0,
        Some(&json!([{"region": "nope", "offset": 0, "hex": "00"}]))
    )
    .is_err());
    assert!(apply_kept(
        spec(),
        &mut again,
        0,
        Some(&json!([{"region": "cp.head", "offset": 60, "hex": "00"}]))
    )
    .is_err());
    assert!(apply_kept(spec(), &mut again, 0, Some(&json!({}))).is_err());
}

// ------------------------------------------------------------------------------ a copy across an embedded format

/// An outer format `ou` (head 0..4, the embedded part `in` at 4..12, a mirror of the inner body at 12..20) around the
/// inner format `inn` (body 0..8).
fn nested() -> &'static Spec {
    static SPEC: OnceLock<Spec> = OnceLock::new();
    SPEC.get_or_init(|| {
        let region = |key: &str, format: &str, offset: usize, size: usize, extra: Value| {
            let mut r = marks(json!({"key": key, "format": format, "layouts": ["l"], "offset": offset,
                "size": size, "kind": "structure", "name": key}));
            for (k, v) in extra.as_object().unwrap() {
                r[k] = v.clone();
            }
            r
        };
        let fields = json!({
            "schema_version": "1.0.0", "spec_version": "1.0.0",
            "formats": [
                marks(json!({"key": "inn", "name": "Inner", "radio": "Demo",
                    "layouts": [{"name": "l", "size": 8}]})),
                marks(json!({"key": "ou", "name": "Outer", "radio": "Demo", "embeds": "inn",
                    "layouts": [{"name": "l", "size": 20}]})),
            ],
            "regions": [
                region("inn.body", "inn", 0, 8, json!({"kind": "unknown"})),
                region("ou.head", "ou", 0, 4, json!({"kind": "unknown"})),
                region("ou.inner", "ou", 4, 8, json!({})),
                region("ou.mirror", "ou", 12, 8, json!({"copy_of": "inn.body",
                    "copy_transform": {"kind": "byte_order", "width": 4}})),
            ],
            "records": [], "fields": [],
        });
        let version = json!({"schema_version": "1.0.0", "spec_version": "1.0.0", "date": "2026-01-01", "radios": ["Demo"]});
        let files: Vec<(&'static str, &'static str)> = vec![
            ("fields.json", Box::leak(fields.to_string().into_boxed_str())),
            ("version.json", Box::leak(version.to_string().into_boxed_str())),
        ];
        Spec::new(Box::leak(files.into_boxed_slice())).expect("the nested spec loads")
    })
}

fn nested_buf() -> Vec<u8> {
    let mut b = vec![0u8; 20];
    b[4..12].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
    b
}

#[test]
fn a_cross_format_copy_pair_carries_the_offset_of_the_embedded_part() {
    let s = nested();
    let pairs = copy_pairs(s, "ou", "l");
    assert_eq!(pairs.len(), 1);
    assert_eq!(
        (pairs[0].0.key.as_str(), pairs[0].1.key.as_str(), pairs[0].2),
        ("ou.mirror", "inn.body", 4)
    );
    // the embedded format alone has no such pair, and a same-format pair has offset zero
    assert!(copy_pairs(s, "inn", "l").is_empty());
    assert!(copy_pairs(spec(), FORMAT, LAYOUT).iter().all(|p| p.2 == 0));
}

#[test]
fn applying_copies_across_the_embedded_format_reads_the_original_at_its_offset() {
    let mut b = nested_buf();
    apply_copies(nested(), "ou", "l", &mut b).unwrap();
    assert_eq!(&b[12..20], &[4, 3, 2, 1, 8, 7, 6, 5]);
    assert_eq!(&b[4..12], &[1, 2, 3, 4, 5, 6, 7, 8]);
    assert!(copy_mismatches(nested(), "ou", "l", &b).is_empty());
    // the inner format alone builds and checks as before
    let mut inner = vec![9u8; 8];
    apply_copies(nested(), "inn", "l", &mut inner).unwrap();
    assert_eq!(inner, [9; 8]);
}

#[test]
fn a_cross_format_copy_that_differs_is_reported_with_the_key_the_original_and_the_offset() {
    let mut b = nested_buf();
    apply_copies(nested(), "ou", "l", &mut b).unwrap();
    b[12 + 5] ^= 0x01;
    assert_eq!(
        copy_mismatches(nested(), "ou", "l", &b),
        [("ou.mirror".to_owned(), "inn.body".to_owned(), 12 + 5)]
    );
    let c = Codec::new(nested(), FieldTypes::new(&[]));
    assert_eq!(
        copy_differences(&c, "ou", "l", "M", &b, 0).unwrap(),
        [("ou.mirror".to_owned(), 12 + 5)]
    );
    let kept = kept_values(&c, "ou", "l", "M", &b, 0).unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(
        (kept[0].at, kept[0].in_region, kept[0].first_diff),
        (12, 0, 17)
    );
    // derive writes the copy from the original at the embedded offset, and reports the span at its absolute offset
    let mut d = b.clone();
    let spans = derive(&c, "ou", "l", "M", &mut d, 0, false).unwrap();
    assert_eq!(spans.len(), 1);
    assert_eq!((spans[0].at, spans[0].len), (12, 8));
    assert_eq!(&d[12..20], &[4, 3, 2, 1, 8, 7, 6, 5]);
    // too short a buffer is refused
    assert!(apply_copies(nested(), "ou", "l", &mut b[..16]).is_err());
}

// ------------------------------------------------------------------ a block larger than the region it copies

// format `sa` (8 bytes: head 0..4, rest 4..8); format `sb` embeds it at 0..8 and holds a block of 16 bytes at
// 8..24: the copy of `sa.head` (8..12) and 12 own bytes (12..24)
const SB_LAYOUT: &str = "sl";
const SB_BLOCK_COPY: usize = 8;
const SB_OWN: usize = 12;
const SB_SIZE: usize = 24;

fn split_spec() -> &'static Spec {
    static SPEC: OnceLock<Spec> = OnceLock::new();
    SPEC.get_or_init(|| {
        let region = |key: &str, format: &str, offset: usize, size: usize, extra: Value| {
            let mut r = marks(json!({"key": key, "format": format, "layouts": [SB_LAYOUT], "offset": offset,
                "size": size, "kind": "unknown", "name": key}));
            for (k, v) in extra.as_object().unwrap() {
                r[k] = v.clone();
            }
            r
        };
        let fields = json!({
            "schema_version": "1.0.0", "spec_version": "1.0.0",
            "formats": [
                marks(json!({"key": "sa", "name": "SA", "radio": "Demo",
                    "layouts": [{"name": SB_LAYOUT, "size": 8, "models": ["M1"]}]})),
                marks(json!({"key": "sb", "name": "SB", "radio": "Demo", "embeds": "sa",
                    "layouts": [{"name": SB_LAYOUT, "size": SB_SIZE, "models": ["M1"]}]})),
            ],
            "regions": [
                region("sa.head", "sa", 0, 4, json!({})),
                region("sa.rest", "sa", 4, 4, json!({})),
                region("sb.image", "sb", 0, 8, json!({"kind": "structure"})),
                region("sb.block_copy", "sb", SB_BLOCK_COPY, 4, json!({"copy_of": "sa.head"})),
                region("sb.block_own", "sb", SB_OWN, 12, json!({})),
            ],
            "records": [],
            "fields": [],
        });
        let version = json!({"schema_version": "1.0.0", "spec_version": "1.0.0", "date": "2026-01-01", "radios": ["Demo"]});
        let files: Vec<(&'static str, &'static str)> = vec![
            ("fields.json", Box::leak(fields.to_string().into_boxed_str())),
            ("version.json", Box::leak(version.to_string().into_boxed_str())),
        ];
        Spec::new(Box::leak(files.into_boxed_slice())).expect("the split block spec loads")
    })
}

fn split_codec() -> Codec<'static> {
    Codec::new(split_spec(), FieldTypes::new(&[]))
}

/// A buffer of `sb` whose copy equals the original and whose own bytes are non-zero.
fn split_buf() -> Vec<u8> {
    let mut b = vec![0u8; SB_SIZE];
    b[..8].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
    b[SB_BLOCK_COPY..SB_BLOCK_COPY + 4].copy_from_slice(&[1, 2, 3, 4]);
    for (i, x) in b[SB_OWN..].iter_mut().enumerate() {
        *x = 0xA0 + i as u8;
    }
    b
}

#[test]
fn applying_the_copies_of_a_split_block_writes_only_the_copied_bytes() {
    let mut b = split_buf();
    let own = b[SB_OWN..].to_vec();
    b[SB_BLOCK_COPY..SB_BLOCK_COPY + 4].fill(0);
    apply_copies(split_spec(), "sb", SB_LAYOUT, &mut b).unwrap();
    assert_eq!(&b[SB_BLOCK_COPY..SB_BLOCK_COPY + 4], &[1, 2, 3, 4]);
    assert_eq!(&b[SB_OWN..], &own[..]);
    assert_eq!(&b[..8], &[1, 2, 3, 4, 5, 6, 7, 8]);
}

#[test]
fn a_split_block_with_equal_copy_and_arbitrary_own_bytes_derives_to_itself() {
    let b = split_buf();
    let c = split_codec();
    let mut d = b.clone();
    derive(&c, "sb", SB_LAYOUT, "M1", &mut d, 0, false).unwrap();
    assert_eq!(d, b);
    assert!(kept_values(&c, "sb", SB_LAYOUT, "M1", &b, 0)
        .unwrap()
        .is_empty());
    assert!(copy_differences(&c, "sb", SB_LAYOUT, "M1", &b, 0)
        .unwrap()
        .is_empty());
    assert!(copy_mismatches(split_spec(), "sb", SB_LAYOUT, &b).is_empty());
}

#[test]
fn a_changed_copied_byte_is_reported_once_and_a_changed_own_byte_never() {
    let c = split_codec();
    let mut b = split_buf();
    b[SB_BLOCK_COPY + 2] ^= 0x40;
    assert_eq!(
        copy_differences(&c, "sb", SB_LAYOUT, "M1", &b, 0).unwrap(),
        [("sb.block_copy".to_owned(), SB_BLOCK_COPY + 2)]
    );
    let mut b = split_buf();
    b[SB_OWN + 5] ^= 0x40;
    assert!(copy_differences(&c, "sb", SB_LAYOUT, "M1", &b, 0)
        .unwrap()
        .is_empty());
    let mut d = b.clone();
    derive(&c, "sb", SB_LAYOUT, "M1", &mut d, 0, true).unwrap();
    assert_eq!(d, b, "a derive keeps the changed own byte");
}
