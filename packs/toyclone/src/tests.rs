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
    // the info: the load length is the size of the image, the state marker is new_file
    c[20..22].copy_from_slice(&(img.len() as u16).to_le_bytes());
    c[24] = 2;
    c[212..212 + img.len()].copy_from_slice(&img);
    let n = c.len() - 2;
    let sum = container_sum(&c);
    c[n..].copy_from_slice(&sum.to_le_bytes());
    c
}

/// The reflected CRC-32, bitwise, written here again so that the test does not use the codec's.
fn crc32_of(parts: &[&[u8]]) -> u32 {
    let mut crc = u32::MAX;
    for &b in parts.iter().flat_map(|p| p.iter()) {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}

/// A banner file around a blank image: the banner text is the upper-case hex CRC-32 of everything after the banner
/// followed by the suffix that the spec declares.
fn blank_banner(model: &[u8; 4], trim: i8, hold: u8) -> Vec<u8> {
    let decl = &toyclone_spec().format(BANNER).unwrap().checksums[0];
    let suffix =
        rigpack_codec::format::walker::from_hex(decl.suffix_hex.as_deref().unwrap()).unwrap();
    let mut body = vec![trim as u8, hold];
    body.extend_from_slice(&blank(model));
    let crc = crc32_of(&[&body, &suffix]);
    let mut b = b"TCBN".to_vec();
    b.extend_from_slice(format!("{crc:08X}").as_bytes());
    b.extend_from_slice(&body);
    b
}

fn export(p: &Parsed) -> Value {
    p.export(ExportOptions {
        mode: ExportMode::Lossless,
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
    assert_eq!(d["check_rules"].as_array().unwrap().len(), 8);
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
    assert!(TcImage.detect(b"nope").is_none() && TcContainer.detect(b"nope").is_none());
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

// ------------------------------------------------------------------------------------ container info (WP1)

fn container_doc(bytes: &[u8]) -> Value {
    export(&KIT.parse(bytes).unwrap())
}

fn rebuild(doc: &Value, original: &[u8]) -> Vec<u8> {
    let p = KIT.parse(original).unwrap();
    KIT.import(
        doc,
        &ImportOptions {
            secrets: SecretsSource::Original(p.secrets()),
            ..ImportOptions::default()
        },
    )
    .unwrap()
}

#[test]
fn the_container_info_is_parsed_exported_and_built_from_the_spec() {
    for (model, load) in [(b"TC1A", 1734u64), (b"TC1B", 3334)] {
        let c = blank_container(model);
        let doc = container_doc(&c);
        assert_eq!(doc["container"]["load_len"], load);
        assert_eq!(doc["container"]["save_count"], 0);
        assert_eq!(doc["container"]["state"], "new_file");
        assert_eq!(KIT.build(&KIT.parse(&c).unwrap()).unwrap(), c);
    }
}

#[test]
fn a_wrong_stored_load_length_is_rebuilt_from_the_layout() {
    for (model, load) in [(b"TC1A", 1734u16), (b"TC1B", 3334)] {
        let c = blank_container(model);
        for wrong in [0u64, 9999] {
            let mut doc = container_doc(&c);
            doc["container"]["load_len"] = json!(wrong);
            let out = rebuild(&doc, &c);
            assert_eq!(u16::from_le_bytes([out[20], out[21]]), load, "{model:?}");
            // the checksum covers the rewritten value
            assert_eq!(out, c);
            assert!(codes(&out).is_empty());
        }
    }
}

#[test]
fn the_load_length_rule_reports_a_wrong_stored_length_and_the_rebuild_is_right() {
    let c = blank_container(b"TC1A");
    let mut wrong = c.clone();
    wrong[20..22].copy_from_slice(&9999u16.to_le_bytes());
    let n = wrong.len() - 2;
    let sum = container_sum(&wrong);
    wrong[n..].copy_from_slice(&sum.to_le_bytes());
    assert_eq!(codes(&wrong), [("bad-load-length".to_owned(), Some(20))]);
    let f = &KIT.check(&wrong).unwrap().findings[0];
    assert_eq!(f.region, "tc_container.info");
    // the rebuild carries the correct length, so the wrong file is a check case only
    let p = KIT.parse(&wrong).unwrap();
    assert_eq!(KIT.build(&p).unwrap(), c);
    // the good containers have no such finding
    for m in [b"TC1A", b"TC1B"] {
        assert!(!codes(&blank_container(m))
            .iter()
            .any(|(c, _)| c == "bad-load-length"));
    }
}

#[test]
fn the_save_count_is_written_as_given_and_survives_a_round_trip() {
    let c = blank_container(b"TC1A");
    let mut doc = container_doc(&c);
    doc["container"]["save_count"] = json!(258);
    let out = rebuild(&doc, &c);
    assert_eq!(&out[22..24], &258u16.to_le_bytes());
    assert_eq!(KIT.build(&KIT.parse(&out).unwrap()).unwrap(), out);
    assert_eq!(container_doc(&out)["container"]["save_count"], 258);
}

#[test]
fn the_state_marker_is_an_enum_and_a_stranger_keeps_its_bytes() {
    let c = blank_container(b"TC1A");
    let mut doc = container_doc(&c);
    doc["container"]["state"] = json!("radio_read");
    assert_eq!(rebuild(&doc, &c)[24], 1);
    doc["container"]["state"] = json!("new_file");
    assert_eq!(rebuild(&doc, &c)[24], 2);
    let mut odd = c.clone();
    odd[24] = 7;
    let n = odd.len() - 2;
    let sum = container_sum(&odd);
    odd[n..].copy_from_slice(&sum.to_le_bytes());
    assert_eq!(KIT.build(&KIT.parse(&odd).unwrap()).unwrap(), odd);
    let found = codes(&odd);
    assert_eq!(found, [("value".to_owned(), Some(24))]);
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
    let shown = import(&bad_layout).unwrap_err().to_string();
    assert!(shown.contains("layout:"), "{shown}");
    // the layout of the document is never quoted
    bad_layout["layout"] = json!("ZQXMARK");
    let e = import(&bad_layout).unwrap_err();
    let (shown, debug) = (e.to_string(), format!("{e:?}"));
    assert!(
        shown.contains("layout:") && shown.contains("tc_image"),
        "{shown}"
    );
    assert!(
        !shown.contains("ZQXMARK") && !debug.contains("ZQXMARK"),
        "{shown}"
    );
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

mod protocol {
    use rigpack_proto::{
        Action, AnswerError, ApprovedImage, Block, BlockHooks, FramingKind, ImagePolicy, ItemHooks,
        Machine, Outcome, ProtoError,
    };

    use super::*;
    use crate::gate::TcGate;
    use crate::proto::{
        checksum, clone_read, clone_write, live_get, live_set, protocol, TcHooks, IDENT_MODEL,
    };

    /// `image` approved against `backup` by the pack's image policy: the only way to a write machine.
    fn approved(backup: &[u8], image: Vec<u8>) -> ApprovedImage {
        ImagePolicy::<TcGate>::load()
            .unwrap()
            .approve(backup, image)
            .unwrap()
    }

    fn block(address: u32, length: usize) -> Block {
        Block { address, length }
    }

    #[test]
    fn the_spec_has_a_protocol_that_covers_layout_a() {
        assert!(toyclone_spec().dictionary("protocol.json").is_ok());
        let plan = protocol().block_plan().unwrap();
        assert_eq!(plan.image_size, size(IMAGE, "a"));
        let covered: usize = plan.read.iter().map(|b| b.length).sum();
        assert_eq!(covered, 1734);
        assert_eq!(plan.read[0].address, 0);
        assert!(plan
            .read
            .windows(2)
            .all(|w| w[1].address as usize == w[0].address as usize + w[0].length));
    }

    #[test]
    fn the_protocol_uses_two_kinds_of_framing() {
        let kinds: Vec<&FramingKind> = ["block_answer", "block_ack", "live_line"]
            .iter()
            .map(|k| &protocol().framing(k).unwrap().kind)
            .collect();
        assert!(matches!(kinds[0], FramingKind::LengthPrefixed { .. }));
        assert!(matches!(kinds[1], FramingKind::FixedSize { size: 6 }));
        assert!(matches!(kinds[2], FramingKind::Terminator { .. }));
    }

    #[test]
    fn the_ident_names_a_model_of_layout_a() {
        let layout = toyclone_spec()
            .format(IMAGE)
            .unwrap()
            .layouts_for_model(IDENT_MODEL)
            .map(|l| l.name.clone())
            .next();
        assert_eq!(layout, Some("a".to_string()));
        assert!(TcHooks
            .check_ident(format!("TCOK {IDENT_MODEL}\r\n").as_bytes())
            .is_ok());
        assert_eq!(
            TcHooks.check_ident(b"TCOK TC1B\r\n"),
            Err(AnswerError::Unexpected)
        );
    }

    #[test]
    fn block_frames_have_address_length_and_checksum() {
        let b = block(0x0100, 3);
        assert_eq!(
            TcHooks.read_request(&b),
            vec![0x52, 1, 0, 0, 3, 0x52 + 1 + 3]
        );
        let w = TcHooks.write_frame(&b, &[7, 8, 9]);
        assert_eq!(&w[..8], &[0x57, 1, 0, 0, 3, 7, 8, 9]);
        assert_eq!(w[8], checksum(&w[..8]));
    }

    #[test]
    fn read_answers_are_checked() {
        let b = block(0, 2);
        let seal = |mut v: Vec<u8>| {
            v.push(checksum(&v));
            v
        };
        let good = seal(vec![0x41, 0, 0, 0, 2, 5, 6]);
        assert_eq!(TcHooks.read_answer(&b, &good), Ok(vec![5, 6]));
        let mut bad = good.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert_eq!(TcHooks.read_answer(&b, &bad), Err(AnswerError::Checksum));
        assert_eq!(
            TcHooks.read_answer(&b, &seal(vec![0x15, 0, 0, 0, 0])),
            Err(AnswerError::Nak)
        );
        assert_eq!(
            TcHooks.read_answer(&b, &seal(vec![0x41, 0, 9, 0, 2, 5, 6])),
            Err(AnswerError::Unexpected)
        );
        assert_eq!(
            TcHooks.read_answer(&b, &seal(vec![0x99, 0, 0, 0, 2, 5, 6])),
            Err(AnswerError::Unexpected)
        );
        assert_eq!(TcHooks.read_answer(&b, &[]), Err(AnswerError::Unexpected));
        assert_eq!(
            TcHooks.read_answer(&b, &[0x41, 0x41]),
            Err(AnswerError::Unexpected)
        );
    }

    #[test]
    fn write_acks_and_the_end_frame_are_checked() {
        let b = block(0x0200, 4);
        let seal = |mut v: Vec<u8>| {
            v.push(checksum(&v));
            v
        };
        assert_eq!(
            TcHooks.check_write_ack(&b, &seal(vec![6, 2, 0, 0, 0])),
            Ok(())
        );
        assert_eq!(
            TcHooks.check_write_ack(&b, &seal(vec![0x15, 2, 0, 0, 0])),
            Err(AnswerError::Nak)
        );
        assert_eq!(
            TcHooks.check_write_ack(&b, &seal(vec![6, 3, 0, 0, 0])),
            Err(AnswerError::Unexpected)
        );
        assert_eq!(
            TcHooks.check_write_ack(&b, &[6, 2, 0, 0, 0, 0]),
            Err(AnswerError::Checksum)
        );
        assert_eq!(
            TcHooks.check_write_ack(&b, &[6]),
            Err(AnswerError::Unexpected)
        );
        assert_eq!(TcHooks.end_frame(), Some(b"TCEND\r\n".to_vec()));
        assert!(TcHooks.check_end(b"TCDONE\r\n").is_ok());
        assert!(TcHooks.check_end(b"no\r\n").is_err());
    }

    #[test]
    fn item_values_are_encoded_and_decoded() {
        let item = |k: &str| protocol().item(k).unwrap().clone();
        assert_eq!(
            TcHooks.encode(&item("volume"), &json!(12)),
            Ok("12".to_string())
        );
        assert_eq!(
            TcHooks.encode(&item("backlight"), &json!("high")),
            Ok("2".to_string())
        );
        assert_eq!(
            TcHooks.encode(&item("backlight"), &json!(1)),
            Ok("1".to_string())
        );
        assert!(TcHooks.encode(&item("backlight"), &json!("dim")).is_err());
        assert!(TcHooks.encode(&item("volume"), &json!(-1)).is_err());
        assert_eq!(TcHooks.decode(&item("volume"), b"12"), Ok(json!(12)));
        assert_eq!(TcHooks.decode(&item("backlight"), b"0"), Ok(json!("off")));
        assert!(TcHooks.decode(&item("backlight"), b"9").is_err());
        assert!(TcHooks.decode(&item("volume"), b"x").is_err());
        assert!(TcHooks.decode(&item("volume"), &[0xff]).is_err());
    }

    #[test]
    fn the_purge_sequence_declares_made_up_purge_values_and_the_others_declare_none() {
        use crate::proto::clone_read_purge;
        use rigpack_proto::{Machine, PurgeDecl, ResetDecl};
        let p = protocol();
        let spec: Value = serde_json::from_str(include_str!("../spec/protocol.json")).unwrap();
        assert_eq!(spec["schema_version"], "1.0.0");
        let want = PurgeDecl {
            after_open: true,
            after_rate_change: false,
            before_send: false,
            window_ms: 20,
            reset: Some(ResetDecl { settle_ms: 40 }),
        };
        let q = p
            .sequence(
                "clone_read_purge",
                rigpack_proto::plan::SequenceKind::BlockClone,
            )
            .unwrap();
        assert_eq!(q.purge, Some(want));
        assert_eq!(clone_read_purge().unwrap().purge(), Some(want));
        assert_eq!(clone_read().unwrap().purge(), None);
        for key in [
            "clone_read",
            "clone_write",
            "probe",
            "clone_read_rate",
            "clone_write_rate",
        ] {
            let q = p
                .sequence(key, rigpack_proto::plan::SequenceKind::BlockClone)
                .unwrap();
            assert_eq!(q.purge, None, "{key}");
        }
        for key in ["live_get", "live_set"] {
            let q = p
                .sequence(key, rigpack_proto::plan::SequenceKind::LiveMemory)
                .unwrap();
            assert_eq!(q.purge, None, "{key}");
        }
    }

    #[test]
    fn the_constructors_refuse_a_wrong_request() {
        assert!(clone_read().is_ok());
        assert!(clone_write(approved(&[0; 1734], vec![0; 1734])).is_ok());
        assert!(matches!(
            live_get(&["volume", "nope"]),
            Err(ProtoError::UnknownItem { key, .. }) if key == "nope"
        ));
        assert!(live_set(&[("nope", json!(1))]).is_err());
        assert!(live_set(&[("volume", json!("x"))]).is_err());
    }

    #[test]
    fn a_write_of_the_wrong_size_fails_before_any_send() {
        // the policy approves an unchanged image of any size; the machine refuses the size before any send
        let mut m = clone_write(approved(&[0; 10], vec![0; 10])).unwrap();
        let a = m.start(0);
        assert_eq!(a.len(), 1);
        assert!(matches!(&a[0], Action::Failed(f) if f.reason.code() == "image-size"));
    }

    #[test]
    fn a_live_get_sends_the_command_of_the_spec() {
        let mut m = live_get(&["volume"]).unwrap();
        let a = m.start(0);
        assert!(a.contains(&Action::Send(b"VOL?\r".to_vec())));
        let a = m.feed(b"VOL=3\r", 1);
        assert_eq!(
            a.last(),
            Some(&Action::Done(Outcome::Values(vec![(
                "volume".into(),
                json!(3)
            )])))
        );
        let mut m = live_set(&[("squelch", json!(4))]).unwrap();
        assert!(m.start(0).contains(&Action::Send(b"SQL 4\r".to_vec())));
        assert_eq!(
            m.feed(b"OK\r", 1).last(),
            Some(&Action::Done(Outcome::Completed))
        );
    }
}

mod gate_rules {
    use rigpack_proto::{
        Action, Block, BlockClone, BlockHooks, Gate, GatePack, GatePath, ImagePolicy, Machine,
        PolicyRefusal, ProtoError, Refusal, Session,
    };
    use serde_json::json;

    use super::blank;
    use crate::gate::{vendor_area, TcGate};
    use crate::proto::{clone_write, live_get, live_set, protocol, TcHooks, IMAGE_LENGTH};

    /// The gate of `path` with the enabled opt-ins, no target and the `image_length` bound of the block plan: the
    /// gate's own constructor with a session the test chooses.
    fn tc_gate(path: GatePath, opt_ins: &[&str]) -> Result<Gate<TcGate>, ProtoError> {
        let size = protocol().block_plan()?.image_size as u64;
        Gate::<TcGate>::new(
            path,
            &Session {
                opt_ins,
                target: None,
                bounds: &[(IMAGE_LENGTH, size)],
            },
        )
    }

    #[test]
    fn the_pack_id_is_the_codec_pack_id() {
        assert_eq!(<TcGate as GatePack>::ID, crate::PACK_ID);
        assert_eq!(<TcGate as GatePack>::ID, "toyclone");
    }

    fn admit(path: GatePath, frame: &[u8]) -> String {
        match tc_gate(path, &[]).unwrap().check(frame) {
            Ok(g) => {
                assert_eq!(g.path(), path);
                g.entry().to_string()
            }
            Err(r) => panic!("{path} {frame:02x?}: {r}"),
        }
    }

    fn refuse(path: GatePath, opt_ins: &[&str], frame: &[u8]) -> Refusal {
        tc_gate(path, opt_ins)
            .unwrap()
            .check(frame)
            .expect_err("refused")
    }

    fn denied(id: &str) -> Refusal {
        Refusal::Denied {
            deny: id.to_string(),
        }
    }

    fn first_send(actions: &[Action]) -> Vec<u8> {
        actions
            .iter()
            .find_map(|a| match a {
                Action::Send(f) => Some(f.clone()),
                _ => None,
            })
            .unwrap()
    }

    #[test]
    fn every_frame_of_the_machines_is_admitted_on_its_path_with_the_expected_entry() {
        let plan = protocol().block_plan().unwrap();
        for path in [GatePath::Read, GatePath::Write] {
            assert_eq!(admit(path, &TcHooks.ident_request()), "rd_ident");
            for b in &plan.read {
                assert_eq!(admit(path, &TcHooks.read_request(b)), "rd_block");
            }
            for key in ["volume", "squelch", "backlight"] {
                let f = first_send(&live_get(&[key]).unwrap().start(0));
                assert_eq!(admit(path, &f), "rd_live_get");
            }
        }
        for b in &plan.write {
            let f = TcHooks.write_frame(b, &vec![0x5a; b.length]);
            assert_eq!(admit(GatePath::Write, &f), "wr_block");
            assert_eq!(
                refuse(GatePath::Read, &[], &f),
                Refusal::NotAdmitted {
                    path: GatePath::Read
                }
            );
        }
        assert_eq!(
            admit(GatePath::Write, &TcHooks.end_frame().unwrap()),
            "wr_end"
        );
        for (key, value, entry) in [
            ("volume", json!(7), "wr_volume"),
            ("squelch", json!(3), "wr_squelch"),
            ("backlight", json!("off"), "wr_backlight"),
            ("backlight", json!("low"), "wr_backlight"),
            ("backlight", json!("high"), "wr_backlight"),
        ] {
            let f = first_send(&live_set(&[(key, value)]).unwrap().start(0));
            assert_eq!(admit(GatePath::Write, &f), entry, "{f:02x?}");
        }
    }

    #[test]
    fn the_rate_change_request_is_admitted_on_the_read_path_and_no_deny_entry_refuses_it() {
        let request = TcHooks.rate_change_request(25000).unwrap();
        assert_eq!(request, b"TCRATE 25000\r\n");
        for path in [GatePath::Read, GatePath::Write] {
            assert_eq!(admit(path, &request), "rd_rate_change");
        }
        let rules: serde_json::Value =
            serde_json::from_str(<TcGate as rigpack_proto::GatePack>::PROTOCOL).unwrap();
        let entry = rules["read_allowlist"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == "rd_rate_change")
            .unwrap();
        assert_eq!(entry["match"]["kind"], "literal");
        // another rate is not admitted on either path
        for path in [GatePath::Read, GatePath::Write] {
            let other = TcHooks.rate_change_request(12500).unwrap();
            assert_eq!(refuse(path, &[], &other), Refusal::NotAdmitted { path });
        }
        // the machines with the rate-change step send exactly the admitted request after the ident
        let mut m = crate::proto::clone_read_rate().unwrap();
        m.start(0);
        let after_ident = m.feed(b"TCOK TC1A\r\n", 1);
        assert_eq!(first_send(&after_ident), request);
        let next = m.feed(crate::proto::RATE_ACK, 2);
        assert!(matches!(&next[0], Action::Configure(t) if t.rate == 25000));
    }

    #[test]
    fn set_forms_outside_the_write_set_and_other_frames_are_refused() {
        for path in [GatePath::Read, GatePath::Write] {
            // an unknown key, a backlight code outside the enum (the refinement), a value out of range
            for f in [
                &b"LCK 1\r"[..],
                b"BL 3\r",
                b"BL 9\r",
                b"VOL 32\r",
                b"SQL 10\r",
            ] {
                assert_eq!(refuse(path, &[], f), denied("dn_unlisted_set"), "{f:02x?}");
            }
            for f in [
                &b"TC!\r\n"[..],
                b"VOL?",
                b"XYZ?\r",
                b"",
                &[0x52, 0, 0, 0, 1, 0x54],
            ] {
                assert_eq!(
                    refuse(path, &[], f),
                    Refusal::NotAdmitted { path },
                    "{f:02x?}"
                );
            }
        }
        // the set forms of the write set are not on the read path either
        assert_eq!(
            refuse(GatePath::Read, &[], b"VOL 7\r"),
            denied("dn_unlisted_set")
        );
        assert_eq!(
            refuse(GatePath::Read, &[], b"TCEND\r\n"),
            Refusal::NotAdmitted {
                path: GatePath::Read
            }
        );
        // a block write that ends past the image
        let past = TcHooks.write_frame(
            &Block {
                address: 1730,
                length: 8,
            },
            &[0; 8],
        );
        assert_eq!(
            refuse(GatePath::Write, &[], &past),
            Refusal::NotAdmitted {
                path: GatePath::Write
            }
        );
    }

    #[test]
    fn a_session_bound_and_a_target_only_narrow() {
        let f = TcHooks.write_frame(
            &Block {
                address: 1000,
                length: 100,
            },
            &[0; 100],
        );
        let with = |bound: u64, target: Option<&str>| {
            Gate::<TcGate>::new(
                GatePath::Write,
                &Session {
                    opt_ins: &[],
                    target,
                    bounds: &[(IMAGE_LENGTH, bound)],
                },
            )
            .unwrap()
            .check(&f)
        };
        assert_eq!(with(1734, None).unwrap().entry(), "wr_block");
        assert_eq!(with(1734, Some("TC1A")).unwrap().entry(), "wr_block");
        assert_eq!(
            with(1024, None).unwrap_err(),
            Refusal::BoundExceeded {
                entry: "wr_block".into(),
                bound: IMAGE_LENGTH.into()
            }
        );
        assert_eq!(
            with(1734, Some("TC1B")).unwrap_err(),
            Refusal::NotAdmitted {
                path: GatePath::Write
            }
        );
        let unbounded = Gate::<TcGate>::new(GatePath::Read, &Session::default()).unwrap();
        assert_eq!(
            unbounded.check(&TcHooks.read_request(&Block {
                address: 0,
                length: 16
            })),
            Err(Refusal::BoundExceeded {
                entry: "rd_block".into(),
                bound: IMAGE_LENGTH.into()
            })
        );
    }

    #[test]
    fn the_diagnostic_read_needs_its_opt_in_and_never_opens_on_the_write_path() {
        let diag = b"TCDIAG?\r\n";
        let disabled = Refusal::OptInDisabled {
            entry: "rd_diagnostics".into(),
            opt_in: "tc_diagnostics".into(),
        };
        assert_eq!(refuse(GatePath::Read, &[], diag), disabled);
        let g = tc_gate(GatePath::Read, &["tc_diagnostics"]).unwrap();
        assert_eq!(g.check(diag).unwrap().entry(), "rd_diagnostics");
        assert_eq!(refuse(GatePath::Write, &["tc_diagnostics"], diag), disabled);
        assert!(matches!(
            tc_gate(GatePath::Read, &["tc_everything"]),
            Err(ProtoError::Rules { id, .. }) if id == "tc_everything"
        ));
    }

    #[test]
    fn the_deny_entry_refuses_its_frames_except_through_the_excepted_entries() {
        assert_eq!(admit(GatePath::Write, b"VOL 7\r"), "wr_volume");
        assert_eq!(admit(GatePath::Write, b"SQL 9\r"), "wr_squelch");
        assert_eq!(
            refuse(GatePath::Write, &[], b"VOL 40\r"),
            denied("dn_unlisted_set")
        );
        assert_eq!(
            refuse(GatePath::Write, &[], b"ZZ 1\r"),
            denied("dn_unlisted_set")
        );
    }

    #[test]
    fn the_backlight_refinement_admits_exactly_the_enum_codes() {
        for code in 0..=9u8 {
            let f = format!("BL {code}\r");
            let got = tc_gate(GatePath::Write, &[]).unwrap().check(f.as_bytes());
            let is_code = crate::toyclone_spec()
                .enum_name("tc.backlight", i64::from(code))
                .is_some();
            assert_eq!(got.is_ok(), is_code, "{f}");
            assert_eq!(is_code, code <= 2);
        }
    }

    #[test]
    fn the_vendor_resolver_follows_the_backup_layout() {
        let a = blank(b"TC1A");
        assert_eq!(vendor_area(&a), vec![1722..1734]);
        let mut b = a.clone();
        b[4..8].copy_from_slice(b"TC1B");
        assert_eq!(vendor_area(&b), vec![3322..3334]);
        assert_eq!(vendor_area(&[0; 40]), vec![0..40]);
    }

    /// The write machine of `image`: approved by the pack's image policy first, so a refused image has no machine.
    fn write_of(backup: &[u8], image: Vec<u8>) -> Result<BlockClone<TcHooks>, ProtoError> {
        let approved = ImagePolicy::<TcGate>::load()?.approve(backup, image)?;
        clone_write(approved)
    }

    fn changed(backup: &[u8], at: usize) -> Result<(), ProtoError> {
        let mut image = backup.to_vec();
        image[at] ^= 0xff;
        write_of(backup, image).map(|_| ())
    }

    fn refused_at(r: Result<(), ProtoError>) -> (usize, String) {
        match r {
            Err(ProtoError::Policy(PolicyRefusal::Changed { offset, region })) => (offset, region),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn image_changes_outside_the_writable_ranges_are_refused_before_any_frame() {
        let backup = blank(b"TC1A");
        assert!(changed(&backup, 98).is_ok());
        assert!(changed(&backup, 1700).is_ok());
        assert_eq!(refused_at(changed(&backup, 5)), (5, "header".to_string()));
        assert_eq!(
            refused_at(changed(&backup, 30)),
            (30, rigpack_proto::write_policy::OUTSIDE.to_string())
        );
        assert_eq!(
            refused_at(changed(&backup, 1725)),
            (1725, "vendor_area".to_string())
        );
        // a backup whose model code names layout b: its vendor bytes leave the 1734-byte image
        let mut b = backup.clone();
        b[4..8].copy_from_slice(b"TC1B");
        assert!(matches!(
            changed(&b, 200),
            Err(ProtoError::Policy(PolicyRefusal::Resolver { part, .. })) if part == "vendor_area"
        ));
        assert!(matches!(
            write_of(&backup, vec![0; 10]),
            Err(ProtoError::Policy(PolicyRefusal::Size {
                backup: 1734,
                image: 10
            }))
        ));
        // the rate-change write takes the same approved image: a refused image has no machine of either sequence
        let mut image = backup.clone();
        image[5] ^= 1;
        assert!(ImagePolicy::<TcGate>::load()
            .unwrap()
            .approve(&backup, image)
            .is_err());
        let unchanged = ImagePolicy::<TcGate>::load()
            .unwrap()
            .approve(&backup, backup.clone())
            .unwrap();
        assert!(crate::proto::clone_write_rate(unchanged).is_ok());
    }

    /// A link to the sans-IO fake radio: what the session sends is answered at once, nothing else arrives. It keeps
    /// the path and the entry of every frame it was handed.
    struct RadioLink<'a> {
        radio: &'a mut crate::fake_radio::FakeRadio,
        now: rigpack_proto::Millis,
        pending: Option<Vec<u8>>,
        seen: Vec<(GatePath, String)>,
    }

    impl rigpack_io::SessionLink for RadioLink<'_> {
        fn send(&mut self, frame: rigpack_proto::GatedFrame) -> Result<(), rigpack_io::IoError> {
            self.seen.push((frame.path(), frame.entry().to_string()));
            self.pending = self.radio.answer(frame.bytes());
            Ok(())
        }
        fn recv(
            &mut self,
            deadline: rigpack_proto::Millis,
        ) -> Result<Vec<u8>, rigpack_io::IoError> {
            match self.pending.take() {
                Some(answer) => {
                    self.now += 1;
                    Ok(answer)
                }
                None if self.radio.connected() => {
                    self.now = self.now.max(deadline);
                    Err(rigpack_io::IoError::Timeout)
                }
                None => Err(rigpack_io::IoError::Disconnected),
            }
        }
        fn now(&self) -> rigpack_proto::Millis {
            self.now
        }
        fn apply(&mut self, _control: rigpack_io::Control) -> Result<(), rigpack_io::IoError> {
            Ok(())
        }
    }

    fn link(radio: &mut crate::fake_radio::FakeRadio) -> RadioLink<'_> {
        RadioLink {
            radio,
            now: 0,
            pending: None,
            seen: Vec::new(),
        }
    }

    struct NoWait;

    impl rigpack_io::Clock for NoWait {
        fn sleep(&mut self, _ms: rigpack_proto::Millis) {}
    }

    /// The machines of the pack run through the kit's one session loop: every frame the link sees is a gated frame of
    /// the session's path, and a frame the path does not admit ends the session with nothing of its batch sent.
    #[test]
    fn the_machines_send_only_admitted_frames_through_the_session_loop() {
        use rigpack_io::{run_session, save_backup, SessionPath};
        use rigpack_proto::{DriverPack, Outcome};

        let backup = blank(b"TC1A");
        let identity = TcGate::identity(&backup).unwrap();
        let mut radio = crate::fake_radio::FakeRadio::new(backup.clone());

        // a read on the read path
        let mut l = link(&mut radio);
        let mut m = TcGate::read_machine(&identity).unwrap();
        let end = run_session::<TcGate>(
            "read",
            SessionPath::Read,
            &identity,
            &mut *m,
            &mut l,
            &mut NoWait,
        )
        .unwrap();
        assert_eq!(end.outcome, Ok(Outcome::Image(backup.clone())));
        assert_eq!(end.frames, l.seen.len());
        assert!(l.seen.iter().all(|(p, _)| *p == GatePath::Read));
        assert_eq!(l.seen[0].1, "rd_ident");
        assert!(l.seen[1..].iter().all(|(_, e)| e == "rd_block"));

        // a write on the write path, after the kit saved the backup
        let dir = std::env::temp_dir().join(format!(
            "rigpack-toyclone-session-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let saved = save_backup::<TcGate>(&dir, &identity, &backup).unwrap();
        let mut image = backup.clone();
        image[200] = 0x42;
        let approved = ImagePolicy::<TcGate>::load()
            .unwrap()
            .approve(&backup, image.clone())
            .unwrap();
        let mut l = link(&mut radio);
        let mut w = TcGate::write_machine(&identity, approved).unwrap();
        let end = run_session::<TcGate>(
            "write",
            SessionPath::Write(&saved),
            &identity,
            &mut *w,
            &mut l,
            &mut NoWait,
        )
        .unwrap();
        assert_eq!(end.outcome, Ok(Outcome::Completed));
        assert_eq!(end.frames, l.seen.len());
        assert!(l.seen.iter().all(|(p, _)| *p == GatePath::Write));
        assert!(l.seen.iter().any(|(_, e)| e == "wr_block"));
        assert_eq!(l.seen.last().unwrap().1, "wr_end");
        assert_eq!(radio.image(), image.as_slice());
        std::fs::remove_dir_all(&dir).unwrap();

        // a set machine on the read path: the refusal ends the session, and the link saw nothing
        let mut l = link(&mut radio);
        let mut s = live_set(&[("volume", json!(7))]).unwrap();
        let e = run_session::<TcGate>(
            "set",
            SessionPath::Read,
            &identity,
            &mut s,
            &mut l,
            &mut NoWait,
        )
        .unwrap_err();
        assert_eq!(e.code(), "gate-refused");
        assert!(matches!(
            e,
            rigpack_io::DriverError::GateRefused { refusal, .. } if refusal == denied("dn_unlisted_set")
        ));
        assert!(l.seen.is_empty());
    }
}

mod driver_pack {
    //! The pack as a driver pack (ADR 0014) and the fake radio, driven here without a transport.

    use rigpack_codec::volatile_spans;
    use rigpack_proto::{
        Action, DriverPack, Gate, GatePath, Identity, ImagePolicy, Machine, Outcome, Reason,
        Refusal, Session,
    };
    use serde_json::json;

    use super::blank;
    use crate::driver::{identity, regions_of_model};
    use crate::fake_radio::{DropAt, FakeRadio};
    use crate::gate::TcGate;
    use crate::proto::IMAGE_LENGTH;

    /// Run `m` against `radio` directly: every frame goes to the radio, every answer back. The end action.
    fn run(m: &mut dyn Machine, radio: &mut FakeRadio) -> (Action, Option<Vec<u8>>) {
        let mut actions = m.start(0);
        let mut saved = None;
        loop {
            let mut next = Vec::new();
            for a in actions {
                match a {
                    Action::Send(f) => {
                        next = match radio.answer(&f) {
                            Some(answer) => m.feed(&answer, 1),
                            None if radio.connected() => m.tick(u64::MAX),
                            None => m.disconnected(),
                        }
                    }
                    Action::SaveBackup(b) => saved = Some(b),
                    end @ (Action::Done(_) | Action::Failed(_)) => return (end, saved),
                    _ => {}
                }
            }
            actions = next;
        }
    }

    fn id(image: &[u8]) -> Identity {
        TcGate::identity(image).unwrap()
    }

    fn read(radio: &mut FakeRadio) -> Vec<u8> {
        let mut m = TcGate::read_machine(&id(radio.image())).unwrap();
        match run(&mut *m, radio).0 {
            Action::Done(Outcome::Image(b)) => b,
            other => panic!("{other:?}"),
        }
    }

    fn write<P: DriverPack>(radio: &mut FakeRadio, image: Vec<u8>) -> (Action, Option<Vec<u8>>) {
        let backup = radio.image().to_vec();
        let approved = ImagePolicy::<P>::load()
            .unwrap()
            .approve(&backup, image)
            .unwrap();
        let mut m = P::write_machine(&id(&backup), approved).unwrap();
        run(&mut *m, radio)
    }

    fn edited(base: &[u8]) -> Vec<u8> {
        let mut v = base.to_vec();
        v[200] = 0x42;
        v
    }

    #[test]
    fn the_fake_radio_sends_stray_bytes_on_open_only_when_told_to() {
        let mut plain = FakeRadio::new(super::blank(b"TC1A"));
        assert!(plain.open_bytes().is_empty());
        let mut noisy = FakeRadio::new(super::blank(b"TC1A")).with_stray_bytes(&[0xde, 0xad]);
        assert_eq!(noisy.open_bytes(), vec![0xde, 0xad]);
        assert!(noisy.open_bytes().is_empty(), "once per open");
        assert!(noisy.reopen());
        assert_eq!(noisy.open_bytes(), vec![0xde, 0xad], "again after a reopen");
        let mut none = FakeRadio::new(super::blank(b"TC1A")).with_stray_bytes(&[]);
        assert!(none.open_bytes().is_empty());
        // the stray bytes do not change any answer
        let mut a = FakeRadio::new(super::blank(b"TC1A")).with_stray_bytes(&[1]);
        let mut b = FakeRadio::new(super::blank(b"TC1A"));
        assert_eq!(a.answer(b"TC?\r\n"), b.answer(b"TC?\r\n"));
    }

    #[test]
    fn the_identity_is_model_firmware_and_layout_size() {
        let want = [
            (b"TC1A", 1734),
            (b"TC1B", 3334),
            (b"TC1C", 3334),
            (b"TC1D", 1734),
        ];
        for (model, size) in want {
            let i = identity(&blank(model)).unwrap();
            assert_eq!(i.model.as_bytes(), model);
            assert_eq!(i.firmware, "1.00");
            assert_eq!(i.size, size);
            assert_eq!(TcGate::identity(&blank(model)), Some(i));
        }
        // an unknown model code, no magic, a cut header
        assert_eq!(identity(&blank(b"TC9Z")), None);
        let mut no_magic = blank(b"TC1A");
        no_magic[0] = b'X';
        assert_eq!(identity(&no_magic), None);
        assert_eq!(identity(&blank(b"TC1A")[..12]), None);
    }

    #[test]
    fn the_expected_identity_of_a_model_code_has_its_layout_size_and_no_firmware() {
        for (model, size) in [("TC1A", 1734), ("TC1B", 3334)] {
            let i = crate::driver::expected_identity(model).unwrap();
            assert_eq!((i.model.as_str(), i.size), (model, size));
            assert_eq!(i.firmware, "");
        }
        assert_eq!(crate::driver::expected_identity("TC9Z"), None);
    }

    #[test]
    fn the_regions_of_layout_a_hold_the_volatile_range_of_the_spare_region() {
        let a = TcGate::regions(&id(&blank(b"TC1A")));
        assert!(a.windows(2).all(|w| w[0].offset < w[1].offset));
        let spans = volatile_spans(a);
        assert_eq!(spans.len(), 1);
        assert_eq!(
            (spans[0].region.as_str(), spans[0].offset, spans[0].size),
            ("tc_image.spare", 1718, 4)
        );
        let spare = a.iter().find(|r| r.key == "tc_image.spare").unwrap();
        assert!(
            spare.offset <= spans[0].offset && spans[0].offset + 4 <= spare.offset + spare.size
        );
        let b = TcGate::regions(&id(&blank(b"TC1B")));
        assert!(b.iter().any(|r| r.key == "tc_image.channels_b"));
        assert!(volatile_spans(b).is_empty());
        assert!(regions_of_model("TC9Z").is_empty());
    }

    #[test]
    fn the_session_targets_the_model_and_bounds_the_image() {
        let i = id(&blank(b"TC1A"));
        let s = TcGate::session(&i);
        assert_eq!(s.target, Some("TC1A"));
        assert!(s.opt_ins.is_empty());
        assert_eq!(s.bounds, &[(IMAGE_LENGTH, 1734)]);
        // the session's gate admits the block at 512; a session with a lower bound refuses it
        let block = [0x52, 0x02, 0x00, 0x01, 0x00, 0x55];
        let gate = Gate::<TcGate>::new(GatePath::Read, &s).unwrap();
        assert_eq!(gate.check(&block).unwrap().entry(), "rd_block");
        let bounds = [(IMAGE_LENGTH, 512)];
        let narrow = Session {
            bounds: &bounds,
            ..TcGate::session(&i)
        };
        let gate = Gate::<TcGate>::new(GatePath::Read, &narrow).unwrap();
        assert!(matches!(
            gate.check(&block),
            Err(Refusal::BoundExceeded { .. })
        ));
    }

    #[test]
    fn the_machines_of_the_pack_read_and_write_the_fake_radio() {
        let base = blank(b"TC1A");
        let mut radio = FakeRadio::new(base.clone());
        assert_eq!(read(&mut radio), base);
        let (end, saved) = write::<TcGate>(&mut radio, edited(&base));
        assert_eq!(end, Action::Done(Outcome::Completed));
        assert_eq!(saved.as_deref(), Some(&base[..]));
        assert_eq!(radio.image(), edited(&base));
    }

    #[test]
    fn the_write_machine_of_the_pack_times_out_and_fails_on_a_disconnect() {
        let base = blank(b"TC1A");
        let i = id(&base);
        let approve = || {
            ImagePolicy::<TcGate>::load()
                .unwrap()
                .approve(&base, base.clone())
                .unwrap()
        };
        let mut w = TcGate::write_machine(&i, approve()).unwrap();
        w.start(0);
        assert!(matches!(&w.tick(10_000)[..], [Action::Failed(f)] if f.reason == Reason::Timeout));
        let mut w = TcGate::write_machine(&i, approve()).unwrap();
        w.start(0);
        assert!(w.feed(b"x", 1).is_empty());
        assert!(
            matches!(&w.disconnected()[..], [Action::Failed(f)] if f.reason == Reason::Disconnected)
        );
    }

    #[test]
    fn model_and_firmware_injections_change_the_header() {
        let radio = FakeRadio::new(blank(b"TC1A"))
            .with_model("TC1B")
            .with_firmware("2.5");
        let i = identity(radio.image()).unwrap();
        assert_eq!((i.model.as_str(), i.firmware.as_str()), ("TC1B", "2.5"));
        assert_eq!(&radio.image()[8..16], b"2.5     ");
    }

    #[test]
    fn with_bytes_changes_a_range_and_leaves_a_range_outside_the_image_alone() {
        let radio = FakeRadio::new(blank(b"TC1A")).with_bytes(300, &[1, 2, 3, 4]);
        assert_eq!(&radio.image()[300..304], &[1, 2, 3, 4]);
        let size = radio.image().len();
        let same = radio.image().to_vec();
        let radio = radio.with_bytes(size - 1, &[9, 9]);
        assert_eq!(radio.image(), &same[..]);
    }

    #[test]
    fn toyclone_declares_a_partial_write_and_the_machine_sends_only_the_changed_block() {
        assert!(crate::proto::protocol().block_plan().unwrap().partial_write);
        let base = blank(b"TC1A");
        let backup = base.clone();
        let image = edited(&base);
        let approved = |image: Vec<u8>| {
            ImagePolicy::<TcGate>::load()
                .unwrap()
                .approve(&backup, image)
                .unwrap()
        };
        let sent = |m: &mut dyn Machine| {
            let mut radio = FakeRadio::new(base.clone());
            let mut writes = 0;
            let mut actions = m.start(0);
            let mut now = 0;
            while let Some(Action::Send(f)) = actions
                .iter()
                .rev()
                .find(|x| matches!(x, Action::Send(_)))
                .cloned()
            {
                writes += usize::from(f[0] == 0x57);
                now += 1;
                let reply = radio.answer(&f).unwrap_or_default();
                actions = m.feed(&reply, now);
            }
            writes
        };
        let mut partial = crate::proto::clone_write(approved(image.clone())).unwrap();
        assert_eq!(sent(&mut partial), 1);
        let mut all = crate::proto::clone_write(approved(image).all_blocks()).unwrap();
        assert_eq!(sent(&mut all), 7);
    }

    #[test]
    fn a_byte_corrupted_after_a_write_shows_in_the_next_read() {
        let base = blank(b"TC1A");
        let mut radio = FakeRadio::new(base.clone()).corrupt_after_write(300);
        write::<TcGate>(&mut radio, edited(&base));
        let got = read(&mut radio);
        let want = edited(&base);
        let diff: Vec<usize> = (0..got.len()).filter(|&i| got[i] != want[i]).collect();
        assert_eq!(diff, [300]);
        assert_eq!(got[300], !want[300]);
    }

    #[test]
    fn a_volatile_byte_changes_after_a_write() {
        let base = blank(b"TC1A");
        let mut radio = FakeRadio::new(base.clone()).alter_volatile_after_write();
        let at = radio.volatile_offset().unwrap();
        assert_eq!(at, 1718);
        write::<TcGate>(&mut radio, edited(&base));
        let got = read(&mut radio);
        assert_eq!(got[at], base[at].wrapping_add(1));
        // layout b has no volatile range: nothing changes
        let b = blank(b"TC1B");
        assert_eq!(FakeRadio::new(b.clone()).volatile_offset(), None);
        let mut radio = FakeRadio::new(b.clone()).alter_volatile_after_write();
        assert!(radio.answer(b"TCEND\r\n").is_some());
        assert_eq!(radio.image(), b);
    }

    #[test]
    fn a_drop_during_the_write_returns_after_the_given_reopen_attempts() {
        let base = blank(b"TC1A");
        let mut radio = FakeRadio::new(base.clone()).drop_at(DropAt::WriteFrame(2), Some(2));
        // the plan writes only the changed blocks: change two, so that the second write finds the radio gone
        let mut image = edited(&base);
        image[300] = 0x43;
        let (end, _) = write::<TcGate>(&mut radio, image);
        assert!(
            matches!(end, Action::Failed(f) if f.reason == Reason::Disconnected && f.address == Some(256))
        );
        assert!(!radio.connected());
        // only the first block was written; nothing is answered while it is gone
        assert_eq!(radio.image()[..256], edited(&base)[..256]);
        assert!(radio.answer(b"TC?\r\n").is_none());
        assert!(!radio.reopen());
        assert_eq!(radio.attempts(), 1);
        assert!(radio.reopen());
        assert!(radio.connected() && radio.reopen());
        assert_eq!(radio.attempts(), 2);
    }

    #[test]
    fn a_drop_after_the_write_can_be_for_good() {
        let base = blank(b"TC1A");
        let mut radio = FakeRadio::new(base.clone()).drop_at(DropAt::AfterWrite, None);
        let (end, _) = write::<TcGate>(&mut radio, edited(&base));
        assert_eq!(end, Action::Done(Outcome::Completed));
        assert!(!radio.connected());
        assert!((0..20).all(|_| !radio.reopen()));
        assert_eq!(radio.attempts(), 20);
        assert_eq!(radio.image(), edited(&base));
    }

    #[test]
    fn a_byte_changed_between_two_reads_is_seen_by_the_write_machine() {
        let base = blank(b"TC1A");
        let mut radio = FakeRadio::new(base.clone()).change_before_ident(2, 300, 0x77);
        assert_eq!(read(&mut radio), base);
        let backup = base.clone();
        let approved = ImagePolicy::<TcGate>::load()
            .unwrap()
            .approve(&backup, edited(&base))
            .unwrap();
        let mut m = TcGate::write_machine(&id(&backup), approved).unwrap();
        let (end, saved) = run(&mut *m, &mut radio);
        assert!(
            matches!(end, Action::Failed(f) if f.reason == Reason::UnexpectedAnswer && f.address == Some(256))
        );
        assert!(saved.is_none());
    }

    #[test]
    fn frames_the_radio_does_not_know_are_not_answered() {
        let mut radio = FakeRadio::new(blank(b"TC1A"));
        for f in [
            &b"VOL x\r"[..],
            &[0x52, 0x00][..],
            &[0x52, 0x00, 0x00, 0x01, 0x00, 0x00][..],
            &[0x52, 0x10, 0x00, 0x01, 0x00, 0x63][..],
            &[0x57, 0x00, 0x00, 0x00, 0x02, 0x01][..],
            &[0x57, 0x00, 0x00, 0x00, 0x01, 0x01, 0x00][..],
        ] {
            assert_eq!(radio.answer(f), None, "{f:02x?}");
        }
        assert_eq!(radio.answer(b"TC?\r\n").unwrap(), b"TCOK TC1A\r\n");
        assert_eq!(radio.answer(b"TCEND\r\n").unwrap(), b"TCDONE\r\n");
        // an undeclared rate is not answered; without the line-rate opt-in the declared one is acknowledged
        assert_eq!(radio.answer(b"TCRATE 50000\r\n"), None);
        assert_eq!(radio.answer(b"TCRATE 25000\r\n").unwrap(), b"TCRATE OK\r\n");
        assert_eq!(radio.line_rate(), None);
    }

    // ---------------------------------------------------------------- line rate (schema 0.3.2)

    #[test]
    fn a_radio_with_a_line_rate_is_silent_at_any_other_rate() {
        let mut radio = FakeRadio::new(blank(b"TC1A")).with_line_rate(19200);
        assert_eq!(radio.line_rate(), Some(19200));
        assert_eq!(radio.answer(b"TC?\r\n"), None, "no line set yet");
        radio.set_line_rate(25000);
        assert_eq!(radio.answer(b"TC?\r\n"), None);
        radio.set_line_rate(19200);
        assert_eq!(radio.answer(b"TC?\r\n").unwrap(), b"TCOK TC1A\r\n");
    }

    #[test]
    fn the_radio_switches_on_the_declared_request_and_a_reopen_puts_it_back() {
        let mut radio = FakeRadio::new(blank(b"TC1A")).with_line_rate(19200);
        assert!(radio.reopen());
        radio.set_line_rate(19200);
        // acknowledged at the old rate, then the radio listens at the declared rate only
        assert_eq!(radio.answer(b"TCRATE 25000\r\n").unwrap(), b"TCRATE OK\r\n");
        assert_eq!(radio.line_rate(), Some(25000));
        assert_eq!(radio.answer(b"TC?\r\n"), None);
        radio.set_line_rate(25000);
        assert!(radio.answer(b"TC?\r\n").is_some());
        assert!(radio.reopen());
        assert_eq!(radio.line_rate(), Some(19200));
        radio.set_line_rate(25000);
        assert_eq!(radio.answer(b"TC?\r\n"), None);
    }

    #[test]
    fn the_rate_change_injections_keep_the_rate_or_drop_the_radio() {
        let mut radio = FakeRadio::new(blank(b"TC1A"))
            .with_line_rate(19200)
            .ack_without_switch();
        radio.set_line_rate(19200);
        assert!(radio.answer(b"TCRATE 25000\r\n").is_some());
        assert_eq!(radio.line_rate(), Some(19200));
        let mut radio = FakeRadio::new(blank(b"TC1A"))
            .with_line_rate(19200)
            .drop_at(DropAt::RateChange(2), None);
        radio.set_line_rate(19200);
        assert!(radio.answer(b"TCRATE 25000\r\n").is_some());
        assert!(
            radio.connected(),
            "only the second rate change drops the radio"
        );
        assert!(radio.reopen());
        radio.set_line_rate(19200);
        assert_eq!(radio.answer(b"TCRATE 25000\r\n").unwrap(), b"TCRATE OK\r\n");
        assert!(!radio.connected());
        assert!(!radio.reopen());
    }

    #[test]
    fn a_rate_change_read_needs_the_new_line_and_the_probe_answers() {
        let base = blank(b"TC1A");
        let mut radio = FakeRadio::new(base.clone()).with_line_rate(19200);
        radio.set_line_rate(19200);
        let mut m = crate::proto::clone_read_rate().unwrap();
        // the run loop of this module applies no line setting: the radio is silent after it switched
        let (end, _) = run(&mut m, &mut radio);
        assert!(
            matches!(&end, Action::Failed(f) if f.reason == Reason::Timeout && f.step == "read_block"),
            "{end:?}"
        );
        assert_eq!(radio.line_rate(), Some(25000));
        let mut probe = TcGate::probe_machine().unwrap();
        let mut radio = FakeRadio::new(base);
        assert_eq!(
            run(&mut *probe, &mut radio).0,
            Action::Done(Outcome::Completed)
        );
    }

    #[test]
    fn the_identify_machine_sends_only_the_ident_and_ends_with_the_identity_of_its_model() {
        let mut radio = FakeRadio::new(blank(b"TC1A"));
        let mut m = TcGate::identify_machine().unwrap();
        let (end, saved) = run(&mut *m, &mut radio);
        let want = crate::driver::expected_identity("TC1A").unwrap();
        assert_eq!((want.model.as_str(), want.firmware.as_str()), ("TC1A", ""));
        assert_eq!(end, Action::Done(Outcome::Identity(want)));
        assert_eq!(saved, None);
        // another answer to the ident ends the machine at the ident step
        let mut m = TcGate::identify_machine().unwrap();
        assert!(matches!(
            m.start(0)[..],
            [Action::Configure(_), Action::Send(_), Action::Wait(_)]
        ));
        let actions = m.feed(b"TCOK TC1B\r\n", 1);
        assert!(
            matches!(&actions[..], [Action::Failed(f)] if f.step == "ident" && f.reason == Reason::UnexpectedAnswer),
            "{actions:?}"
        );
        assert!(m.disconnected().is_empty());
        assert!(m.tick(9).is_empty());
    }

    #[test]
    fn the_identify_machine_forwards_a_timeout_and_a_disconnect() {
        let mut m = TcGate::identify_machine().unwrap();
        m.start(0);
        let actions = m.tick(10_000);
        assert!(matches!(&actions[..], [Action::Failed(f)] if f.reason == Reason::Timeout));
        let mut m = TcGate::identify_machine().unwrap();
        m.start(0);
        let actions = m.disconnected();
        assert!(matches!(&actions[..], [Action::Failed(f)] if f.reason == Reason::Disconnected));
    }

    fn live_id() -> Identity {
        id(&blank(b"TC1A"))
    }

    fn get(radio: &mut FakeRadio, keys: &[&str]) -> Action {
        let mut m = TcGate::live_get_machine(&live_id(), keys).unwrap();
        run(&mut *m, radio).0
    }

    fn set(radio: &mut FakeRadio, pairs: &[(&str, serde_json::Value)]) -> Action {
        let mut m = TcGate::live_set_machine(&live_id(), pairs).unwrap();
        run(&mut *m, radio).0
    }

    #[test]
    fn the_live_factories_build_the_sequences_and_refuse_a_wrong_request() {
        assert!(TcGate::live_get_machine(&live_id(), &["volume"]).is_ok());
        assert!(TcGate::live_get_machine(&live_id(), &["nope"]).is_err());
        assert!(TcGate::live_set_machine(&live_id(), &[("volume", json!(7))]).is_ok());
        assert!(TcGate::live_set_machine(&live_id(), &[("nope", json!(7))]).is_err());
        assert!(TcGate::live_set_machine(&live_id(), &[("volume", json!("x"))]).is_err());
    }

    #[test]
    fn the_fake_answers_a_get_and_applies_a_set_of_each_item() {
        let mut radio = FakeRadio::new(blank(b"TC1A"));
        assert_eq!(
            get(&mut radio, &["backlight", "volume", "squelch"]),
            Action::Done(Outcome::Values(vec![
                ("backlight".into(), json!("low")),
                ("volume".into(), json!(5)),
                ("squelch".into(), json!(2)),
            ]))
        );
        let pairs = [
            ("volume", json!(7)),
            ("squelch", json!(3)),
            ("backlight", json!("off")),
        ];
        assert_eq!(set(&mut radio, &pairs), Action::Done(Outcome::Completed));
        assert_eq!(radio.live_value("volume"), Some("7"));
        assert_eq!(radio.live_value("squelch"), Some("3"));
        assert_eq!(radio.live_value("backlight"), Some("0"));
        assert_eq!(radio.live_value("nope"), None);
        let mut radio = radio.with_live_value("volume", "9");
        assert_eq!(
            get(&mut radio, &["volume"]),
            Action::Done(Outcome::Values(vec![("volume".into(), json!(9))]))
        );
    }

    #[test]
    fn the_fake_does_not_answer_a_live_frame_it_does_not_know() {
        let mut radio = FakeRadio::new(blank(b"TC1A"));
        assert_eq!(radio.answer(b"VOL x\r"), None);
        assert_eq!(radio.answer(b"NOPE?\r"), None);
    }

    #[test]
    fn a_set_acknowledged_without_apply_keeps_the_old_value() {
        let mut radio = FakeRadio::new(blank(b"TC1A")).ack_set_without_apply("squelch");
        assert_eq!(
            set(&mut radio, &[("squelch", json!(3))]),
            Action::Done(Outcome::Completed)
        );
        assert_eq!(radio.live_value("squelch"), Some("2"));
    }

    #[test]
    fn a_nak_on_a_get_or_a_set_fails_the_machine_naming_the_item() {
        let mut radio = FakeRadio::new(blank(b"TC1A")).nak_get("volume");
        let end = get(&mut radio, &["volume"]);
        assert!(
            matches!(&end, Action::Failed(f) if f.reason == Reason::Nak && f.key.as_deref() == Some("volume")),
            "{end:?}"
        );
        let mut radio = FakeRadio::new(blank(b"TC1A")).nak_set("volume");
        let end = set(&mut radio, &[("volume", json!(7))]);
        assert!(
            matches!(&end, Action::Failed(f) if f.reason == Reason::Nak && f.key.as_deref() == Some("volume")),
            "{end:?}"
        );
        assert_eq!(radio.live_value("volume"), Some("5"));
    }

    #[test]
    fn a_drop_at_the_nth_live_set_frame_ends_the_set_there() {
        let mut radio = FakeRadio::new(blank(b"TC1A")).drop_at(DropAt::LiveSet(2), None);
        let end = set(
            &mut radio,
            &[
                ("volume", json!(7)),
                ("squelch", json!(3)),
                ("backlight", json!(1)),
            ],
        );
        assert!(matches!(end, Action::Failed(_)), "{end:?}");
        assert!(!radio.connected());
        assert_eq!(radio.live_value("volume"), Some("7"));
        assert_eq!(radio.live_value("squelch"), Some("2"));
    }
}

// ------------------------------------------------------------------------------------ F18, F19: defaults, templates

mod build_and_convert {
    use serde_json::json;

    use rigpack_codec::defaults::Params;
    use rigpack_codec::{ConvertBase, Kit};
    use rigpack_pack_toypacket::TOYPACKET;

    use crate::{CONTAINER, IMAGE, TOYCLONE};

    static KIT: Kit = Kit::new(&[&TOYCLONE, &TOYPACKET]);

    fn model(m: &str) -> Params {
        Params::from([("model".to_owned(), json!(m))])
    }

    #[test]
    fn the_kit_of_both_synthetic_packs_is_valid_and_toyclone_declares_its_conversions() {
        KIT.validate().unwrap();
        let spec = crate::toyclone_spec();
        assert_eq!(spec.conversions.len(), 7);
        let numbered = spec.conversion("image_numbered").unwrap();
        assert!(!numbered.number_map.is_empty() && !numbered.constants.is_empty());
        assert!(!numbered.fixed_entries.is_empty() && !numbered.calculated.is_empty());
        let fallback = spec.conversion("image_fallback").unwrap();
        assert!(fallback.fields.iter().any(|m| m.enum_fallback.is_some()));
        assert!(fallback.fields.iter().any(|m| m.text.is_some()));
        let scaled = spec.conversion("image_scaled").unwrap();
        assert_eq!(scaled.params[0].key, "offset_scale");
        assert!(spec.format(IMAGE).unwrap().build_from_defaults);
        assert!(spec.format(CONTAINER).unwrap().build_from_defaults);
        assert_eq!(spec.region_fill("tc_container.blob"), Some((0, "0x00")));
    }

    #[test]
    fn a_container_built_from_defaults_has_the_right_load_length_and_state() {
        for (m, load) in [("TC1A", 1734u16), ("TC1B", 3334)] {
            let (bytes, _) = KIT
                .build_from_defaults("toyclone", CONTAINER, m, &model(m), &json!({}))
                .unwrap();
            assert_eq!(u16::from_le_bytes([bytes[20], bytes[21]]), load);
            assert_eq!(u16::from_le_bytes([bytes[22], bytes[23]]), 0);
            assert_eq!(bytes[24], 2, "the state of a new file");
            assert!(KIT.check(&bytes).unwrap().findings.is_empty());
        }
    }

    #[test]
    fn a_default_image_parses_in_every_layout_and_builds_the_same_bytes_again() {
        for (fmt, m) in [
            (IMAGE, "TC1A"),
            (IMAGE, "TC1B"),
            (IMAGE, "TC1C"),
            (CONTAINER, "TC1A"),
            (CONTAINER, "TC1B"),
        ] {
            let (bytes, notes) = KIT
                .build_from_defaults("toyclone", fmt, m, &model(m), &json!({}))
                .unwrap();
            let parsed = KIT.parse(&bytes).unwrap();
            assert_eq!(parsed.detected().model.as_deref(), Some(m));
            assert_eq!(KIT.build(&parsed).unwrap(), bytes, "{fmt} {m}");
            assert!(notes.iter().all(|n| n.code == "defaulted"));
        }
    }

    #[test]
    fn toypacket_declares_no_build_from_defaults_and_is_refused_by_format() {
        let e = KIT
            .build_from_defaults("toypacket", "tp_image", "TP1A", &Params::new(), &json!({}))
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("tp_image") && e.contains("build_from_defaults"),
            "{e}"
        );
    }

    #[test]
    fn a_container_converts_to_an_image_and_back_over_a_template() {
        let (cbytes, _) = KIT
            .build_from_defaults(
                "toyclone",
                CONTAINER,
                "TC1A",
                &model("TC1A"),
                &json!({"settings": {"squelch": 8}}),
            )
            .unwrap();
        let container = KIT.parse(&cbytes).unwrap();
        let p = model("TC1A");
        let base = ConvertBase::Defaults {
            model: "TC1A",
            params: &p,
        };
        let (image, _) = KIT.convert(&container, "toyclone", IMAGE, &base).unwrap();
        let img = KIT.parse(&image).unwrap();
        let doc = img.export(Default::default()).unwrap();
        assert_eq!(doc["settings"]["squelch"], 8);
        let (back, notes) = KIT
            .convert(
                &img,
                "toyclone",
                CONTAINER,
                &ConvertBase::Template(&container, &Params::new()),
            )
            .unwrap();
        assert_eq!(back, cbytes);
        assert!(notes.iter().all(|n| n.code == "field-missing"));
    }
}

// ---------------------------------------------------------------------------------------------- table edits (R21)

use rigpack_codec::edit::{Edit, EditOutcome};

/// A blank layout-a image whose used bitmap names `used` slots, with a name in each so that the file is valid.
fn image_with_used(used: &[usize]) -> Parsed {
    let p = KIT.parse(&blank(b"TC1A")).unwrap();
    let mut doc = export(&p);
    doc["slots"]["used"] = json!(used);
    for &i in used {
        doc["channels"][i]["name"] = json!(format!("S{i}"));
    }
    let bytes = KIT
        .import(
            &doc,
            &ImportOptions {
                secrets: SecretsSource::Original(p.secrets()),
                ..ImportOptions::default()
            },
        )
        .unwrap();
    KIT.parse(&bytes).unwrap()
}

fn entry(p: &Parsed) -> Value {
    let mut e = export(p)["channels"][0].clone();
    e["name"] = json!("Added");
    e
}

fn add(p: &Parsed, at: Option<usize>) -> Edit {
    Edit::Add {
        table: "tc.channels".into(),
        at,
        entry: entry(p),
    }
}

#[test]
fn an_add_to_a_table_without_a_free_slot_is_refused_with_table_full() {
    let p = image_with_used(&(0..100).collect::<Vec<_>>());
    let EditOutcome::Refused(f) = KIT.edit(&p, &[add(&p, None)]).unwrap() else {
        panic!("a full table has no free slot");
    };
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].code, "table-full");
    assert_eq!(f[0].offset, Some(98));
    assert_eq!(f[0].region, "tc_image.channels");
}

#[test]
fn slot_requests_that_make_no_sense_are_errors_that_name_the_table() {
    let p = image_with_used(&[0, 1]);
    for edits in [
        vec![add(&p, Some(1))],
        vec![add(&p, Some(100))],
        vec![Edit::Delete {
            table: "tc.channels".into(),
            index: 5,
        }],
        vec![Edit::Move {
            table: "tc.channels".into(),
            from: 0,
            to: 1,
        }],
        vec![Edit::Move {
            table: "tc.channels".into(),
            from: 7,
            to: 8,
        }],
    ] {
        match KIT.edit(&p, &edits) {
            Err(rigpack_spec::Error::Request(m)) => assert!(m.contains("tc.channels"), "{m}"),
            other => panic!("{edits:?}: {other:?}"),
        }
    }
}

#[test]
fn a_delete_keeps_the_stale_record_and_a_move_carries_the_skip_bit() {
    let p = image_with_used(&[0, 1, 2]);
    let mut doc = export(&p);
    doc["slots"]["skip"] = json!([1]);
    doc["settings"]["scan_list"] = json!([0, 1, 2]);
    let bytes = KIT
        .import(
            &doc,
            &ImportOptions {
                secrets: SecretsSource::Original(p.secrets()),
                ..ImportOptions::default()
            },
        )
        .unwrap();
    let p = KIT.parse(&bytes).unwrap();
    let EditOutcome::Applied(a) = KIT
        .edit(
            &p,
            &[Edit::Move {
                table: "tc.channels".into(),
                from: 1,
                to: 8,
            }],
        )
        .unwrap()
    else {
        panic!("applied");
    };
    assert_eq!(a.document["slots"]["skip"], json!([8]));
    assert_eq!(a.document["settings"]["scan_list"], json!([0, 8, 2]));
    assert_eq!(a.document["slots"]["used"], json!([0, 2, 8]));
    assert_eq!(
        a.document["channels"][1]["name"], "S1",
        "the stale record stays"
    );
    let EditOutcome::Applied(d) = KIT
        .edit(
            &p,
            &[Edit::Delete {
                table: "tc.channels".into(),
                index: 2,
            }],
        )
        .unwrap()
    else {
        panic!("applied");
    };
    assert_eq!(d.document["settings"]["scan_list"], json!([0, 1]));
    assert_eq!(d.document["channels"][2]["name"], "S2");
    assert_eq!(d.document["slots"]["used"], json!([0, 1]));
}

// ------------------------------------------------------------------------- timing and retry (schema 0.3.9, P23 and P24)

mod timing {
    use rigpack_proto::plan::SequenceKind;
    use rigpack_proto::{Action, Block, BlockHooks, Machine};
    use serde_json::json;

    use crate::fake_radio::FakeRadio;
    use crate::proto::{
        clone_read, clone_read_timed, clone_write, clone_write_timed, live_set, live_set_paced,
        protocol, TcHooks,
    };

    fn first_actions(mut m: impl Machine) -> Vec<Action> {
        m.start(0)
    }

    #[test]
    fn the_new_sequences_declare_made_up_values_and_the_old_ones_declare_none() {
        let p = protocol();
        let q = p
            .sequence("clone_read_timed", SequenceKind::BlockClone)
            .unwrap();
        let t = q.timing.unwrap();
        assert_eq!(t.first_answer_ms, Some(1500));
        assert!(t.scale_timeouts);
        let r = q.retry.unwrap();
        let b = r.block_read.unwrap();
        assert_eq!((b.limit, b.window_ms, b.pause_ms), (2, 20, Some(50)));
        assert_eq!(r.repeated_start.unwrap().limit, 2);
        let q = p
            .sequence("clone_write_timed", SequenceKind::BlockClone)
            .unwrap();
        assert_eq!(q.timing.unwrap().before_end_ms, Some(30));
        assert!(q.retry.is_some());
        let q = p
            .sequence("live_set_paced", SequenceKind::LiveMemory)
            .unwrap();
        assert_eq!(q.timing.unwrap().between_sets_ms, Some(20));
        for key in ["clone_read", "clone_write", "live_set", "live_get"] {
            let kind = if key.starts_with("live") {
                SequenceKind::LiveMemory
            } else {
                SequenceKind::BlockClone
            };
            let q = p.sequence(key, kind).unwrap();
            assert!(q.timing.is_none() && q.retry.is_none(), "{key}");
        }
    }

    #[test]
    fn the_old_machines_act_as_before_and_the_timed_ones_wait_longer() {
        let plain = first_actions(clone_read().unwrap());
        assert_eq!(plain[2], Action::Wait(500));
        let timed = first_actions(clone_read_timed().unwrap());
        // 1500 ms for the first answer and the time of the 5-byte ident request and a 64-byte line on the line
        let extra = (69u64 * 11 * 1000).div_ceil(19200);
        assert_eq!(timed[2], Action::Wait(1500 + extra));
        assert_eq!(plain[0], timed[0]);
        assert_eq!(plain[1], timed[1]);
        let _ = (clone_write, live_set);
    }

    #[test]
    fn the_constructors_build_the_write_and_the_paced_set() {
        let blank = super::blank(b"TC1A");
        let image = rigpack_proto::ImagePolicy::<crate::gate::TcGate>::load()
            .unwrap()
            .approve(&blank, blank.clone())
            .unwrap();
        assert!(clone_write_timed(image).is_ok());
        let m = live_set_paced(&[("volume", json!(3))]).unwrap();
        let mut m = m;
        assert!(!m.start(0).is_empty());
    }

    #[test]
    fn the_fake_radio_delays_loses_and_repeats_only_when_told_to() {
        let image = super::blank(b"TC1A");
        let ident = TcHooks.ident_request();
        let block = Block {
            address: 0,
            length: 256,
        };
        let read = TcHooks.read_request(&block);
        // a plain radio answers at once and once
        let mut plain = FakeRadio::new(image.clone());
        let a = plain.answer(&ident).unwrap();
        assert_eq!(plain.answer_delay(), 0);
        assert!(plain.take_copies().is_empty());
        assert!(plain.answer(&read).is_some());
        // the first answer is late, the later ones are not
        let mut slow = FakeRadio::new(image.clone()).with_first_answer_delay(700);
        assert_eq!(slow.answer(&ident), Some(a.clone()));
        assert_eq!(slow.answer_delay(), 700);
        assert!(slow.answer(&read).is_some());
        assert_eq!(slow.answer_delay(), 0);
        // an unanswered frame has no delay and does not use up the first answer
        let mut slow = FakeRadio::new(image.clone()).with_first_answer_delay(700);
        assert!(slow.answer(b"junk").is_none());
        assert_eq!(slow.answer_delay(), 0);
        assert!(slow.answer(&ident).is_some());
        assert_eq!(slow.answer_delay(), 700);
        // the second block read is lost once; its repeat is answered
        let second = TcHooks.read_request(&Block {
            address: 256,
            length: 256,
        });
        let mut lossy = FakeRadio::new(image.clone()).lose_block_answer(2);
        assert!(lossy.answer(&read).is_some());
        assert!(lossy.answer(&second).is_none());
        assert!(lossy.answer(&second).is_some());
        assert!(lossy.answer(&second).is_some());
        // the ident answer follows itself, once per ident
        let mut echo = FakeRadio::new(image).repeat_ident(2);
        assert_eq!(echo.answer(&ident), Some(a.clone()));
        assert_eq!(echo.take_copies(), vec![a.clone(), a]);
        assert!(echo.take_copies().is_empty());
    }
}

// ------------------------------------------------------------------------- radio-started read (schema 0.3.10, P25)

mod radio_started {
    use rigpack_proto::{
        Action, Block, DriverPack, Gate, GatePath, Machine, Millis, Outcome, ReadMode, Reason,
        Refusal, SequenceKind, Session,
    };

    use super::blank;
    use crate::driver::identity;
    use crate::fake_radio::FakeRadio;
    use crate::gate::TcGate;
    use crate::proto::{clone_read_radio_started, protocol, TcHooks, BLOCK_ACK, IMAGE_LENGTH};

    /// A link that hands the session what the radio sends by itself at open, then answers each frame.
    struct Link<'a> {
        radio: &'a mut FakeRadio,
        now: Millis,
        pending: Option<Vec<u8>>,
        sent: Vec<(GatePath, String, Vec<u8>)>,
    }

    impl rigpack_io::SessionLink for Link<'_> {
        fn send(&mut self, frame: rigpack_proto::GatedFrame) -> Result<(), rigpack_io::IoError> {
            self.sent.push((
                frame.path(),
                frame.entry().to_string(),
                frame.bytes().to_vec(),
            ));
            self.pending = self.radio.answer(frame.bytes());
            Ok(())
        }
        fn recv(&mut self, deadline: Millis) -> Result<Vec<u8>, rigpack_io::IoError> {
            match self.pending.take() {
                Some(a) => {
                    self.now += 1;
                    Ok(a)
                }
                None => {
                    self.now = self.now.max(deadline);
                    Err(rigpack_io::IoError::Timeout)
                }
            }
        }
        fn now(&self) -> Millis {
            self.now
        }
        fn apply(&mut self, _control: rigpack_io::Control) -> Result<(), rigpack_io::IoError> {
            Ok(())
        }
    }

    struct NoWait;

    impl rigpack_io::Clock for NoWait {
        fn sleep(&mut self, _ms: Millis) {}
    }

    fn link(radio: &mut FakeRadio) -> Link<'_> {
        let open = radio.open_bytes();
        Link {
            radio,
            now: 0,
            pending: Some(open).filter(|o| !o.is_empty()),
            sent: Vec::new(),
        }
    }

    /// What a session ended with, the frames its link saw (path, entry, bytes) and the clock at the end.
    type Ran = (
        rigpack_io::SessionEnd,
        Vec<(GatePath, String, Vec<u8>)>,
        Millis,
    );

    fn run(radio: &mut FakeRadio) -> Ran {
        use rigpack_io::{run_session, SessionPath};
        let backup = blank(b"TC1A");
        let id = TcGate::identity(&backup).unwrap();
        let mut l = link(radio);
        let mut m = TcGate::radio_started_machine(&id).unwrap();
        let end =
            run_session::<TcGate>("read", SessionPath::Read, &id, &mut *m, &mut l, &mut NoWait)
                .unwrap();
        (end, l.sent, l.now)
    }

    #[test]
    fn the_sequence_loads_with_hints_and_made_up_values() {
        let q = protocol()
            .sequence("clone_read_radio_started", SequenceKind::RadioStartedClone)
            .unwrap();
        assert!(!q.hints.is_empty());
        assert_eq!(TcGate::radio_started_hints(), q.hints);
        let d = q.radio_started.as_ref().unwrap();
        assert_eq!(
            (d.first_frame_ms, d.data_step.as_str()),
            (30000, "read_block")
        );
        let spec: serde_json::Value =
            serde_json::from_str(include_str!("../spec/protocol.json")).unwrap();
        let seq = spec["sequences"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["key"] == "clone_read_radio_started")
            .unwrap();
        assert_eq!(seq["evidence"], "?");
        assert_eq!(seq["radio_started"]["evidence"], "?");
        assert!(seq["radio_started"]["doc"]
            .as_str()
            .unwrap()
            .contains("Made-up"));
    }

    #[test]
    fn the_radio_started_machine_reads_the_image_and_acknowledges_every_block_on_the_read_path() {
        let image = blank(b"TC1A");
        let mut radio = FakeRadio::new(image.clone()).starts_send();
        let (end, sent, _) = run(&mut radio);
        assert_eq!(end.outcome, Ok(Outcome::Image(image)));
        let plan = protocol().block_plan().unwrap();
        assert_eq!(sent.len(), plan.read.len());
        assert!(sent
            .iter()
            .all(|(p, e, _)| *p == GatePath::Read && e == "rd_block_ack"));
        for (b, (_, _, f)) in plan.read.iter().zip(&sent) {
            assert_eq!(
                f,
                &rigpack_proto::RadioStartedHooks::acknowledgement(&TcHooks, b)
            );
            assert_eq!(f[0], BLOCK_ACK);
        }
        assert_eq!(radio.blocks_sent(), plan.read.len());
    }

    #[test]
    fn a_radio_that_never_starts_ends_with_a_timeout_after_first_frame_ms_and_nothing_is_sent() {
        let mut radio = FakeRadio::new(blank(b"TC1A")).never_starts();
        let (end, sent, now) = run(&mut radio);
        let f = end.outcome.unwrap_err();
        assert_eq!(f.reason, Reason::Timeout);
        assert!(sent.is_empty());
        assert!(now <= 30000 + 1, "{now}");
    }

    #[test]
    fn the_default_radio_sends_nothing_unprompted_and_the_starting_radio_waits_for_the_acknowledgement(
    ) {
        let mut plain = FakeRadio::new(blank(b"TC1A"));
        assert!(plain.open_bytes().is_empty());
        let mut radio = FakeRadio::new(blank(b"TC1A")).starts_send();
        let first = radio.open_bytes();
        assert_eq!(first[0], 0x41);
        assert!(radio.open_bytes().is_empty());
        assert_eq!(radio.blocks_sent(), 1);
        // no acknowledgement: nothing more; a wrong one too
        assert_eq!(radio.answer(b"TC?\r\n").map(|a| a[0]), Some(b'T'));
        assert_eq!(radio.blocks_sent(), 1);
        let plan = protocol().block_plan().unwrap();
        let ack = rigpack_proto::RadioStartedHooks::acknowledgement(&TcHooks, &plan.read[0]);
        let second = radio.answer(&ack).unwrap();
        let b1 = plan.read[1];
        assert_eq!(second, {
            let img = blank(b"TC1A");
            let (a, n) = (b1.address as usize, b1.length);
            let mut d = vec![0x41, (a >> 8) as u8, a as u8, (n >> 8) as u8, n as u8];
            d.extend_from_slice(&img[a..a + n]);
            d.push(crate::proto::checksum(&d));
            d
        });
        // a reopened line starts the send again
        assert!(radio.reopen());
        assert_eq!(radio.open_bytes()[0], 0x41);
    }

    #[test]
    fn the_acknowledgement_is_a_read_path_frame_and_no_write_set_entry_admits_it() {
        let size = protocol().block_plan().unwrap().image_size as u64;
        let session = Session {
            opt_ins: &[],
            target: None,
            bounds: &[(IMAGE_LENGTH, size)],
        };
        let read = Gate::<TcGate>::new(GatePath::Read, &session).unwrap();
        let write = Gate::<TcGate>::new(GatePath::Write, &session).unwrap();
        let plan = protocol().block_plan().unwrap();
        for b in &plan.read {
            let ack = rigpack_proto::RadioStartedHooks::acknowledgement(&TcHooks, b);
            assert_eq!(read.check(&ack).unwrap().entry(), "rd_block_ack");
            // the write path admits the read path's entries too, but through no write_set entry
            assert_eq!(write.check(&ack).unwrap().entry(), "rd_block_ack");
        }
        let mut bad = rigpack_proto::RadioStartedHooks::acknowledgement(
            &TcHooks,
            &Block {
                address: 0,
                length: 1,
            },
        );
        *bad.last_mut().unwrap() ^= 1;
        assert!(matches!(
            read.check(&bad),
            Err(Refusal::NotAdmitted { .. }) | Err(_)
        ));
    }

    #[test]
    fn the_machine_and_the_identity_of_its_image_agree() {
        let image = blank(b"TC1A");
        let id = identity(&image).unwrap();
        let mut m = clone_read_radio_started().unwrap();
        let start = m.start(0);
        assert!(!start.iter().any(|a| matches!(a, Action::Send(_))));
        assert_eq!(
            ReadMode::parse("radio-started"),
            Some(ReadMode::RadioStarted)
        );
        assert_eq!(id.model, "TC1A");
    }
}

