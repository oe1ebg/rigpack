//! Unit tier of the pack (data-free): images are built here from zeros and a few made-up bytes.

use serde_json::{json, Value};

use rigpack_codec::dump::View;
use rigpack_codec::secrets::SecretsSource;
use rigpack_codec::{Detected, ExportMode, ExportOptions, Format, ImportOptions, Kit, Parsed};
use rigpack_spec::ModelStatus;

use super::*;

static KIT: Kit = Kit::new(&[&TOYCLONE]);

fn size(format: &str, layout: &str) -> usize {
    toyclone_spec()
        .format(format)
        .unwrap()
        .layout(layout)
        .unwrap()
        .size
}

/// An image of layout `a` or `b` that is zero except for the magic, the model code and the firmware string.
fn blank(model: &[u8; 4]) -> Vec<u8> {
    let layout = if model == b"TC1A" || model == b"TC9Z" {
        "a"
    } else {
        "b"
    };
    let mut b = vec![0u8; size(IMAGE, layout)];
    b[..4].copy_from_slice(b"TCIM");
    b[4..8].copy_from_slice(model);
    b[8..16].copy_from_slice(b"1.00    ");
    b
}

fn blank_container(model: &[u8; 4]) -> Vec<u8> {
    let img = blank(model);
    let layout = if img.len() == size(IMAGE, "a") {
        "a"
    } else {
        "b"
    };
    let mut c = vec![0u8; size(CONTAINER, layout)];
    c[..4].copy_from_slice(b"TOYC");
    c[4] = 1;
    c[6..10].copy_from_slice(model);
    c[10..20].copy_from_slice(b"TCW 2.1.0 ");
    c[212..212 + img.len()].copy_from_slice(&img);
    let n = c.len() - 2;
    let sum = container_sum(&c);
    c[n..].copy_from_slice(&sum.to_le_bytes());
    c
}

fn export(p: &Parsed) -> Value {
    p.export(ExportOptions {
        mode: ExportMode::Lossless,
        ..ExportOptions::default()
    })
    .unwrap()
}

fn codes(bytes: &[u8]) -> Vec<(String, Option<usize>)> {
    KIT.check(bytes)
        .unwrap()
        .findings
        .into_iter()
        .map(|f| (f.code, f.offset))
        .collect()
}

#[test]
fn the_kit_accepts_the_pack() {
    KIT.validate().unwrap();
    let d = &KIT.descriptors()[0];
    assert_eq!(d["id"], "toyclone");
    assert_eq!(d["field_types"], json!(["tc_digits"]));
    assert_eq!(TOYCLONE.display_name(), "TC-1 (toyclone, synthetic)");
    assert_eq!(d["check_rules"].as_array().unwrap().len(), 4);
}

#[test]
fn blank_images_and_containers_round_trip() {
    for model in [b"TC1A", b"TC1B", b"TC1C"] {
        for bytes in [blank(model), blank_container(model)] {
            let p = KIT.parse(&bytes).unwrap();
            assert_eq!(KIT.build(&p).unwrap(), bytes, "{model:?}");
            assert_eq!(p.detected().pack, "toyclone");
            assert!(p.secrets_document().is_some());
            assert_eq!(p.info().unwrap()["model_code"].as_str().unwrap().len(), 4);
        }
    }
}

