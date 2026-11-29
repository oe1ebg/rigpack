//! Unit tests of the masking functions, the deterministic seed source and the record helpers.

use rigpack_spec::MaskFunction::{XorLcg32, XorRepeat};
use serde_json::json;

use crate::mask::{self, apply, key_stream, DeterministicSeeds, SeedSource};

#[test]
fn xor_repeat_follows_the_hand_computed_vector() {
    // seed 0x11 0x22 0x33, eight bytes of 0xAA: key 11 22 33 11 22 33 11 22
    let seed = [0x11, 0x22, 0x33];
    assert_eq!(
        key_stream(XorRepeat, &seed, 8),
        [0x11, 0x22, 0x33, 0x11, 0x22, 0x33, 0x11, 0x22]
    );
    let mut b = [0xAA; 8];
    apply(XorRepeat, &seed, &mut b);
    assert_eq!(b, [0xBB, 0x88, 0x99, 0xBB, 0x88, 0x99, 0xBB, 0x88]);
}

#[test]
fn xor_lcg32_follows_the_hand_computed_vector() {
    // seed 1 (little-endian 01 00 00 00): s1 = 1664525 + 1013904223 = 1015568748 = 0x3C6E_F35F -> key 0x3C
    // s2 = s1 * 1664525 + 1013904223 mod 2^32 = 0x47E8_5D3A? computed below from the definition
    let mut s: u32 = 1;
    let mut want = Vec::new();
    for _ in 0..6 {
        s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        want.push((s >> 24) as u8);
    }
    assert_eq!(want[0], 0x3C);
    assert_eq!(key_stream(XorLcg32, &[1, 0, 0, 0], 6), want);
    let mut b = [0u8; 6];
    apply(XorLcg32, &[1, 0, 0, 0], &mut b);
    assert_eq!(b.to_vec(), want);
}

#[test]
fn masking_twice_gives_the_input_back_and_another_seed_differs() {
    for (f, seeds) in [
        (
            XorRepeat,
            vec![vec![1u8], vec![9, 8], vec![1, 2, 3, 4, 5, 6, 7, 8]],
        ),
        (
            XorLcg32,
            vec![vec![1, 0, 0, 0], vec![0xDE, 0xAD, 0xBE, 0xEF]],
        ),
    ] {
        for seed in &seeds {
            for len in [1usize, 5, 16, 33] {
                let plain: Vec<u8> = (0..len as u8)
                    .map(|i| i.wrapping_mul(7).wrapping_add(3))
                    .collect();
                let mut x = plain.clone();
                apply(f, seed, &mut x);
                assert_ne!(x, plain, "{f:?} {seed:?} {len}");
                apply(f, seed, &mut x);
                assert_eq!(x, plain);
            }
        }
    }
    let mut a = [0u8; 8];
    let mut b = [0u8; 8];
    apply(XorLcg32, &[1, 0, 0, 0], &mut a);
    apply(XorLcg32, &[2, 0, 0, 0], &mut b);
    assert_ne!(a, b);
}

#[test]
fn the_deterministic_source_repeats_for_a_start_value_and_never_repeats_a_draw() {
    let (a, b) = (DeterministicSeeds::new(7), DeterministicSeeds::new(7));
    let mut seen = Vec::new();
    for _ in 0..50 {
        let (mut x, mut y) = ([0u8; 4], [0u8; 4]);
        a.fill(&mut x).unwrap();
        b.fill(&mut y).unwrap();
        assert_eq!(x, y);
        assert!(!seen.contains(&x));
        seen.push(x);
    }
    let mut z = [0u8; 12];
    DeterministicSeeds::new(8).fill(&mut z).unwrap();
    let mut w = [0u8; 12];
    DeterministicSeeds::new(7).fill(&mut w).unwrap();
    assert_ne!(z, w);
    let mut two = [0u8; 2];
    let c = DeterministicSeeds::new(0);
    let (mut p, mut q) = ([0u8; 2], [0u8; 2]);
    c.fill(&mut p).unwrap();
    c.fill(&mut q).unwrap();
    c.fill(&mut two).unwrap();
    assert!(p != q && q != two);
}

fn spec() -> &'static rigpack_spec::Spec {
    crate::testkit::masked_spec()
}

#[test]
fn prepare_keeps_a_stored_seed_and_draws_a_missing_one() {
    let spec = spec();
    let src = DeterministicSeeds::new(1);
    let mut e = json!({"name": "x"});
    mask::prepare_record(spec, "fmt", "m.rec", &mut e, Some(&src)).unwrap();
    let seed = e["seed"].as_str().unwrap().to_owned();
    assert_eq!(seed.len(), 8);
    // a second prepare keeps it
    mask::prepare_record(spec, "fmt", "m.rec", &mut e, Some(&src)).unwrap();
    assert_eq!(e["seed"], seed.as_str());
}