mod generation {
    //! Protocol generations, the minimum firmware and the variant query of the toy protocol (schema 0.3.11, P29).

    use rigpack_proto::{
        Action, Choice, DriverPack, Gate, GatePath, Identity, ImagePolicy, Machine, Outcome,
        Reason, Refusal,
    };

    use super::blank;
    use crate::driver::{expected_identity, identity};
    use crate::fake_radio::FakeRadio;
    use crate::gate::TcGate;
    use crate::proto::{protocol, END_G2, IDENT_G2, VARIANT_ERROR, VARIANT_NORMAL, VARIANT_QUERY};
    use crate::toyclone_spec;

    /// Run `m` against `radio`: the frames sent, and the end action.
    fn run(m: &mut dyn Machine, radio: &mut FakeRadio) -> (Vec<Vec<u8>>, Action) {
        let (mut sent, mut actions) = (Vec::new(), m.start(0));
        loop {
            let mut next = Vec::new();
            for a in actions {
                match a {
                    Action::Send(f) => {
                        next = match radio.answer(&f) {
                            Some(answer) => m.feed(&answer, 1),
                            None => m.tick(u64::MAX),
                        };
                        sent.push(f);
                    }
                    end @ (Action::Done(_) | Action::Failed(_)) => return (sent, end),
                    _ => {}
                }
            }
            actions = next;
        }
    }