#[test]
fn detection_is_by_content_and_needs_the_right_size() {
    let a = blank(b"TC1A");
    let d = KIT.detect(&a).unwrap().2;
    assert_eq!(
        (d.layout.as_str(), d.model.as_deref(), d.model_status),
        ("a", Some("TC1A"), Some(ModelStatus::Verified))
    );
    assert_eq!(d.model_offset, Some(4));
    assert_eq!(
        KIT.detect(&blank(b"TC1C")).unwrap().2.model_status,
        Some(ModelStatus::Unverified)
    );
    let c = KIT.detect(&blank_container(b"TC1B")).unwrap().2;
    assert_eq!(
        (c.format.as_str(), c.layout.as_str(), c.model_offset),
        ("tc_container", "b", Some(6))
    );
    // an unknown model code is placed by the size
    let mut z = a.clone();
    z[4..8].copy_from_slice(b"TC9Z");
    let d = KIT.detect(&z).unwrap().2;
    assert_eq!(
        (d.layout.as_str(), d.model_status),
        ("a", Some(ModelStatus::Unknown))
    );
    // no hit: wrong magic, short, a model code that is not text, a known model with the wrong size, unknown with no size
    let mut bad = a.clone();
    bad[0] = b'X';
    assert!(KIT.detect(&bad).is_err());
    assert!(KIT.detect(&a[..10]).is_err());
    let mut nontext = a.clone();
    nontext[5] = 0x01;
    assert!(KIT.detect(&nontext).is_err());
    assert!(KIT.detect(&a[..a.len() - 1]).is_err());
    let mut odd = z.clone();
    odd.push(0);
    assert!(KIT.detect(&odd).is_err());
    assert!(layout_of(toyclone_spec(), IMAGE, &odd).is_none());
    assert_eq!(
        layout_of(toyclone_spec(), IMAGE, &a[..100]).as_deref(),
        Some("a")
    );
    assert!(layout_of(toyclone_spec(), CONTAINER, &a).is_none());
    assert!(resolve_layout(toyclone_spec(), "nope", "TC1A", 1).is_none());
    // the loose test is the magic alone
    assert!(TcImage.identify_loose(&a[..4]) && !TcImage.identify_loose(b"XXXX"));
    assert!(TcContainer.identify_loose(b"TOYC") && !TcContainer.identify_loose(b"TCIM"));
    assert!(TcImage.parse(toyclone_spec(), b"nope").is_err());
    assert!(TcContainer.parse(toyclone_spec(), b"nope").is_err());
}

#[test]
fn a_valid_blank_image_checks_clean_and_the_mutants_show_up() {
    let a = blank(b"TC1A");
    assert!(codes(&a).is_empty());
    assert!(codes(&blank_container(b"TC1B")).is_empty());
    // the checksum
    let mut c = blank_container(b"TC1A");
    let n = c.len();
    c[n - 1] ^= 1;
    assert_eq!(codes(&c), [("bad-checksum".to_owned(), Some(n - 2))]);
    // a skipped slot that is not used, and a used slot with the placeholder name
    let mut m = a.clone();
    m[24 + 13] |= 0x80; // skip slot 0
    assert_eq!(codes(&m), [("bitmap-inconsistent".to_owned(), Some(37))]);
    let mut u = a.clone();
    u[24] |= 1; // used slot 0, whose name field is zero: not the placeholder
    assert!(codes(&u).is_empty());
    u[98 + 8..98 + 16].copy_from_slice(b"<empty>\xff");
    assert_eq!(codes(&u), [("bitmap-inconsistent".to_owned(), Some(24))]);
    // a model that is listed but not verified, in a container as well
    assert_eq!(
        codes(&blank(b"TC1C")),
        [("unverified-model".to_owned(), Some(4))]
    );
    assert_eq!(
        codes(&blank_container(b"TC1C")),
        [("unverified-model".to_owned(), Some(6))]
    );
    // a file that is neither: no layout can be named
    let mut weird = a.clone();
    weird[4..8].copy_from_slice(b"TC9Z");
    weird.push(0);
    let r = KIT.check(&weird).unwrap();
    assert_eq!(r.findings[0].code, "structure");
    // the copy of the settings
    let mut k = a.clone();
    k[74 + 2] = 5;
    assert_eq!(codes(&k), [("structure".to_owned(), Some(76))]);
}