#[test]
fn prepare_without_a_source_names_the_format_and_the_field() {
    let spec = spec();
    let mut e = json!({"name": "x"});
    let m = mask::prepare_record(spec, "fmt", "m.rec", &mut e, None)
        .unwrap_err()
        .to_string();
    assert!(m.contains("fmt") && m.contains("m.rec.name"), "{m}");
}

#[test]
fn prepare_refuses_a_bad_seed_without_showing_it() {
    let spec = spec();
    for bad in ["abcd", "00112233445566778899", "zzzzzzzzzzzzzzzz"] {
        let mut e = json!({"name": "x", "seed": bad});
        let m = mask::prepare_record(spec, "fmt", "m.rec", &mut e, None)
            .unwrap_err()
            .to_string();
        assert!(m.contains("m.rec.seed"), "{m}");
        assert!(!m.contains(bad), "{m}");
    }
    let mut e = json!({"name": "x", "seed": 5});
    assert!(mask::prepare_record(spec, "fmt", "m.rec", &mut e, None).is_err());
}

#[test]
fn take_seeds_moves_the_seed_into_the_lossless_extras_and_drop_removes_it() {
    let spec = spec();
    let mut e = json!({"name": "x", "seed": "00112233"});
    let mut extra = Vec::new();
    mask::take_seeds(spec, "m.rec", &mut e, "settings", &mut extra);
    assert_eq!(e, json!({"name": "x"}));
    assert_eq!(extra, vec![("settings.seed".to_owned(), json!("00112233"))]);
    let mut d = json!({"settings": {"name": "x", "seed": "00112233"}, "other": {"seed": "00"}});
    mask::drop_seeds(spec, &mut d);
    assert_eq!(
        d,
        json!({"settings": {"name": "x"}, "other": {"seed": "00"}})
    );
}

fn codec() -> crate::Codec<'static> {
    static TYPES: [&dyn crate::FieldType; 0] = [];
    crate::Codec::new(spec(), crate::FieldTypes::new(&TYPES))
}

#[test]
fn the_walker_masks_on_encode_and_unmasks_on_decode_with_the_stored_seed() {
    use crate::format::walker::At;
    let c = codec();
    let doc = json!({"name": "ABCDEFGH", "seed": "01000000", "pass": "xyz", "pseed": "a5c3"});
    let mut buf = vec![0u8; 17];
    c.encode_record("m.rec", &doc, &mut buf, 0, crate::EncodeOptions::STRICT)
        .unwrap();
    // the stored text is the plain text XOR the key stream of the seed
    let key = key_stream(XorLcg32, &[1, 0, 0, 0], 8);
    let want: Vec<u8> = b"ABCDEFGH".iter().zip(&key).map(|(a, k)| a ^ k).collect();
    assert_eq!(&buf[..8], want.as_slice());
    assert_eq!(&buf[8..12], &[1, 0, 0, 0]);
    assert_eq!(buf[12], b'x' ^ 0xa5);
    assert_eq!(buf[13], b'y' ^ 0xc3);
    assert_eq!(buf[14], b'z' ^ 0xa5);
    let mut out = serde_json::Map::new();
    c.decode_record("m.rec", &buf, At::new(0, "r"), &mut out)
        .unwrap();
    assert_eq!(out["name"], "ABCDEFGH");
    assert_eq!(out["pass"], "xyz");
    assert_eq!(out["seed"], "01000000");
}

#[test]
fn a_different_seed_stores_different_bytes_for_the_same_value() {
    let c = codec();
    let mut a = vec![0u8; 17];
    let mut b = vec![0u8; 17];
    let d = |s: &str| json!({"name": "ABCDEFGH", "seed": s, "pass": "xyz", "pseed": "a5c3"});
    c.encode_record(
        "m.rec",
        &d("01000000"),
        &mut a,
        0,
        crate::EncodeOptions::STRICT,
    )
    .unwrap();
    c.encode_record(
        "m.rec",
        &d("02000000"),
        &mut b,
        0,
        crate::EncodeOptions::STRICT,
    )
    .unwrap();
    assert_ne!(a[..8], b[..8]);
}

#[test]
fn a_secret_masked_field_never_shows_its_value_in_an_error() {
    use crate::format::walker::At;
    let c = codec();
    // a record too short for the masked secret
    let mut out = serde_json::Map::new();
    let e = c
        .decode_record("m.rec", &[0u8; 5], At::new(0, "r"), &mut out)
        .unwrap_err();
    assert!(!e.to_string().contains("xyz"));
}