    fn radio(model: &[u8; 4], firmware: &str) -> FakeRadio {
        FakeRadio::new(blank(model)).with_firmware(firmware)
    }

    fn id(radio: &FakeRadio) -> Identity {
        identity(radio.image()).unwrap()
    }

    fn gate(path: GatePath, identity: &Identity) -> Gate<TcGate> {
        Gate::<TcGate>::new(path, &TcGate::session(identity)).unwrap()
    }

    fn identified(radio: &mut FakeRadio) -> Action {
        run(&mut *TcGate::identify_machine().unwrap(), radio).1
    }

    fn identity_of(end: Action) -> Identity {
        match end {
            Action::Done(Outcome::Identity(i)) => i,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_protocol_declares_two_generations_a_minimum_and_a_variant_query_and_every_fixture_firmware_is_generation_1(
    ) {
        let g = protocol().generations();
        assert_eq!(g.minimum(), Some("0.90"));
        let keys: Vec<_> = g
            .list()
            .iter()
            .map(|x| (x.key.as_str(), x.threshold.as_str()))
            .collect();
        assert_eq!(keys, [("g1", "0.90"), ("g2", "2.00")]);
        for fixture in ["1.00", "1.01", "1.10", "1.99"] {
            assert!(
                matches!(g.choose(fixture), Choice::Generation(x) if x.key == "g1"),
                "{fixture}"
            );
        }
        assert!(matches!(g.choose("2.00"), Choice::Generation(x) if x.key == "g2"));
        assert!(matches!(g.choose("2.10"), Choice::Generation(x) if x.key == "g2"));
        assert!(matches!(g.choose(""), Choice::Generation(x) if x.key == "g1"));
        assert!(matches!(g.choose("0.50"), Choice::BelowMinimum("0.90")));
        assert_eq!(TcGate::minimum_firmware().as_deref(), Some("0.90"));
        // the variants are models of the pack
        let q = g.variant_query().unwrap();
        let models: Vec<_> = toyclone_spec()
            .info
            .models
            .iter()
            .map(|m| m.code.as_str())
            .collect();
        for m in &q.models {
            assert!(models.contains(&m.as_str()), "{m}");
        }
        for r in &q.error_replies {
            assert!(models.contains(&r.variant.as_str()), "{}", r.variant);
        }
    }

    #[test]
    fn a_session_of_each_generation_admits_only_the_frames_of_its_generation() {
        let one = expected_identity("TC1A")
            .map(|i| Identity {
                firmware: "1.01".into(),
                ..i
            })
            .unwrap();
        let two = Identity {
            firmware: "2.10".into(),
            ..one.clone()
        };
        let status = b"TCSTAT?\r\n";
        // a generation 2 frame is refused in a generation 1 session, and the reverse, on the read path ...
        assert_eq!(
            gate(GatePath::Read, &two).check(IDENT_G2).unwrap().entry(),
            "rd_ident_g2"
        );
        assert!(matches!(
            gate(GatePath::Read, &one).check(IDENT_G2),
            Err(Refusal::NotAdmitted { .. })
        ));
        assert_eq!(
            gate(GatePath::Read, &one).check(status).unwrap().entry(),
            "rd_status_g1"
        );
        assert!(matches!(
            gate(GatePath::Read, &two).check(status),
            Err(Refusal::NotAdmitted { .. })
        ));
        // ... and on the write path
        assert_eq!(
            gate(GatePath::Write, &two).check(END_G2).unwrap().entry(),
            "wr_end_g2"
        );
        assert!(matches!(
            gate(GatePath::Write, &one).check(END_G2),
            Err(Refusal::NotAdmitted { .. })
        ));
        assert_eq!(
            gate(GatePath::Write, &one)
                .check(b"TCEND\r\n")
                .unwrap()
                .entry(),
            "wr_end"
        );
        assert!(matches!(
            gate(GatePath::Write, &two).check(b"TCEND\r\n"),
            Err(Refusal::NotAdmitted { .. })
        ));
        // the shared ident frame is admitted in both
        for i in [&one, &two] {
            assert_eq!(
                gate(GatePath::Read, i).check(b"TC?\r\n").unwrap().entry(),
                "rd_ident"
            );
        }
    }

    #[test]
    fn the_variant_query_is_a_read_path_frame_of_the_empty_session_and_no_write_entry_admits_it() {
        let empty = rigpack_proto::Session {
            opt_ins: &[],
            target: None,
            bounds: &[],
        };
        let g = Gate::<TcGate>::new(GatePath::Read, &empty).unwrap();
        assert_eq!(g.check(VARIANT_QUERY).unwrap().entry(), "rd_variant");
        for model in ["TC1A", "TC1B", "TC1C"] {
            for fw in ["1.01", "2.10"] {
                let i = Identity {
                    model: model.into(),
                    firmware: fw.into(),
                    size: 0,
                };
                assert_eq!(
                    gate(GatePath::Read, &i)
                        .check(VARIANT_QUERY)
                        .unwrap()
                        .entry(),
                    "rd_variant"
                );
                // the write path admits it only as the read-path entry it is: no write_set entry matches
                assert_eq!(
                    gate(GatePath::Write, &i)
                        .check(VARIANT_QUERY)
                        .unwrap()
                        .entry(),
                    "rd_variant"
                );
            }
        }
        let entry = protocol()
            .generations()
            .variant_query()
            .unwrap()
            .entry
            .clone();
        assert_eq!(entry, "rd_variant");
    }

    #[test]
    fn a_generation_1_identify_is_unchanged_and_a_generation_2_identify_names_the_firmware() {
        let mut one = radio(b"TC1A", "1.01");
        let want = expected_identity("TC1A").unwrap();
        assert_eq!(identity_of(identified(&mut one)), want);
        let mut two = radio(b"TC1A", "2.10").as_generation_2();
        let got = identity_of(identified(&mut two));
        assert_eq!(
            (got.model.as_str(), got.firmware.as_str(), got.size),
            ("TC1A", "2.10", want.size)
        );
        // a below-minimum firmware is named too
        let mut old = radio(b"TC1A", "0.50").as_generation_2();
        assert_eq!(identity_of(identified(&mut old)).firmware, "0.50");
    }

    #[test]
    fn the_variant_query_runs_for_its_models_only_and_each_reply_selects_its_variant() {
        let layout_b = expected_identity("TC1B").unwrap().size;
        let query = |r: &FakeRadio| {
            let mut r = r.clone();
            let mut m = TcGate::identify_machine().unwrap();
            let (sent, end) = run(&mut *m, &mut r);
            (sent.contains(&VARIANT_QUERY.to_vec()), end)
        };
        // the declared error reply selects the other layout b model
        let (asked, end) = query(
            &radio(b"TC1B", "2.10")
                .as_generation_2()
                .with_variant_reply(VARIANT_ERROR),
        );
        let got = identity_of(end);
        assert!(asked);
        assert_eq!(
            (got.model.as_str(), got.firmware.as_str(), got.size),
            ("TC1C", "2.10", layout_b)
        );
        // the normal answer keeps the model
        let (asked, end) = query(
            &radio(b"TC1B", "2.10")
                .as_generation_2()
                .with_variant_reply(VARIANT_NORMAL),
        );
        assert!(asked);
        assert_eq!(identity_of(end).model, "TC1B");
        // an undeclared reply fails the machine, and so does no reply
        let (_, end) = query(
            &radio(b"TC1B", "2.10")
                .as_generation_2()
                .with_variant_reply(b"TCVAR ERR 9\r\n"),
        );
        assert!(matches!(end, Action::Failed(f) if f.reason == Reason::UnexpectedAnswer));
        let (_, end) = query(&radio(b"TC1B", "2.10").as_generation_2());
        assert!(matches!(end, Action::Failed(f) if f.reason == Reason::Timeout));
        // a model outside the query's list sends no query
        for model in [b"TC1A", b"TC1C"] {
            let (asked, end) = query(
                &radio(model, "2.10")
                    .as_generation_2()
                    .with_variant_reply(VARIANT_ERROR),
            );
            assert!(!asked);
            assert!(matches!(end, Action::Done(Outcome::Identity(_))));
        }
    }

    #[test]
    fn a_read_of_each_generation_sends_only_the_frames_of_its_generation() {
        // generation 1: the frames it sends today, none of generation 2
        let mut one = radio(b"TC1A", "1.01");
        let i = id(&one);
        let (sent, end) = run(&mut *TcGate::read_machine(&i).unwrap(), &mut one);
        assert!(matches!(end, Action::Done(Outcome::Image(_))));
        assert_eq!(sent[0], b"TC?\r\n");
        assert!(sent.iter().all(|f| f != IDENT_G2 && f != END_G2));
        let g = gate(GatePath::Read, &i);
        assert!(sent.iter().all(|f| g.check(f).is_ok()));
        // generation 2: its own ident, every frame admitted by the generation 2 session, none by generation 1 alone
        let mut two = radio(b"TC1A", "2.10").as_generation_2();
        let i = id(&two);
        let (sent, end) = run(&mut *TcGate::read_machine(&i).unwrap(), &mut two);
        assert!(matches!(end, Action::Done(Outcome::Image(_))));
        assert_eq!(sent[0], IDENT_G2);
        assert!(!sent.iter().any(|f| f == b"TC?\r\n"));
        let g = gate(GatePath::Read, &i);
        assert!(sent.iter().all(|f| g.check(f).is_ok()));
        // a generation 1 radio does not answer the generation 2 ident
        let mut other = radio(b"TC1A", "1.01");
        let (_, end) = run(&mut *TcGate::read_machine(&i).unwrap(), &mut other);
        assert!(matches!(end, Action::Failed(f) if f.reason == Reason::Timeout));
    }

    #[test]
    fn a_write_of_generation_2_ends_with_its_own_end_frame_on_its_own_gate() {
        let mut r = radio(b"TC1A", "2.10").as_generation_2();
        let backup = r.image().to_vec();
        let mut image = backup.clone();
        image[200] = 0x42;
        let i = id(&r);
        let approved = ImagePolicy::<TcGate>::load()
            .unwrap()
            .approve(&backup, image.clone())
            .unwrap();
        let (sent, end) = run(&mut *TcGate::write_machine(&i, approved).unwrap(), &mut r);
        assert!(matches!(end, Action::Done(_)), "{end:?}");
        assert_eq!(sent.last().unwrap(), END_G2);
        assert!(!sent.iter().any(|f| f == b"TCEND\r\n" || f == b"TC?\r\n"));
        assert_eq!(r.image(), &image[..]);
        let (read, write) = (gate(GatePath::Read, &i), gate(GatePath::Write, &i));
        for f in &sent {
            assert!(read.check(f).is_ok() || write.check(f).is_ok(), "{f:02x?}");
        }
    }

    #[test]
    fn a_firmware_below_the_minimum_has_no_machine() {
        let low = Identity {
            firmware: "0.50".into(),
            ..expected_identity("TC1A").unwrap()
        };
        let err = TcGate::read_machine(&low).err().unwrap();
        assert!(err.to_string().contains("below the minimum"), "{err}");
    }
}

mod variants {
    //! The declared variant pair of the toy protocol (schema 0.3.12, P34): one pair, made up, evidence `[?]`.

    use rigpack_proto::{DriverPack, VariantSet};

    use crate::driver::{expected_identity, identity};
    use crate::gate::TcGate;
    use crate::proto::protocol;
    use crate::toyclone_spec;

    #[test]
    fn the_pack_declares_exactly_the_one_pair_with_its_fields() {
        let set = TcGate::variants();
        assert_eq!(set.pairs().len(), 1);
        assert_eq!(set.fields(), ["output_stage", "front_panel"]);
        assert_eq!(
            set.pair_fields("TC1D", "TC1A").unwrap(),
            ["output_stage", "front_panel"]
        );
        assert_eq!(
            set.pair_fields("TC1A", "TC1D"),
            set.pair_fields("TC1D", "TC1A")
        );
        for other in ["TC1B", "TC1C"] {
            assert_eq!(set.pair_fields("TC1A", other), None);
            assert_eq!(set.pair_fields("TC1D", other), None);
        }
        assert_eq!(TcGate::variants(), protocol().variants().clone());
        assert_ne!(set, VariantSet::default());
    }

    #[test]
    fn every_statement_of_the_set_is_marked_as_a_guess() {
        let v: serde_json::Value =
            serde_json::from_str(include_str!("../spec/protocol.json")).unwrap();
        let set = &v["variant_set"];
        assert_eq!(set["pairs"][0]["evidence"], "?");
        for f in set["fields"].as_array().unwrap() {
            assert_eq!(f["evidence"], "?");
        }
    }

    #[test]
    fn the_variant_model_is_in_layout_a_with_its_size_and_the_others_are_unchanged() {
        let want = [
            ("TC1A", 1734),
            ("TC1B", 3334),
            ("TC1C", 3334),
            ("TC1D", 1734),
        ];
        for (model, size) in want {
            assert_eq!(expected_identity(model).unwrap().size, size, "{model}");
        }
        assert!(toyclone_spec().format(crate::IMAGE).unwrap().layouts[0]
            .models
            .contains(&"TC1D".to_string()));
        let mut image = super::blank(b"TC1D");
        image[8..16].copy_from_slice(b"1.00    ");
        let id = identity(&image).unwrap();
        assert_eq!((id.model.as_str(), id.size), ("TC1D", 1734));
    }
}

mod readback {
    use rigpack_codec::volatile_spans;
    use rigpack_proto::DriverPack;

    use crate::driver::{expected_identity, regions_of_model};
    use crate::gate::TcGate;
    use crate::proto::protocol;

    #[test]
    fn the_declared_masks_and_ranges_are_disjoint_from_the_volatile_ranges_of_every_model_they_name(
    ) {
        let set = protocol().readback();
        assert!(!set.is_empty());
        for model in set.models() {
            let spans = volatile_spans(regions_of_model(&model));
            let one = set.for_model(&model);
            let declared = one
                .masks()
                .iter()
                .map(|m| (m.offset, m.mask.len()))
                .chain(one.rewritten().iter().map(|r| (r.span.offset, r.span.size)));
            for (offset, size) in declared {
                for v in &spans {
                    assert!(
                        offset + size <= v.offset || v.offset + v.size <= offset,
                        "{model}: {offset}+{size} overlaps the volatile range at {}",
                        v.offset
                    );
                }
            }
        }
        // the volatile range exists, so the test is not vacuous
        assert!(!volatile_spans(regions_of_model("TC1A")).is_empty());
    }

    #[test]
    fn the_pack_hands_each_model_its_own_declarations() {
        let tc1a = expected_identity("TC1A").unwrap();
        let a = TcGate::readback(&tc1a);
        assert_eq!(a.masks().len(), 1);
        assert_eq!(a.rewritten().len(), 2);
        assert!(a.secret_view().is_none() && a.drift_check().is_none());
        let e = TcGate::readback(&expected_identity("TC1E").unwrap());
        assert!(e.masks().is_empty() && e.rewritten().is_empty());
        let s = e.secret_view().unwrap();
        assert_eq!((s.fill, s.opt_in.as_str()), (255, "tc_diagnostics"));
        assert_eq!(e.drift_check().unwrap().entry, "rd_diagnostics");
        for other in ["TC1B", "TC1C"] {
            assert!(TcGate::readback(&expected_identity(other).unwrap()).is_empty());
        }
    }

    #[test]
    fn the_variant_model_declares_the_scope_the_verification_read_and_the_marker() {
        // schema 0.3.29: scoped entries, one verification read and one marker, with the layout attached
        let d = TcGate::readback(&expected_identity("TC1D").unwrap());
        assert!(d.masks().is_empty() && d.rewritten().is_empty());
        assert_eq!(d.scoped_masks().len(), 1);
        assert_eq!(d.scoped_masks()[0].record, "tc.channel_a");
        assert_eq!(d.scoped_rewritten().len(), 1);
        let v = d.verification_read().unwrap();
        assert_eq!(
            (v.opt_in.as_str(), v.entries.as_slice()),
            ("tc_diagnostics", ["rd_diagnostics".to_string()].as_slice())
        );
        assert_eq!(d.verification_size(), 1600);
        assert_eq!(d.pass_markers().len(), 1);
        assert!(TcGate::verification_machine(&expected_identity("TC1D").unwrap()).is_ok());
        assert!(TcGate::verification_machine(&expected_identity("TC1A").unwrap()).is_err());
        // every other model keeps the compare it had
        for other in ["TC1A", "TC1B", "TC1C", "TC1E", "TC1F"] {
            let r = TcGate::readback(&expected_identity(other).unwrap());
            assert!(r.verification_read().is_none() && r.pass_markers().is_empty());
            assert!(r.scoped_masks().is_empty() && r.scoped_rewritten().is_empty());
        }
    }

    #[test]
    fn the_secret_model_is_in_layout_a_with_its_size() {
        assert_eq!(expected_identity("TC1E").unwrap().size, 1734);
        assert!(TcGate::privileged_read_machine(&expected_identity("TC1A").unwrap()).is_err());
        assert!(TcGate::drift_machine(&expected_identity("TC1A").unwrap()).is_err());
    }
}

mod diagnostics {
    //! The privileged read and the drift check of the made-up `TC1E` (P32), run against the fake radio with every sent
    //! frame checked by the read-path gate with the diagnostics opt-in.

    use rigpack_proto::{Action, DriverPack, Gate, GatePath, Identity, Machine, Outcome, Session};

    use crate::driver::expected_identity;
    use crate::fake_radio::FakeRadio;
    use crate::gate::TcGate;
    use crate::proto::IMAGE_LENGTH;

    fn tc1e() -> Vec<u8> {
        let mut b = vec![0u8; 1734];
        b[..4].copy_from_slice(b"TCIM");
        b[4..8].copy_from_slice(b"TC1E");
        b[8..16].copy_from_slice(b"1.00    ");
        b[300..304].copy_from_slice(&[1, 2, 3, 4]);
        b
    }

    fn id() -> Identity {
        expected_identity("TC1E").unwrap()
    }

    /// Run `m` against `radio`; every frame must pass the read-path gate (with the opt-in) and name its entry.
    fn run(m: &mut dyn Machine, radio: &mut FakeRadio) -> (Action, Vec<String>) {
        let bounds = [(IMAGE_LENGTH, 1734)];
        let session = Session {
            opt_ins: &["tc_diagnostics"],
            target: Some("TC1E"),
            bounds: &bounds,
        };
        let gate = Gate::<TcGate>::new(GatePath::Read, &session).unwrap();
        let mut entries = Vec::new();
        let mut actions = m.start(0);
        loop {
            let mut next = Vec::new();
            for a in actions {
                match a {
                    Action::Send(f) => {
                        let g = gate.check(&f).expect("the read-path gate admits the frame");
                        assert_eq!(g.path(), GatePath::Read);
                        entries.push(g.entry().to_string());
                        next = match radio.answer(&f) {
                            Some(answer) => m.feed(&answer, 1),
                            None => m.tick(u64::MAX),
                        };
                    }
                    end @ (Action::Done(_) | Action::Failed(_)) => return (end, entries),
                    _ => {}
                }
            }
            actions = next;
        }
    }

    #[test]
    fn the_privileged_read_sends_only_read_allowlist_frames_and_returns_the_secret_bytes() {
        let mut radio = FakeRadio::new(tc1e());
        let mut m = TcGate::privileged_read_machine(&id()).unwrap();
        let (end, entries) = run(&mut *m, &mut radio);
        let Action::Done(Outcome::Image(img)) = end else {
            panic!("{end:?}");
        };
        assert_eq!(img, tc1e());
        assert_eq!(entries[0], "rd_diagnostics");
        assert!(entries[1..].iter().all(|e| e == "rd_block"));
    }

    #[test]
    fn the_normal_read_returns_the_fill_in_the_secret_ranges() {
        let mut radio = FakeRadio::new(tc1e());
        let mut m = TcGate::read_machine(&id()).unwrap();
        let mut actions = m.start(0);
        loop {
            let mut next = Vec::new();
            for a in actions {
                match a {
                    Action::Send(f) => next = m.feed(&radio.answer(&f).unwrap(), 1),
                    Action::Done(Outcome::Image(b)) => return assert_masked(&b),
                    other @ Action::Failed(_) => panic!("{other:?}"),
                    _ => {}
                }
            }
            actions = next;
        }
    }

    fn assert_masked(b: &[u8]) {
        assert_eq!(b[300..304], [0xff; 4]);
        let mut want = tc1e();
        want[300..304].copy_from_slice(&[0xff; 4]);
        assert_eq!(b, want.as_slice());
    }

    #[test]
    fn the_drift_check_ends_with_equal_reads_when_the_radio_does_not_drift() {
        let mut radio = FakeRadio::new(tc1e());
        let ranges = TcGate::readback(&id())
            .drift_check()
            .unwrap()
            .ranges
            .clone();
        let mut m = TcGate::drift_machine(&id()).unwrap();
        let (end, entries) = run(&mut *m, &mut radio);
        let Action::Done(Outcome::Image(b)) = end else {
            panic!("{end:?}");
        };
        assert_eq!(b.len(), 16);
        assert_eq!(b[..8], b[8..]);
        assert_eq!(ranges[0].size, 8);
        assert_eq!(
            entries,
            ["rd_diagnostics", "rd_block", "rd_diagnostics", "rd_block"]
        );
    }

    #[test]
    fn the_drift_check_returns_both_reads_when_the_radio_drifts_across_the_command() {
        let mut radio = FakeRadio::new(tc1e()).drift_on_diagnostics(66, 0x01);
        let mut m = TcGate::drift_machine(&id()).unwrap();
        let (end, _) = run(&mut *m, &mut radio);
        let Action::Done(Outcome::Image(b)) = end else {
            panic!("{end:?}");
        };
        assert_eq!((b[2], b[10]), (0, 1));
        // the count restarts when the line opens again
        radio.reopen();
        assert!(radio.answer(b"TCDIAG?\r\n").is_some());
    }

    #[test]
    fn a_commit_flips_and_rewrites_the_declared_bytes_only_when_asked_to() {
        let mut radio = FakeRadio::new(tc1e())
            .flip_at_commit(120, 0x05)
            .rewrite_at_commit(1698, 4);
        assert!(radio.answer(b"TCEND\r\n").is_some());
        assert_eq!(radio.image()[120], 0x05);
        assert_eq!(radio.image()[1698..1702], [1; 4]);
        assert_eq!(radio.image()[1702..1704], [0; 2]);
    }
}

// ------------------------------------------------------------------------------------ the banner file (F30, F36)

#[test]
fn the_banner_text_is_the_upper_case_hex_crc32_of_the_range_and_the_declared_suffix() {
    let decl = &toyclone_spec().format(BANNER).unwrap().checksums[0];
    assert_eq!(
        (decl.kind.as_str(), decl.stored_as.as_deref(), decl.start),
        ("crc32", Some("hex_upper"), 12)
    );
    let bytes = blank_banner(b"TC1A", -3, 0);
    assert!(bytes[4..12]
        .iter()
        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_lowercase()));
    let p = KIT.parse(&bytes).unwrap();
    assert_eq!(p.detected().format, BANNER);
    assert_eq!(
        p.detected().model_offset,
        Some(crate::formats::BANNER_MODEL_AT)
    );
    // parse -> build gives the file back, for both layouts
    for model in [b"TC1A", b"TC1B"] {
        let b = blank_banner(model, 4, 3);
        let p = KIT.parse(&b).unwrap();
        assert_eq!(KIT.build(&p).unwrap(), b);
    }
    assert!(codes(&bytes).is_empty());
}

#[test]
fn the_banner_values_show_the_half_step_and_the_zero_special_form() {
    let doc = |trim: i8, hold: u8| {
        export(&KIT.parse(&blank_banner(b"TC1A", trim, hold)).unwrap())["banner"].clone()
    };
    assert_eq!(
        doc(-3, 0),
        json!({"magic": "TCBN", "trim": -1.5, "hold": "off"})
    );
    assert_eq!(doc(4, 3), json!({"magic": "TCBN", "trim": 2, "hold": 30}));
    assert_eq!(doc(127, 255)["trim"], 63.5);
    assert_eq!(doc(-128, 1)["hold"], 10);
}

#[test]
fn a_changed_scaled_value_gets_a_new_banner_text_on_build() {
    let bytes = blank_banner(b"TC1A", -3, 0);
    let p = KIT.parse(&bytes).unwrap();
    let options = || ImportOptions {
        secrets: SecretsSource::Original(p.secrets()),
        ..ImportOptions::default()
    };
    for (key, value, at, raw) in [("trim", json!(7.5), 12, 15u8), ("hold", json!(250), 13, 25)] {
        let mut doc = export(&p);
        doc["banner"][key] = value;
        let built = KIT.import(&doc, &options()).unwrap();
        assert_eq!(built[at], raw, "{key}");
        assert_ne!(&built[4..12], &bytes[4..12], "{key}");
        let again = KIT.parse(&built).unwrap();
        assert_eq!(KIT.build(&again).unwrap(), built);
    }
    // a value that does not fit is refused, and so is the number 0 for the zero-special field
    for (key, value) in [
        ("trim", json!(1.25)),
        ("trim", json!(64)),
        ("hold", json!(0)),
        ("hold", json!(25)),
        ("hold", json!("on")),
    ] {
        let mut doc = export(&p);
        doc["banner"][key] = value;
        let e = KIT.import(&doc, &options()).unwrap_err().to_string();
        assert!(
            e.contains(&format!("tc.banner_values.{key}")) && e.contains("tc_banner.values"),
            "{e}"
        );
    }
}

#[test]
fn a_banner_file_with_a_wrong_banner_text_is_refused_at_the_text() {
    let bytes = blank_banner(b"TC1A", 2, 2);
    for bad in [
        edit_at(&bytes, 4, bytes[4] ^ 0x01),
        edit_at(&bytes, 11, b'g'),
        edit_at(&bytes, 5, bytes[5].to_ascii_lowercase().max(b'a')),
        edit_at(&bytes, 100, bytes[100] ^ 0xFF),
    ] {
        let e = KIT.parse(&bad).unwrap_err();
        let l = e.location().unwrap();
        assert_eq!(
            (l.offset, l.region.as_str()),
            (4, "tc_banner.banner"),
            "{e}"
        );
        assert_eq!(codes(&bad), vec![("structure".to_owned(), Some(4))]);
    }
}

fn edit_at(bytes: &[u8], at: usize, value: u8) -> Vec<u8> {
    let mut b = bytes.to_vec();
    b[at] = value;
    b
}

#[test]
fn only_the_banner_format_detects_a_banner_file() {
    let bytes = blank_banner(b"TC1B", 0, 1);
    assert!(TcBanner.detect(&bytes).is_some());
    assert!(TcImage.detect(&bytes).is_none() && TcContainer.detect(&bytes).is_none());
    assert!(TcBanner.detect(&blank(b"TC1B")).is_none());
    assert!(TcBanner.detect(&blank_container(b"TC1B")).is_none());
    assert!(TcBanner.detect(&bytes[..bytes.len() - 1]).is_none());
    assert!(TcBanner.identify_loose(&bytes[..4]));
    assert_eq!(
        layout_of(toyclone_spec(), BANNER, &bytes).as_deref(),
        Some("b")
    );
    assert_eq!(banner_image_base(&toyclone_codec()), 14);
    let parsed = KIT.parse(&bytes).unwrap();
    let views = KIT.views(&parsed).unwrap();
    assert_eq!(
        (
            views[0].format.as_str(),
            views[1].format.as_str(),
            views[1].base
        ),
        (BANNER, IMAGE, 14)
    );
}

// ---------------------------------------------------------------------------------------------- the linked file

const LK_WORDS: usize = 8;
const LK_COPY: usize = 16;
const LK_BLOCK: usize = 24;
const LK_HEAD: usize = 36;
const LK_SLOTS: usize = 40;
const LK_TAGS: usize = 72;

/// A consistent linked file written here from the facts of the format: the ring of the live slots (stored plus 1),
/// the own number of every slot, the copy of the words with each 4-byte element reversed, the head of the block, the
/// first two characters of every label.
fn linked(model: &[u8; 4], live: [bool; 4]) -> Vec<u8> {
    let mut b = vec![0u8; size(LINKED, "main")];
    b[..4].copy_from_slice(b"TCLK");
    b[4..8].copy_from_slice(model);
    b[LK_WORDS..LK_WORDS + 8].copy_from_slice(&[4, 3, 2, 1, 9, 0, 0, 0]);
    let mut rev = [4u8, 3, 2, 1, 9, 0, 0, 0];
    rev[..4].reverse();
    rev[4..].reverse();
    b[LK_COPY..LK_COPY + 8].copy_from_slice(&rev);
    b[LK_BLOCK..LK_BLOCK + 12].copy_from_slice(b"Block text  ");
    b[LK_HEAD..LK_HEAD + 4].copy_from_slice(b"Bloc");
    let order: Vec<usize> = (0..4).filter(|&i| live[i]).collect();
    for (i, label) in [b"Alfa", b"Brav", b"Char", b"Delt"].iter().enumerate() {
        let s = LK_SLOTS + i * 8;
        b[s] = u8::from(live[i]);
        if let Some(k) = order.iter().position(|&x| x == i) {
            b[s + 1] = order[(k + 1) % order.len()] as u8 + 1;
            b[s + 2] = order[(k + order.len() - 1) % order.len()] as u8 + 1;
        }
        b[s + 3] = i as u8 + 1;
        b[s + 4..s + 8].copy_from_slice(*label);
        b[LK_TAGS + i * 2..LK_TAGS + i * 2 + 2].copy_from_slice(&label[..2]);
    }
    b[80..82].copy_from_slice(&4711u16.to_le_bytes());
    b
}

fn plain(p: &Parsed) -> Value {
    p.export(ExportOptions {
        mode: ExportMode::Plain,
    })
    .unwrap()
}

fn import_of(p: &Parsed, doc: &Value) -> Vec<u8> {
    KIT.import(
        doc,
        &ImportOptions {
            secrets: SecretsSource::Original(p.secrets()),
            ..ImportOptions::default()
        },
    )
    .unwrap()
}

fn slot_links(b: &[u8], i: usize) -> (u8, u8, u8) {
    (
        b[LK_SLOTS + i * 8 + 1],
        b[LK_SLOTS + i * 8 + 2],
        b[LK_SLOTS + i * 8 + 3],
    )
}

#[test]
fn a_linked_file_is_detected_and_round_trips_for_both_models() {
    for model in [b"TC1A", b"TC1B"] {
        let bytes = linked(model, [true, false, true, true]);
        let p = KIT.parse(&bytes).unwrap();
        assert_eq!(p.detected().format, LINKED);
        assert_eq!(
            p.detected().model.as_deref(),
            std::str::from_utf8(model).ok()
        );
        assert_eq!(KIT.build(&p).unwrap(), bytes);
        assert!(KIT.check(&bytes).unwrap().findings.is_empty(), "{model:?}");
        // a consistent file keeps nothing
        assert!(export(&p).get("stored_derived").is_none());
    }
}

#[test]
fn a_plain_document_leaves_out_the_derived_values_of_the_model_that_regenerates_only() {
    let slot = |model: &[u8; 4]| {
        let p = KIT
            .parse(&linked(model, [true, true, false, false]))
            .unwrap();
        let d = plain(&p);
        assert!(d.get("tags").is_none() && d.get("stored_derived").is_none());
        d["slots"][0].clone()
    };
    assert_eq!(
        slot(b"TC1A"),
        json!({"in_use": 1, "label": "Alfa", "index": 0})
    );
    assert_eq!(
        slot(b"TC1B"),
        json!({"in_use": 1, "label": "Alfa", "index": 0, "next": 2, "prev": 2, "slot": 1})
    );
}

#[test]
fn the_authoritative_copy_gives_the_values_and_a_plain_import_makes_the_copies_agree() {
    let mut bytes = linked(b"TC1A", [true, true, true, true]);
    // the original words, the head and one tag differ from what the authoritative sides give
    bytes[LK_WORDS] = 0x55;
    bytes[LK_HEAD + 1] = b'?';
    bytes[LK_TAGS + 2] = b'Z';
    let p = KIT.parse(&bytes).unwrap();
    let d = plain(&p);
    // the authoritative side is the copy, byte order undone: 4, 3, 2, 1 reversed is 1, 2, 3, 4
    assert_eq!(d["words"]["gain"], 0x0102_0304u32);
    assert_eq!(d["words"]["step"], 9);
    // the lossless document keeps the three stored values, the plain one none
    assert_eq!(export(&p)["stored_derived"].as_array().unwrap().len(), 3);
    assert_eq!(KIT.build(&p).unwrap(), bytes);
    assert!(d.get("stored_derived").is_none());
    let fixed = import_of(&p, &d);
    assert_eq!(fixed, linked(b"TC1A", [true, true, true, true]));
    // the check lists exactly the three differences, at the first differing byte of each non-authoritative side
    let found: Vec<(String, Option<usize>, String)> = KIT
        .check(&bytes)
        .unwrap()
        .findings
        .into_iter()
        .map(|f| (f.rule, f.offset, f.region))
        .collect();
    assert_eq!(
        found,
        [
            (
                "tc_linked_copy".to_owned(),
                Some(LK_WORDS),
                "tc_linked.words".to_owned()
            ),
            (
                "tc_linked_copy".to_owned(),
                Some(LK_HEAD + 1),
                "tc_linked.block_head".to_owned()
            ),
            (
                "tc_linked_copy".to_owned(),
                Some(LK_TAGS + 2),
                "tc_linked.tags".to_owned()
            ),
        ]
    );
}

#[test]
fn a_changed_value_updates_every_copy_of_it() {
    let p = KIT
        .parse(&linked(b"TC1A", [true, false, false, false]))
        .unwrap();
    let mut d = plain(&p);
    d["words"]["gain"] = json!(0x0A0B_0C0Du32);
    d["block"]["note"] = json!("Other");
    d["slots"][3]["label"] = json!("Zulu");
    let b = import_of(&p, &d);
    assert_eq!(&b[LK_WORDS..LK_WORDS + 4], &[0x0D, 0x0C, 0x0B, 0x0A]);
    assert_eq!(&b[LK_COPY..LK_COPY + 4], &[0x0A, 0x0B, 0x0C, 0x0D]);
    assert_eq!(&b[LK_BLOCK..LK_BLOCK + 12], b"Other       ");
    assert_eq!(&b[LK_HEAD..LK_HEAD + 4], b"Othe");
    assert_eq!(&b[LK_SLOTS + 3 * 8 + 4..LK_SLOTS + 3 * 8 + 8], b"Zulu");
    assert_eq!(&b[LK_TAGS + 6..LK_TAGS + 8], b"Zu");
    assert!(KIT.check(&b).unwrap().findings.is_empty());
}

#[test]
fn the_ring_is_regenerated_over_the_live_slots_for_the_model_that_regenerates() {
    let p = KIT.parse(&linked(b"TC1A", [true; 4])).unwrap();
    let with_live = |live: [u8; 4]| {
        let mut d = plain(&p);
        for (i, v) in live.iter().enumerate() {
            d["slots"][i]["in_use"] = json!(v);
        }
        import_of(&p, &d)
    };
    // live slots at made-up non-adjacent positions: 0, 2 and 3 form a wrap-around ring, stored plus 1
    let b = with_live([1, 0, 1, 1]);
    assert_eq!(slot_links(&b, 0), (3, 4, 1));
    assert_eq!(slot_links(&b, 2), (4, 1, 3));
    assert_eq!(slot_links(&b, 3), (1, 3, 4));
    assert_eq!(slot_links(&b, 1), (0, 0, 2));
    // one live record points to itself, no live record leaves the non-live value in every slot
    let b = with_live([0, 0, 1, 0]);
    assert_eq!(slot_links(&b, 2), (3, 3, 3));
    let b = with_live([0, 0, 0, 0]);
    for i in 0..4 {
        assert_eq!(slot_links(&b, i), (0, 0, i as u8 + 1));
    }
}

#[test]
fn the_choice_to_regenerate_is_made_per_model() {
    // the same stale values in a file of each model
    let stale = |model: &[u8; 4]| {
        let mut b = linked(model, [true, false, true, true]);
        b[LK_SLOTS + 1] = 9; // next of slot 0
        b[LK_SLOTS + 3 * 8 + 3] = 7; // own number of slot 3
        b
    };
    let found = |model: &[u8; 4]| -> Vec<(String, Option<usize>)> {
        KIT.check(&stale(model))
            .unwrap()
            .findings
            .into_iter()
            .map(|f| (f.rule, f.offset))
            .collect()
    };
    assert_eq!(
        found(b"TC1A"),
        [
            ("tc_links".to_owned(), Some(LK_SLOTS + 1)),
            ("tc_links".to_owned(), Some(LK_SLOTS + 3 * 8 + 3)),
        ]
    );
    assert!(found(b"TC1B").is_empty());
    // both files round trip byte for byte, in the lossless form
    for model in [b"TC1A", b"TC1B"] {
        let bytes = stale(model);
        let p = KIT.parse(&bytes).unwrap();
        assert_eq!(KIT.build(&p).unwrap(), bytes, "{model:?}");
        let doc = export(&p);
        assert_eq!(
            doc.get("stored_derived")
                .map(|v| v.as_array().unwrap().len()),
            (model == b"TC1A").then_some(2)
        );
        assert_eq!(import_of(&p, &doc), bytes, "{model:?}");
    }
    // a plain import regenerates for the model that does, and writes the document's values for the other
    let g = KIT.parse(&stale(b"TC1A")).unwrap();
    assert_eq!(
        import_of(&g, &plain(&g)),
        linked(b"TC1A", [true, false, true, true])
    );
    let h = KIT.parse(&stale(b"TC1B")).unwrap();
    let mut d = plain(&h);
    assert_eq!(d["slots"][0]["next"], 9);
    d["slots"][0]["next"] = json!(77);
    assert_eq!(import_of(&h, &d)[LK_SLOTS + 1], 77);
}

// ------------------------------------------------------------------------- prepared read (schema 0.3.20, P41)

mod prepared {
    use rigpack_proto::{
        Action, DriverPack, Gate, GatePath, Machine, Millis, Outcome, ReadMode, Reason, Session,
    };