#[test]
fn bytes_that_are_not_a_value_stop_the_parse_with_an_offset() {
    let mut a = blank(b"TC1A");
    a[98..102].copy_from_slice(&[0xFF; 4]); // BCD frequency with nibbles above 9
    let e = KIT.parse(&a).unwrap_err();
    let loc = e.location().expect("offset and region");
    assert_eq!((loc.offset, loc.region.as_str()), (98, "tc_image.channels"));
    // a secret with bad BCD is refused without its bytes
    let mut s = blank(b"TC1A");
    s[50..52].copy_from_slice(&[0xAB, 0xCD]);
    let e = KIT.parse(&s).unwrap_err().to_string();
    assert!(!e.to_lowercase().contains("abcd"), "{e}");
    // the file ends inside a region
    let p = Parsed::new(Detected::new(IMAGE, "a", RADIO, 10), vec![0; 10]);
    assert!(TcContainer.views(&p).is_err());
}

#[test]
fn import_refuses_documents_that_do_not_fit() {
    let a = blank(b"TC1A");
    let p = KIT.parse(&a).unwrap();
    let secrets = || SecretsSource::Original(p.secrets());
    let import = |doc: &Value| {
        KIT.import(
            doc,
            &ImportOptions {
                secrets: secrets(),
                ..ImportOptions::default()
            },
        )
    };
    let good = export(&p);
    assert_eq!(import(&good).unwrap(), a);
    let mut no_layout = good.clone();
    no_layout.as_object_mut().unwrap().remove("layout");
    assert!(import(&no_layout)
        .unwrap_err()
        .to_string()
        .contains("no layout"));
    let mut bad_layout = good.clone();
    bad_layout["layout"] = json!("zz");
    assert!(import(&bad_layout)
        .unwrap_err()
        .to_string()
        .contains("unknown layout"));
    let mut no_section = good.clone();
    no_section.as_object_mut().unwrap().remove("settings");
    assert!(import(&no_section)
        .unwrap_err()
        .to_string()
        .contains("no section settings"));
    let mut short = good.clone();
    short["channels"].as_array_mut().unwrap().pop();
    assert!(import(&short)
        .unwrap_err()
        .to_string()
        .contains("expected a list of 100"));
    let mut dup = good.clone();
    dup["unknown_hex"] = json!([{"name": "x", "offset": 0, "length": 2}]);
    assert!(import(&dup).is_err());
    // a container needs its own section; an image document is not a container document
    let mut as_container = good.clone();
    as_container["source"]["format"] = json!("tc_container");
    assert!(import(&as_container)
        .unwrap_err()
        .to_string()
        .contains("section container"));
    // a bad frequency value
    let mut bad = good.clone();
    bad["channels"][0]["rx_hz"] = json!(1_000_000_005u64);
    assert!(import(&bad).is_err());
    // a build without a decoded document
    let bare = Parsed::new(Detected::new(IMAGE, "a", RADIO, 0), Vec::new());
    assert!(KIT.build(&bare).is_err());
}

#[test]
fn the_views_of_a_container_are_the_container_and_its_image() {
    let bytes = blank_container(b"TC1A");
    let p = KIT.parse(&bytes).unwrap();
    let views: Vec<View> = KIT.views(&p).unwrap();
    assert_eq!(views.len(), 2);
    assert_eq!(views[1].format, "tc_image");
    assert_eq!(views[1].base, 212);
    assert_eq!(views[1].replaces.as_deref(), Some("tc_container.image"));
    assert_eq!(views[1].bytes.len(), size(IMAGE, "a"));
    // the regions of the image and the container
    let regions = KIT.pack("toyclone").unwrap().formats()[1]
        .regions(toyclone_spec(), &bytes)
        .unwrap();
    assert!(regions.iter().any(|r| r.key == "tc_container.blob"));
}

#[test]
fn the_codec_and_the_spec_are_shared() {
    assert!(std::ptr::eq(toyclone_spec(), TOYCLONE.spec()));
    assert!(toyclone_codec().types.knows("tc_digits"));
    assert_eq!(image_base(&toyclone_codec()), 212);
    assert_eq!(container_sum(&[1, 2, 3, 4, 5]), 6);
    assert_eq!(container_sum(&[]), 0);
}