    use super::blank;
    use crate::fake_radio::FakeRadio;
    use crate::gate::TcGate;
    use crate::proto::{prepared_read, protocol, IMAGE_LENGTH, PREPARE_REQUEST};

    fn gate_with(size: u64) -> Gate<TcGate> {
        Gate::<TcGate>::new(
            GatePath::Read,
            &Session {
                opt_ins: &[],
                target: None,
                bounds: &[(IMAGE_LENGTH, size)],
            },
        )
        .unwrap()
    }

    fn gate() -> Gate<TcGate> {
        gate_with(protocol().block_plan().unwrap().image_size as u64)
    }

    /// Run the prepared machine against the fake: every frame is checked by the read-path gate; an answer arrives
    /// after the fake's delay, and a silent radio gets a tick far past every deadline. A bound that the machine
    /// reports (R10.22) narrows the gate to the smaller value, as the session core does.
    fn run(radio: &mut FakeRadio) -> (Vec<Vec<u8>>, Action) {
        let mut g = gate();
        let mut m = prepared_read().unwrap();
        let mut now: Millis = 0;
        let mut batch = m.start(now);
        let mut sent = Vec::new();
        loop {
            if let Some(end) = batch
                .iter()
                .find(|a| matches!(a, Action::Done(_) | Action::Failed(_)))
            {
                return (sent, end.clone());
            }
            let frame = batch
                .iter()
                .rev()
                .find_map(|a| match a {
                    Action::Send(f) => Some(f.clone()),
                    _ => None,
                })
                .unwrap();
            g.check(&frame).unwrap();
            sent.push(frame.clone());
            batch = match radio.answer(&frame) {
                Some(a) => {
                    now += radio.answer_delay();
                    let batch = m.feed(&a, now);
                    if let Some((bound, value)) = m.take_answer_bound() {
                        assert_eq!(bound, IMAGE_LENGTH);
                        g = gate_with(
                            value.min(protocol().block_plan().unwrap().image_size as u64),
                        );
                    }
                    batch
                }
                None => {
                    now += 100_000;
                    m.tick(now)
                }
            };
        }
    }

    #[test]
    fn the_prepare_answer_reports_its_size_as_the_image_length_bound() {
        let mut m = prepared_read().unwrap();
        m.start(0);
        let mut radio = FakeRadio::new(blank(b"TC1A")).with_prepare_size(1024);
        let answer = radio.answer(PREPARE_REQUEST).unwrap();
        assert_eq!(m.take_answer_bound(), None);
        m.feed(&answer, 1);
        assert_eq!(m.take_answer_bound(), Some((IMAGE_LENGTH, 1024)));
        assert_eq!(m.take_answer_bound(), None);
    }

    #[test]
    fn a_prepare_size_below_the_image_reads_that_size_behind_the_narrowed_gate() {
        let image = blank(b"TC1A");
        let mut radio = FakeRadio::new(image.clone()).with_prepare_size(1024);
        let (sent, end) = run(&mut radio);
        assert_eq!(end, Action::Done(Outcome::Image(image[..1024].to_vec())));
        assert_eq!(sent.len(), 1 + 1024 / 256);
    }

    #[test]
    fn a_block_read_past_the_announced_size_is_refused_by_the_narrowed_gate() {
        use rigpack_proto::{Block, BlockHooks, Refusal};
        let read = |address, length| crate::proto::TcHooks.read_request(&Block { address, length });
        let narrowed = gate_with(1024);
        assert!(narrowed.check(&read(768, 256)).is_ok());
        let e = narrowed.check(&read(1024, 256)).unwrap_err();
        assert!(
            matches!(e, Refusal::BoundExceeded { ref bound, .. } if bound == IMAGE_LENGTH),
            "{e:?}"
        );
        // the static gate admits it
        assert!(gate().check(&read(1024, 256)).is_ok());
    }

    #[test]
    fn the_size_comes_from_the_prepare_answer_inside_the_wait() {
        let image = blank(b"TC1A");
        for delay in [0, 700, 1500] {
            let mut radio = FakeRadio::new(image.clone()).with_prepare_delay(delay);
            let (sent, end) = run(&mut radio);
            assert_eq!(end, Action::Done(Outcome::Image(image.clone())), "{delay}");
            assert_eq!(sent[0], PREPARE_REQUEST);
            assert_eq!(sent.len(), 1 + image.len().div_ceil(256));
        }
    }

    #[test]
    fn a_missing_or_late_answer_fails_at_the_prepare_step_and_sends_no_block_read() {
        for radio in [
            FakeRadio::new(blank(b"TC1A")).without_prepare_answer(),
            FakeRadio::new(blank(b"TC1A")).with_prepare_delay(1501),
        ] {
            let mut radio = radio;
            let (sent, end) = run(&mut radio);
            let Action::Failed(f) = end else {
                panic!("{end:?}")
            };
            assert_eq!((f.reason, f.step.as_str()), (Reason::Timeout, "prepare"));
            assert_eq!(sent, vec![PREPARE_REQUEST.to_vec()]);
        }
    }

    #[test]
    fn a_size_outside_the_limits_fails_at_the_size_source() {
        for size in [255u16, 1735] {
            let mut radio = FakeRadio::new(blank(b"TC1A")).with_prepare_size(size);
            let (sent, end) = run(&mut radio);
            let Action::Failed(f) = end else {
                panic!("{end:?}")
            };
            assert_eq!(f.step, "prepared_read.size");
            assert_eq!(sent.len(), 1);
        }
    }

    #[test]
    fn the_pack_names_the_machine_and_the_other_packs_do_not() {
        let id = TcGate::identity(&blank(b"TC1A")).unwrap();
        assert!(TcGate::prepared_machine(&id).is_ok());
        assert_eq!(ReadMode::parse("prepared"), Some(ReadMode::Prepared));
        assert_eq!(ReadMode::Prepared.name(), "prepared");
        assert_eq!(
            ReadMode::parse("prepared-announced"),
            Some(ReadMode::PreparedAnnounced)
        );
        assert_eq!(ReadMode::PreparedAnnounced.name(), "prepared-announced");
    }

    #[test]
    fn the_prepare_frame_is_a_read_entry_and_no_write_set_entry() {
        let spec = crate::toyclone_spec().dictionary("protocol.json").unwrap();
        let entry = |list: &str| -> Vec<String> {
            spec[list]
                .as_array()
                .unwrap()
                .iter()
                .map(|e| e["id"].as_str().unwrap().to_string())
                .collect()
        };
        assert!(entry("read_allowlist").contains(&"rd_prepare".to_string()));
        assert!(!entry("write_set").contains(&"rd_prepare".to_string()));
        assert_eq!(gate().check(PREPARE_REQUEST).unwrap().entry(), "rd_prepare");
    }
}

/// P43: the model access the driver gets is the status of the version dictionary (the one detection reports) and the
/// allowances of the protocol; toyclone's own protocol forbids nothing.
#[test]
fn the_model_access_is_the_detection_status_with_both_allowances_open() {
    use rigpack_proto::DriverPack;
    for (code, status) in [
        ("TC1A", ModelStatus::Verified),
        ("TC1B", ModelStatus::Verified),
        ("TC1C", ModelStatus::Unverified),
        ("TC1D", ModelStatus::Verified),
        ("TC1E", ModelStatus::Verified),
        ("TC1F", ModelStatus::Unverified),
        ("TC9Z", ModelStatus::Unknown),
    ] {
        let a = crate::gate::TcGate::model_access(code);
        assert_eq!(a.status, status, "{code}");
        assert_eq!(a.status, toyclone_spec().model_status(code), "{code}");
        assert!(a.read && a.write, "{code}");
    }
}

mod compat {
    //! The model compatibility declaration of the pack (schema 0.3.25, capability P45).

    use std::collections::BTreeMap;

    use rigpack_proto::{CompatOutcome, DriverPack, ModelPosition};

    use super::blank;
    use crate::gate::TcGate;
    use crate::proto::protocol;
    use crate::toyclone_spec;

    fn layout_a(model: &[u8; 4]) -> Vec<u8> {
        let mut b = blank(b"TC1A");
        b[4..8].copy_from_slice(model);
        b
    }

    #[test]
    fn the_pack_declares_its_two_pairs_and_the_one_position_in_order() {
        let set = TcGate::compat();
        assert_eq!(set.positions(), [ModelPosition { offset: 4, size: 4 }]);
        let pairs: Vec<(&str, &str, Option<&str>)> = set
            .pairs()
            .iter()
            .map(|p| (&*p.image, &*p.radio, p.outcome.conversion()))
            .collect();
        assert_eq!(
            pairs,
            [
                ("TC1E", "TC1A", None),
                ("TC1F", "TC1A", Some("image_scaled"))
            ]
        );
        assert_eq!(
            set.pair("TC1F", "TC1A").unwrap().outcome,
            CompatOutcome::Convert {
                conversion: "image_scaled".to_string(),
                params: BTreeMap::from([("offset_scale".to_string(), 1)]),
            }
        );
        // pairs are directed
        assert!(set.pair("TC1A", "TC1F").is_none());
        assert!(set.pair("TC1A", "TC1E").is_none());
        assert_eq!(TcGate::compat(), protocol().compat().clone());
        // the models are models of the pack, and none of the pairs is the declared variant pair
        for m in set.models() {
            assert!(!matches!(
                toyclone_spec().model_status(&m),
                rigpack_spec::ModelStatus::Unknown
            ));
        }
    }

    #[test]
    fn the_model_string_of_an_image_is_its_model_code_and_a_transfer_moves_only_it() {
        let set = TcGate::compat();
        assert_eq!(set.texts(&layout_a(b"TC1E")), [b"TC1E".to_vec()]);
        let mut user = layout_a(b"TC1E");
        user[300] = 0x42;
        let radio = layout_a(b"TC1A");
        let out = set.transfer(&user, &radio);
        assert_eq!(&out[4..8], b"TC1A");
        let mut expected = user.clone();
        expected[4..8].copy_from_slice(b"TC1A");
        assert_eq!(out, expected);
    }

    #[test]
    fn the_conversion_runs_the_named_rule_over_the_radio_as_template() {
        let radio = layout_a(b"TC1A");
        let user = layout_a(b"TC1F");
        let params = BTreeMap::from([("offset_scale".to_string(), 1)]);
        let out = TcGate::convert_image("image_scaled", &params, &user, &radio).unwrap();
        assert_eq!(out.len(), radio.len());
        assert_eq!(&out[4..8], b"TC1A");
        // a rule that is not in the pack, and a parameter outside the rule's range, fail
        assert!(TcGate::convert_image("no_such_rule", &params, &user, &radio).is_err());
        let bad = BTreeMap::from([("offset_scale".to_string(), 9)]);
        assert!(TcGate::convert_image("image_scaled", &bad, &user, &radio).is_err());
        // bytes that are no image of the pack fail
        assert!(TcGate::convert_image("image_scaled", &params, b"nope", &radio).is_err());
    }
}

mod preserve {
    //! The radio-owned declaration of the pack (schema 0.3.26, capability P44).

    use rigpack_proto::{DriverPack, MarkerSource, WriteKind};

    use crate::gate::TcGate;

    #[test]
    fn the_pack_declares_one_marker_set_and_the_clone_entry() {
        let o = TcGate::radio_owned();
        assert_eq!(o.sets().len(), 1);
        let s = &o.sets()[0];
        assert_eq!(s.id, "marked");
        let m = &s.markers[0];
        assert_eq!(
            (m.source(), m.field(), m.value(), m.at()),
            (
                MarkerSource::Radio,
                "tc.header.build",
                &[0x39, 0x05][..],
                Some((22, 2))
            )
        );
        assert_eq!(s.ranges[0].id, "marked_reserved");
        assert_eq!(s.merges[0].mask, [0xff, 0x0f]);
        let c = o.kind(WriteKind::Clone).unwrap();
        assert_eq!(c.ranges[0].id, "clone_spare");
        assert_eq!(c.merges[0].id, "clone_second_channel");
    }

    #[test]
    fn the_parts_lie_in_the_writable_ranges_so_the_merge_never_needs_a_wider_policy() {
        let o = TcGate::radio_owned();
        for (start, length) in o
            .sets()
            .iter()
            .flat_map(|s| {
                s.ranges
                    .iter()
                    .map(|r| (r.start, r.length))
                    .chain(s.merges.iter().map(|m| (m.start, m.length)))
            })
            .chain(o.kinds().iter().flat_map(|k| {
                k.ranges
                    .iter()
                    .map(|r| (r.start, r.length))
                    .chain(k.merges.iter().map(|m| (m.start, m.length)))
            }))
        {
            // the channels (98..1698) and the trailer (1698..1734) of layout a are the writable ranges
            assert!(start >= 98 && start + length <= 1734, "{start}+{length}");
        }
    }
}

// ------------------------------------------------------------------ the settings mirror (a copy across the embedding)

const MIRROR_AT: usize = 188;
const SETTINGS_AT: usize = 212 + 50;
const SETTINGS_LEN: usize = 24;

fn mirror_and_settings(c: &[u8]) -> (&[u8], &[u8]) {
    (
        &c[MIRROR_AT..MIRROR_AT + SETTINGS_LEN],
        &c[SETTINGS_AT..SETTINGS_AT + SETTINGS_LEN],
    )
}

#[test]
fn a_container_build_keeps_the_mirror_equal_to_the_settings_of_the_embedded_image() {
    for model in [b"TC1A", b"TC1B"] {
        let c = blank_container(model);
        let doc = container_doc(&c);
        // the plain document has no section for the mirror
        let plain = KIT
            .parse(&c)
            .unwrap()
            .export(ExportOptions::default())
            .unwrap();
        assert!(plain.to_string().find("mirror").is_none(), "{plain}");
        // a changed setting changes the settings and the mirror
        let mut doc = doc;
        doc["settings"]["squelch"] = json!(3);
        let out = rebuild(&doc, &c);
        assert_ne!(out, c);
        let (m, s) = mirror_and_settings(&out);
        assert_eq!(m, s);
        assert_ne!(s, mirror_and_settings(&c).1);
        assert!(codes(&out).is_empty());
        // a build of the unchanged document gives the stored bytes
        assert_eq!(KIT.build(&KIT.parse(&c).unwrap()).unwrap(), c);
    }
}

#[test]
fn a_mirror_that_differs_is_found_at_its_byte_and_the_image_alone_stays_clean() {
    let c = blank_container(b"TC1A");
    let mut bad = c.clone();
    bad[MIRROR_AT + 5] ^= 0x01;
    let n = bad.len() - 2;
    let sum = container_sum(&bad);
    bad[n..].copy_from_slice(&sum.to_le_bytes());
    let r = KIT.check(&bad).unwrap();
    let rows: Vec<_> = r
        .findings
        .iter()
        .map(|f| (f.rule.as_str(), f.offset, f.region.as_str()))
        .collect();
    assert_eq!(
        rows,
        [(
            "tc_copy",
            Some(MIRROR_AT + 5),
            "tc_container.settings_mirror"
        )]
    );
    // the embedded image alone parses, builds and checks as before
    let img = blank(b"TC1A");
    assert_eq!(KIT.build(&KIT.parse(&img).unwrap()).unwrap(), img);
    assert!(codes(&img).is_empty());
    assert!(codes(&c).is_empty());
}

#[test]
fn the_slot_table_gives_its_number_of_slots_as_capacity() {
    let lists = rigpack_codec::edit_api::channel_lists(&KIT, "toyclone").unwrap();
    let l = lists.iter().find(|l| l.list == "tc.channels").unwrap();
    assert_eq!(l.fixed_size, Some(100));
    assert_eq!(l.limits.and_then(|m| m.capacity), Some(100));
}

/// The toyclone dictionary with a list of member records in `tc.channel_b`, the record that holds the table record
/// `tc.channel_a` inline. The list takes the bytes of the made-up digit field.
fn with_a_member_list_in_the_holding_record() -> rigpack_spec::Spec {
    use serde_json::{json, Value};

    let mut fields: Value = serde_json::from_str(include_str!("../spec/fields.json")).unwrap();
    fields["schema_version"] = json!("1.4.0");
    let mark = |mut v: Value| {
        v["evidence"] = json!("E");
        v["source"] = json!(["capture"]);
        v
    };
    let all = fields["fields"].as_array_mut().unwrap();
    let list = all
        .iter_mut()
        .find(|f| f["key"] == "tc.channel_b.dtmf")
        .unwrap();
    *list = mark(
        json!({"key": "tc.channel_b.dtmf", "record": "tc.channel_b", "offset": 18,
        "size": 6, "type": "record", "element": "tc.member", "count": 3, "kind": "decoded",
        "doc_key": "dtmf", "min_members": {"count": 1, "below": "refuse"}}),
    );
    for (key, offset) in [("to", 0), ("w", 1)] {
        all.push(mark(
            json!({"key": format!("tc.member.{key}"), "record": "tc.member",
            "offset": offset, "size": 1, "type": "u8", "kind": "decoded", "doc_key": key,
            "default": 0}),
        ));
    }
    fields["records"].as_array_mut().unwrap().push(mark(
        json!({"key": "tc.member", "name": "Member", "size": 2}),
    ));
    fields["references"]
        .as_array_mut()
        .unwrap()
        .push(mark(json!({"key": "tc.members",
        "field": "tc.member.to", "path": "channels.*.dtmf.*.to", "table": "tc.channels",
        "base": 0, "none": [255], "on_delete": "clear"})));

    let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
    let files = [
        ("fields.json", leak(fields.to_string())),
        ("enums.json", include_str!("../spec/enums.json")),
        ("undecoded.json", include_str!("../spec/undecoded.json")),
        ("check.json", include_str!("../spec/check.json")),
        ("conversion.json", include_str!("../spec/conversion.json")),
        (
            "normalisation.json",
            include_str!("../spec/normalisation.json"),
        ),
        ("version.json", include_str!("../spec/version.json")),
        ("protocol.json", include_str!("../spec/protocol.json")),
    ];
    rigpack_spec::Spec::new(Box::leak(Box::new(files))).expect("the dictionary loads")
}

#[test]
fn a_member_list_of_the_record_that_holds_the_table_record_is_matched() {
    let s = with_a_member_list_in_the_holding_record();
    let lists: Vec<_> = s
        .member_lists()
        .iter()
        .map(|l| (l.path, l.field.key.as_str(), l.place))
        .collect();
    assert_eq!(
        lists,
        [
            (
                "settings.scan_list",
                "tc.settings.scan_list",
                ("tc.settings", 5)
            ),
            ("channels.*.dtmf", "tc.channel_b.dtmf", ("tc.channel_b", 18)),
        ]
    );
}

// ---------------------------------------------------------------------------------------- notes of an import (ADR 0050)

const NOTE_TEXT: &str = "tc_linked.block: the padding of the note is written as spaces";

#[test]
fn a_zero_padded_note_of_a_linked_file_is_a_note_of_the_check_and_no_finding() {
    let good = linked(b"TC1A", [true, false, true, true]);
    let mut zero = good.clone();
    zero[34..36].fill(0);
    let report = KIT.check(&zero).unwrap();
    assert!(
        report.findings.is_empty() && report.ok(),
        "{:?}",
        report.findings
    );
    assert_eq!(report.notes, [NOTE_TEXT]);
    // both spellings parse to the same document, and a build writes spaces
    let (a, b) = (KIT.parse(&good).unwrap(), KIT.parse(&zero).unwrap());
    let strip = |mut v: Value| {
        v.as_object_mut().unwrap().remove("source");
        v
    };
    assert_eq!(strip(export(&a)), strip(export(&b)));
    assert_eq!(KIT.build(&b).unwrap(), good);
    // the file in the spelling that a build writes has no note
    assert!(KIT.check(&good).unwrap().notes.is_empty());
}

#[test]
fn a_difference_in_the_block_head_or_a_zero_inside_the_text_is_not_canonical() {
    let good = linked(b"TC1A", [true, false, true, true]);
    let mut head = good.clone();
    head[34..36].fill(0);
    head[38] = b'#';
    let r = KIT.check(&head).unwrap();
    assert!(r
        .findings
        .iter()
        .any(|f| f.code == "structure" && f.rule == "tc_linked_copy"));
    // the build keeps the stored copy, so the padding is the only difference of the rebuild: still a note
    assert_eq!(r.notes, [NOTE_TEXT]);
    // a zero byte inside the text or among its first four bytes is not padding: parse reads it as before
    for at in [26, 30] {
        let mut b = good.clone();
        b[at] = 0;
        let doc = export(&KIT.parse(&b).unwrap());
        assert!(doc["block"]["note"].get("hex").is_some(), "{at}: {doc}");
        let r = KIT.check(&b).unwrap();
        assert!(r.notes.iter().all(|n| n != NOTE_TEXT), "{at}");
    }
}

#[test]
fn a_container_import_names_a_rewritten_load_length_and_a_value_of_the_defaults_is_no_note() {
    let c = blank_container(b"TC1A");
    let parsed = KIT.parse(&c).unwrap();
    let mut doc = export(&parsed);
    let opts = ImportOptions {
        secrets: SecretsSource::Original(parsed.secrets()),
        ..ImportOptions::default()
    };
    let (_, clean) = KIT.import_with_notes(&doc, &opts).unwrap();
    assert!(clean.is_empty());
    doc["container"]["load_len"] = json!(9999);
    let (bytes, notes) = KIT.import_with_notes(&doc, &opts).unwrap();
    assert_eq!(bytes, c);
    assert_eq!(notes.len(), 1);
    let n = &notes[0];
    assert_eq!(
        (n.code.as_str(), n.path.as_str(), &n.from, &n.to),
        (
            "rewritten",
            "container.load_len",
            &json!(9999),
            &json!(1734)
        )
    );
    assert!(
        n.text.contains("container.load_len") && n.text.contains("9999") && n.text.contains("1734")
    );
    // a merge into the file gives the same note
    let (_, merged) = KIT
        .merge_into_template(&parsed, &json!({"container": {"load_len": 9999}}))
        .unwrap();
    assert_eq!(merged, notes);
    // build from defaults: the template's own value is not the document's
    let params = rigpack_codec::defaults::Params::from([("model".to_owned(), json!("TC1A"))]);
    let (_, empty) = KIT
        .build_from_defaults("toyclone", CONTAINER, "TC1A", &params, &json!({}))
        .unwrap();
    assert!(empty.iter().all(|n| n.code == "defaulted"));
    let (_, with) = KIT
        .build_from_defaults(
            "toyclone",
            CONTAINER,
            "TC1A",
            &params,
            &json!({"container": {"load_len": 9999}}),
        )
        .unwrap();
    assert_eq!(with.last(), notes.first());
    assert!(with[..with.len() - 1].iter().all(|n| n.code == "defaulted"));
}
