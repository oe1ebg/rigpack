//! Unit tier of the binding's plain-data core (data-free): files are built here from zeros and a few made-up bytes.

use std::sync::OnceLock;

use rigpack_codec::{Kit, PackOptions};
use rigpack_pack_toyclone::{container_sum, toyclone_spec, TOYCLONE};
use rigpack_pack_toypacket::TOYPACKET;
use serde_json::{json, Value};

use super::api::*;

/// The deterministic seed source of the unit tier: the host's Web Crypto does not exist natively, and a kit with a source of
/// its own keeps it (ADR 0033 WP5).
static SEEDS: rigpack_codec::DeterministicSeeds = rigpack_codec::DeterministicSeeds::new(5);
static KIT: Kit = Kit::new(&[&TOYCLONE, &TOYPACKET]).with_seed_source(&SEEDS);
static OTHER: Kit = Kit::new(&[&TOYCLONE]);

fn ready() {
    set_kit(&KIT).unwrap();
}

/// An image of the toyclone pack, layout `a` (model TC1A): zero except for the magic, the model code and the firmware.
fn blank() -> Vec<u8> {
    let size = toyclone_spec()
        .format("tc_image")
        .unwrap()
        .layout("a")
        .unwrap()
        .size;
    let mut b = vec![0u8; size];
    b[..4].copy_from_slice(b"TCIM");
    b[4..8].copy_from_slice(b"TC1A");
    b[8..16].copy_from_slice(b"1.00    ");
    b
}

/// A container of layout `a` around `blank()`, with a good checksum.
fn container() -> Vec<u8> {
    let img = blank();
    let mut c = vec![
        0u8;
        toyclone_spec()
            .format("tc_container")
            .unwrap()
            .layout("a")
            .unwrap()
            .size
    ];
    c[..4].copy_from_slice(b"TOYC");
    c[4] = 1;
    c[6..10].copy_from_slice(b"TC1A");
    c[10..20].copy_from_slice(b"TCW 2.1.0 ");
    // the container info: the load length is the size of the image, the state is new_file
    c[20..22].copy_from_slice(&(img.len() as u16).to_le_bytes());
    c[24] = 2;
    c[212..212 + img.len()].copy_from_slice(&img);
    fix_sum(&mut c);
    c
}

fn fix_sum(c: &mut [u8]) {
    let n = c.len() - 2;
    let sum = container_sum(c);
    c[n..].copy_from_slice(&sum.to_le_bytes());
}

#[test]
fn a_second_different_kit_is_refused_and_the_same_kit_is_not() {
    ready();
    ready();
    assert!(set_kit(&OTHER).unwrap_err().contains("another kit"));
}

#[test]
fn a_call_before_init_is_an_internal_error() {
    let empty = OnceLock::new();
    let e = kit_in(&empty).unwrap_err();
    assert_eq!(e.kind, "internal");
    assert!(set_in(&empty, &KIT).is_ok());
    assert!(kit_in(&empty).is_ok());
}

#[test]
fn detect_check_info_and_regions_read_a_file() {
    ready();
    let a = blank();
    let d = detect(&a).unwrap();
    assert_eq!(d["pack"], "toyclone");
    assert_eq!(d["model"], "TC1A");
    let report = check(&a, false).unwrap();
    assert_eq!(report["ok"], true);
    assert!(info(&a).unwrap().is_object());
    let regions = regions(&a).unwrap();
    assert!(!regions.as_array().unwrap().is_empty());
}

#[test]
fn strict_check_is_ok_only_without_findings() {
    ready();
    let mut c = blank();
    c[24] |= 1; // used slot 0 whose name field is zero ...
    c[98 + 8..98 + 16].copy_from_slice(b"<empty>\xff"); // ... and holds the placeholder name: one finding
    let normal = check(&c, false).unwrap();
    let strict = check(&c, true).unwrap();
    assert_eq!(normal["findings"].as_array().unwrap().len(), 1);
    assert_eq!(strict["ok"], false);
    assert_eq!(check(&blank(), true).unwrap()["ok"], true);
}

#[test]
fn the_errors_of_the_core_are_mapped_to_kinds() {
    ready();
    assert_eq!(detect(&[]).unwrap_err().kind, "unknown_format");
    let mut a = blank();
    a[98..102].copy_from_slice(&[0xFF; 4]);
    let e = export(&a, false, &Default::default()).unwrap_err();
    assert_eq!(
        (e.kind, e.offset, e.region.as_deref()),
        ("parse", Some(98), Some("tc_image.channels"))
    );
    assert_eq!(
        build(
            &json!({"radio": "x"}),
            None,
            None,
            false,
            &Default::default()
        )
        .unwrap_err()
        .kind,
        "document"
    );
    assert_eq!(
        dump(&blank(), "no_such_region", false).unwrap_err().kind,
        "request"
    );
    assert_eq!(
        dump(&blank(), "no_such_region", true).unwrap_err().kind,
        "request"
    );
    let e = from_yaml("a: [").unwrap_err();
    assert!(["json", "document", "request"].contains(&e.kind), "{e:?}");
    // the remaining kinds of the table
    for (err, kind) in [
        (rigpack_spec::Error::Spec("s".into()), "spec"),
        (rigpack_spec::Error::Document("d".into()), "document"),
        (rigpack_spec::Error::FieldType("f".into()), "field_type"),
        (rigpack_spec::Error::Unsupported("u"), "unsupported"),
        (rigpack_spec::Error::Request("r".into()), "request"),
        (
            rigpack_spec::Error::Json(serde_json::from_str::<Value>("{").unwrap_err()),
            "json",
        ),
    ] {
        assert_eq!(BindError::from(err).kind, kind);
    }
    assert_eq!(BindError::request("x").kind, "request");
}

#[test]
fn export_then_build_over_the_file_is_byte_identical() {
    ready();
    let a = blank();
    let tpl = Source::Bytes(a.clone());
    for lossless in [true, false] {
        let doc = export(&a, lossless, &Default::default()).unwrap();
        let built = build(&doc, Some(&tpl), None, false, &Default::default()).unwrap();
        assert_eq!(built.data, a, "lossless {lossless}");
        assert_eq!(built.facts["errors"], 0);
    }
}

#[test]
fn a_document_that_hides_a_secret_needs_a_template_file() {
    ready();
    let doc = export(&blank(), true, &Default::default()).unwrap();
    // without a file the redacted secret cannot be built, as a bare document or as a template
    assert_eq!(
        build(&doc, None, None, true, &Default::default())
            .unwrap_err()
            .kind,
        "document"
    );
    let as_template = Source::Document(doc.clone());
    assert_eq!(
        build(&doc, Some(&as_template), None, true, &Default::default())
            .unwrap_err()
            .kind,
        "document"
    );
}

#[test]
fn a_built_file_with_errors_is_refused_unless_forced() {
    ready();
    // a container whose embedded image has a non-zero byte in a reserved region (checksum fixed): the merge keeps it
    let mut c = container();
    c[1911] = 1;
    fix_sum(&mut c);
    let doc = export(&c, true, &Default::default()).unwrap();
    let tpl = Source::Bytes(c.clone());
    let e = build(&doc, Some(&tpl), None, false, &Default::default()).unwrap_err();
    assert_eq!(e.kind, "refused");
    assert!(e.message.contains("not returned"), "{}", e.message);
    let forced = build(&doc, Some(&tpl), None, true, &Default::default()).unwrap();
    assert!(forced.facts["errors"].as_u64().unwrap() > 0);
    assert_eq!(forced.data, c);
}

#[test]
fn convert_needs_exactly_one_base() {
    ready();
    let src = Source::Bytes(container());
    let neither = convert(&src, "toyclone", "tc_image", &ConvertOptions::default());
    assert_eq!(neither.unwrap_err().kind, "request");
    let both = ConvertOptions {
        template: Some(Source::Bytes(blank())),
        model: Some("TC1A".into()),
        ..ConvertOptions::default()
    };
    assert_eq!(
        convert(&src, "toyclone", "tc_image", &both)
            .unwrap_err()
            .kind,
        "request"
    );
    let bad_params = ConvertOptions {
        model: Some("TC1A".into()),
        params: Some(json!([1])),
        ..ConvertOptions::default()
    };
    assert_eq!(
        convert(&src, "toyclone", "tc_image", &bad_params)
            .unwrap_err()
            .kind,
        "request"
    );
}

#[test]
fn convert_passes_the_pack_options_of_the_target() {
    ready();
    let c = container();
    let with = |name: &str, value: &str| ConvertOptions {
        model: Some("TC1A".into()),
        params: Some(json!({"model": "TC1A"})),
        options: PackOptions::from([(name.to_owned(), value.to_owned())]),
        ..ConvertOptions::default()
    };
    let ok = convert(
        &Source::Bytes(c.clone()),
        "toyclone",
        "tc_image",
        &with("region", "a"),
    );
    assert!(ok.is_ok(), "{:?}", ok.err());
    let e = convert(
        &Source::Bytes(c.clone()),
        "toyclone",
        "tc_image",
        &with("colour", "a"),
    )
    .unwrap_err();
    assert_eq!(e.kind, "request");
    assert!(e.message.contains("colour"), "{}", e.message);
    let e = convert(
        &Source::Bytes(c),
        "toyclone",
        "tc_image",
        &with("region", "z"),
    )
    .unwrap_err();
    assert!(e.message.contains("region"), "{}", e.message);
}

#[test]
fn convert_builds_over_a_template_or_the_defaults_of_a_model() {
    ready();
    let img = blank();
    let c = container();
    // container to image over the defaults of a model
    let by_model = ConvertOptions {
        model: Some("TC1A".into()),
        params: Some(json!({"model": "TC1A"})),
        ..ConvertOptions::default()
    };
    let m = convert(&Source::Bytes(c.clone()), "toyclone", "tc_image", &by_model).unwrap();
    assert_eq!(m.data.len(), img.len());
    assert_eq!(m.facts["format"], "tc_image");
    let null_params = ConvertOptions {
        params: Some(Value::Null),
        ..by_model.clone()
    };
    // a null `params` is no params (the model's defaults may then lack the parameter they need, which is not a type error)
    let r = convert(
        &Source::Bytes(c.clone()),
        "toyclone",
        "tc_image",
        &null_params,
    );
    assert!(r.is_ok() || !r.unwrap_err().message.contains("params must be"));
    // image to container over a template container
    let by_template = ConvertOptions {
        template: Some(Source::Bytes(c.clone())),
        ..ConvertOptions::default()
    };
    let t = convert(
        &Source::Bytes(img.clone()),
        "toyclone",
        "tc_container",
        &by_template,
    )
    .unwrap();
    assert_eq!(t.data.len(), c.len());
    // a template given as a document goes through the importer: the redacted secret has no file to come from
    let as_doc = ConvertOptions {
        template: Some(Source::Document(
            export(&c, true, &Default::default()).unwrap(),
        )),
        ..ConvertOptions::default()
    };
    let e = convert(
        &Source::Bytes(img.clone()),
        "toyclone",
        "tc_container",
        &as_doc,
    )
    .unwrap_err();
    assert_eq!(e.kind, "document");
    // a document as the source goes through the importer as well
    let doc = Source::Document(export(&img, true, &Default::default()).unwrap());
    let e = convert(&doc, "toyclone", "tc_image", &by_model).unwrap_err();
    assert_eq!(e.kind, "document");
}

#[test]
fn convert_over_a_template_passes_the_rule_parameters() {
    ready();
    let img = blank();
    let over = |params: Option<Value>| ConvertOptions {
        template: Some(Source::Bytes(img.clone())),
        params,
        ..ConvertOptions::default()
    };
    let src = Source::Bytes(img.clone());
    let ok = convert(
        &src,
        "toyclone",
        "tc_image",
        &over(Some(json!({"offset_scale": 2}))),
    )
    .unwrap();
    assert_eq!(ok.data.len(), img.len());
    // missing, mistyped or out of range: a request error
    for params in [
        None,
        Some(json!({"offset_scale": "2"})),
        Some(json!({"offset_scale": 9})),
    ] {
        let e = convert(&src, "toyclone", "tc_image", &over(params)).unwrap_err();
        assert_eq!(e.kind, "request");
        assert!(e.message.contains("offset_scale"), "{}", e.message);
    }
}

#[test]
fn diff_and_dump_describe_files_and_regions() {
    ready();
    let a = blank();
    assert_eq!(diff(&a, &a).unwrap()["differs"], false);
    let mut b = a.clone();
    b[30] ^= 1;
    assert_eq!(diff(&a, &b).unwrap()["differs"], true);
    assert_eq!(diff(&a, &[]).unwrap_err().kind, "unknown_format");
    let keys: Vec<String> = regions(&a)
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["key"].as_str().unwrap().to_owned())
        .collect();
    assert!(!keys.is_empty());
    let raw = dump(&a, &keys[0], false).unwrap();
    assert!(raw.is_object());
    let any_decoded = keys.iter().any(|k| dump(&a, k, true).is_ok());
    assert!(any_decoded);
}

#[test]
fn yaml_goes_both_ways() {
    ready();
    let doc = export(&blank(), true, &Default::default()).unwrap();
    let text = to_yaml(&doc);
    assert_eq!(from_yaml(&text).unwrap(), doc);
}

// ---- the edit functions ----------------------------------------------------------------------------------------------

fn fixture(file: &str) -> Vec<u8> {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../conformance");
    std::fs::read(root.join(file)).unwrap()
}

/// A toyclone image with its lossless document (redacted secrets: the original file is the template).
fn clone_doc() -> (Vec<u8>, Value) {
    ready();
    let bytes = fixture("toyclone/files/image_a_basic.tcimg");
    let doc = export(&bytes, true, &Default::default()).unwrap();
    (bytes, doc)
}

fn parsed_bytes(e: &Edited) -> Vec<u8> {
    e.data.clone().expect("bytes")
}

#[test]
fn the_lists_of_a_pack_are_its_tables() {
    ready();
    let c = channel_lists("toyclone").unwrap();
    assert_eq!(c["pack"], "toyclone");
    assert_eq!(c["lists"].as_array().unwrap().len(), 1);
    assert_eq!(c["lists"][0]["address"], "slot");
    assert!(c["lists"][0]["fixed_size"].as_u64().unwrap() > 0);
    let p = channel_lists("toypacket").unwrap();
    let lists = p["lists"].as_array().unwrap();
    assert_eq!(lists.len(), 9);
    assert!(lists.iter().all(|l| l["fixed_size"].is_null()));
    assert_eq!(channel_lists("nope").unwrap_err().kind, "request");
}

#[test]
fn a_document_with_redacted_secrets_needs_its_file_and_must_be_lossless() {
    let (bytes, doc) = clone_doc();
    assert_eq!(
        channels_get(&doc, None, "tc.channels").unwrap_err().kind,
        "document"
    );
    assert!(channels_get(&doc, Some(&bytes), "tc.channels").is_ok());
    let plain = export(&bytes, false, &Default::default()).unwrap();
    let e = channels_get(&plain, Some(&bytes), "tc.channels").unwrap_err();
    assert_eq!(e.kind, "document");
    assert!(e.message.contains("lossless"), "{}", e.message);
    assert_eq!(
        channels_get(&json!(1), None, "tc.channels")
            .unwrap_err()
            .kind,
        "document"
    );
}

#[test]
fn channels_get_and_settings_get_give_field_data() {
    let (bytes, doc) = clone_doc();
    let g = channels_get(&doc, Some(&bytes), "tc.channels").unwrap();
    assert_eq!(g["count"], 8);
    assert!(g["columns"].as_array().unwrap().len() > 3);
    assert_eq!(
        channels_get(&doc, Some(&bytes), "nope").unwrap_err().kind,
        "request"
    );
    let s = settings_get(&doc, Some(&bytes), None).unwrap();
    assert!(s["setting"].is_null());
    assert!(s["settings"].as_array().unwrap().len() > 3);
    let one = settings_get(&doc, Some(&bytes), Some("squelch")).unwrap();
    assert_eq!(one["setting"], "squelch");
    assert_eq!(one["settings"][0]["value"], 3);
    assert_eq!(one["settings"][0]["range"]["max"], 9);
    assert_eq!(
        settings_get(&doc, Some(&bytes), Some("nope"))
            .unwrap_err()
            .kind,
        "request"
    );
}

#[test]
fn channels_set_changes_creates_and_refuses() {
    let (bytes, doc) = clone_doc();
    let before = doc.clone();
    let r = channels_set(
        &doc,
        Some(&bytes),
        "tc.channels",
        0,
        &json!({"name": "Zed"}),
    )
    .unwrap();
    assert_eq!(r.facts["created"], false);
    assert_eq!(r.facts["applied"], true);
    assert_eq!(r.facts["changed"], json!(["name"]));
    assert_eq!(r.facts["document"]["channels"][0]["name"], "Zed");
    assert_eq!(
        export(&parsed_bytes(&r), true, &Default::default()).unwrap()["channels"][0]["name"],
        "Zed"
    );
    assert_eq!(doc, before, "the input is not changed");
    // slot 6 is free: the entry is created from the values and the defaults of the dictionary
    let c = channels_set(
        &doc,
        Some(&bytes),
        "tc.channels",
        6,
        &json!({"name": "New", "rx_hz": 145000000}),
    )
    .unwrap();
    assert_eq!(c.facts["created"], true);
    let after = export(&parsed_bytes(&c), true, &Default::default()).unwrap();
    assert_eq!(after["channels"][6]["name"], "New");
    assert!(after["slots"]["used"]
        .as_array()
        .unwrap()
        .contains(&json!(6)));
    // invalid requests
    for (values, what) in [
        (json!({"nope": 1}), "unknown key"),
        (json!({"name": 5}), "wrong kind"),
        (json!({"mode": "none"}), "not a choice"),
    ] {
        let e = channels_set(&doc, Some(&bytes), "tc.channels", 0, &values).unwrap_err();
        assert_eq!(e.kind, "request", "{what}");
    }
}

#[test]
fn channels_add_duplicate_move_and_set_many_go_through_the_edit_api() {
    let (bytes, doc) = clone_doc();
    let before = doc.clone();
    let add = channels_add(
        &doc,
        Some(&bytes),
        "tc.channels",
        &json!({"name": "New", "rx_hz": 145000000}),
        None,
    )
    .unwrap();
    assert_eq!(add.facts["applied"], true);
    assert_eq!(add.facts["slot"], 6);
    let at = channels_add(
        &doc,
        Some(&bytes),
        "tc.channels",
        &json!({"name": "New", "rx_hz": 145000000}),
        Some(12),
    )
    .unwrap();
    assert_eq!(at.facts["slot"], 12);
    let copy = channels_duplicate(&doc, Some(&bytes), "tc.channels", 1, None).unwrap();
    assert_eq!(
        (copy.facts["from"].clone(), copy.facts["slot"].clone()),
        (json!(1), json!(6))
    );
    let moved = channels_move(&doc, Some(&bytes), "tc.channels", 1, 12).unwrap();
    assert_eq!(moved.facts["to"], 12);
    assert!(moved.data.is_some());
    let items = json!([{"slot": 1, "values": {"name": "A"}}, {"slot": 3, "values": {"name": "B"}}]);
    let many = channels_set_many(&doc, Some(&bytes), "tc.channels", &items).unwrap();
    assert_eq!(many.facts["entries"].as_array().unwrap().len(), 2);
    assert_eq!(doc, before, "the input is not changed");
    // request errors
    assert_eq!(
        channels_move(&doc, Some(&bytes), "tc.channels", 1, 3)
            .unwrap_err()
            .kind,
        "request"
    );
    assert_eq!(
        channels_set_many(&doc, Some(&bytes), "tc.channels", &json!("x"))
            .unwrap_err()
            .kind,
        "request"
    );
    assert_eq!(
        channels_set_many(&doc, Some(&bytes), "tc.channels", &json!([]))
            .unwrap_err()
            .kind,
        "request"
    );
}

#[test]
fn channels_delete_removes_and_refuses_by_the_rules() {
    let (bytes, doc) = clone_doc();
    let r = channels_delete(&doc, Some(&bytes), "tc.channels", &[1, 3]).unwrap();
    assert_eq!(r.facts["applied"], true);
    assert_eq!(r.facts["removed"], 2);
    let after = export(&parsed_bytes(&r), true, &Default::default()).unwrap();
    assert!(!after["slots"]["used"]
        .as_array()
        .unwrap()
        .contains(&json!(1)));
    assert_eq!(
        channels_delete(&doc, Some(&bytes), "tc.channels", &[1, 1])
            .unwrap_err()
            .kind,
        "request"
    );
    // a delete that a refuse-policy reference stops
    let img = fixture("toypacket/files/image_d_lists.tpimg");
    let tdoc = export(&img, true, &Default::default()).unwrap();
    let refused = channels_delete(&tdoc, Some(&img), "tp.channels", &[3]).unwrap();
    assert_eq!(refused.facts["applied"], false);
    assert!(refused.facts["document"].is_null());
    assert!(refused.data.is_none());
    assert_eq!(refused.facts["findings"][0]["code"], "dangling-reference");
    assert_eq!(refused.facts["removed"], 0);
    assert_eq!(refused.facts["effects"], json!([]));
    assert_eq!(r.facts["effects"], json!([]));
    // a delete that clears the home list of the index fires the made-up rule of its referrer (F41)
    let del = channels_delete(&tdoc, Some(&img), "tp.lists", &[2]).unwrap();
    assert_eq!(del.facts["applied"], true);
    assert_eq!(
        del.facts["effects"],
        json!([{"target": "home", "action": "set", "old": 3, "new": 255, "cause": "home_list"}])
    );
    assert!(del.data.is_some());
    // the delete of a list that no clearing reference names fires nothing
    let plain = channels_delete(&tdoc, Some(&img), "tp.lists", &[7]).unwrap();
    assert_eq!(plain.facts["effects"], json!([]));
    // the home channel is locked while the file holds 7 channels: the delete is refused with a finding
    let lock = fixture("toypacket/files/image_d_lock.tpimg");
    let ldoc = export(&lock, true, &Default::default()).unwrap();
    let locked = channels_delete(&ldoc, Some(&lock), "tp.lists", &[2]).unwrap();
    assert_eq!(locked.facts["applied"], false);
    assert_eq!(locked.facts["effects"], json!([]));
    assert_eq!(locked.facts["findings"][0]["code"], "field-not-editable");
    assert!(locked.data.is_none());
}

#[test]
fn settings_set_changes_one_setting_and_refuses_a_dangling_reference() {
    let (bytes, doc) = clone_doc();
    let r = settings_set(&doc, Some(&bytes), "squelch", &json!(5)).unwrap();
    assert_eq!(r.facts["old"], 3);
    assert_eq!(r.facts["new"], 5);
    assert_eq!(
        export(&parsed_bytes(&r), true, &Default::default()).unwrap()["settings"]["squelch"],
        5
    );
    let refused = settings_set(&doc, Some(&bytes), "scan_list", &json!([0, 1, 99])).unwrap();
    assert_eq!(refused.facts["applied"], false);
    assert!(refused.facts["document"].is_null());
    assert_eq!(refused.facts["findings"][0]["code"], "dangling-reference");
    for (setting, value) in [
        ("squelch", json!(10)),
        ("nope", json!(1)),
        ("squelch", json!("x")),
    ] {
        let e = settings_set(&doc, Some(&bytes), setting, &value).unwrap_err();
        assert_eq!(e.kind, "request", "{setting} {value}");
    }
}

#[test]
fn a_locked_setting_is_refused_and_an_applied_edit_reports_its_side_effects() {
    let (bytes, doc) = clone_doc();
    // the squelch 0 locks the timeout and titles the radio OFF
    let quiet = settings_set(&doc, Some(&bytes), "squelch", &json!(0)).unwrap();
    assert_eq!(quiet.facts["applied"], true);
    assert_eq!(
        quiet.facts["effects"],
        json!([{"target": "title", "action": "set", "old": "Home base", "new": "OFF", "cause": "squelch"}])
    );
    let locked_doc = quiet.facts["document"].clone();
    let refused = settings_set(&locked_doc, Some(&bytes), "timeout_s", &json!(100)).unwrap();
    assert_eq!(refused.facts["applied"], false);
    assert!(refused.facts["document"].is_null() && refused.data.is_none());
    assert_eq!(refused.facts["effects"], json!([]));
    assert_eq!(refused.facts["findings"][0]["code"], "field-not-editable");
    let message = refused.facts["findings"][0]["message"].as_str().unwrap();
    assert!(
        message.contains("timeout_s") && message.contains("squelch") && !message.contains("100")
    );
    let s = settings_get(&locked_doc, Some(&bytes), Some("timeout_s")).unwrap();
    assert_eq!(s["settings"][0]["editable"], false);
    assert_eq!(s["settings"][0]["blocked_by"], "squelch");
    assert_eq!(s["settings"][0]["condition"]["op"], "ne");
    let free = settings_get(&doc, Some(&bytes), Some("timeout_s")).unwrap();
    assert_eq!(free["settings"][0]["editable"], true);
    assert!(free["settings"][0]["blocked_by"].is_null());
    let g = channels_get(&doc, Some(&bytes), "tc.channels").unwrap();
    assert_eq!(g["locked"], json!([]));
}

#[test]
fn a_pack_the_kit_lacks_is_a_request_error() {
    ready();
    assert_eq!(channel_lists("").unwrap_err().kind, "request");
}

#[test]
fn lookup_search_versions_and_describe_serve_the_kit() {
    ready();
    let l = dict_lookup("rd_ident", None, None).unwrap();
    assert!(l["count"].as_u64().unwrap() >= 1);
    assert_eq!(l["entries"][0]["dictionary"], "toyclone/protocol");
    let one = dict_lookup("rd_ident", Some(1), Some("toyclone")).unwrap();
    assert_eq!(one["entries"].as_array().unwrap().len(), 1);
    assert_eq!(dict_lookup("", None, None).unwrap_err().kind, "request");
    assert_eq!(
        dict_lookup("x", None, Some("nope")).unwrap_err().kind,
        "request"
    );
    let s = dict_search("ident", Some(5), None).unwrap();
    assert!(s["shown"].as_u64().unwrap() <= 5);
    assert_eq!(dict_search(" ", None, None).unwrap_err().kind, "request");
    let v = spec_version().unwrap();
    assert_eq!(v["packs"][0]["id"], "toyclone");
    assert_eq!(v["packs"][1]["id"], "toypacket");
    let d = command_describe("toyclone", "ident").unwrap();
    assert_eq!(d["command"]["key"], "ident");
    assert_eq!(
        command_describe("nope", "ident").unwrap_err().kind,
        "request"
    );
    assert_eq!(
        command_describe("toyclone", "zz").unwrap_err().kind,
        "request"
    );
    // no radios are registered in this process: a hex frame has no verdicts and a note says so
    let h = command_describe("toyclone", "54433f0d0a").unwrap();
    assert!(h.get("read_path").is_none());
    assert!(h["note"].as_str().unwrap().contains("no radio entry"));
}

#[test]
fn classify_ports_and_link_settings_serve_the_kit() {
    ready();
    let ports = json!([
        {"name": "a", "usb_vendor": "F00D", "usb_product": "beef"},
        {"name": "toy-modem1", "description": "A Toy Modem"},
        {"name": "c"}
    ]);
    let out = classify_ports(&ports).unwrap();
    let classes: Vec<&str> = out
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["class"].as_str().unwrap())
        .collect();
    assert_eq!(classes, ["programming", "excluded", "unclassified"]);
    assert_eq!(out[0]["packs"], json!(["toyclone"]));
    assert_eq!(out[1]["packs"], json!(["toypacket"]));
    assert_eq!(classify_ports(&json!("x")).unwrap_err().kind, "request");
    let s = link_settings("toyclone").unwrap();
    assert_eq!(s["default_baud"], 19200);
    assert_eq!(s["allowed_bauds"], json!([19200, 25000, 12500]));
    assert_eq!(link_settings("toypacket").unwrap_err().kind, "unsupported");
    assert_eq!(link_settings("nope").unwrap_err().kind, "request");
}

#[test]
fn a_masked_document_builds_with_a_fresh_seed_each_time_and_an_edit_re_masks() {
    ready();
    let doc = json!({
        "radio": "TP-1", "pack": "toypacket", "layout": "main",
        "source": {"format": "tp_masked"},
        "header": {"magic": "TPMK", "model": "TP1A"},
        "settings": {"callsign": "OE1ABC", "passcode": "sesame", "gain": 7},
    });
    let a = build(&doc, None, None, false, &Default::default())
        .unwrap()
        .data;
    let b = build(&doc, None, None, false, &Default::default())
        .unwrap()
        .data;
    assert_eq!(a.len(), 29);
    assert_ne!(a[16..20], b[16..20]);
    // an applied edit stores a fresh seed and keeps the values
    let current = export(&a, true, &Default::default()).unwrap();
    let edited = settings_set(&current, Some(&a), "gain", &json!(3)).unwrap();
    let bytes = edited.data.expect("applied");
    assert_ne!(bytes[16..20], a[16..20]);
    let facts = export(&bytes, false, &Default::default()).unwrap();
    assert_eq!(facts["settings"]["callsign"], "OE1ABC");
    assert_eq!(facts["settings"]["gain"], 3);
}

/// ADR 0033 WP6 (capability F38): the generated document schema and the validation of an export.
#[test]
fn the_document_schema_and_the_validation_work_over_the_compiled_in_packs() {
    ready();
    let doc = export(&blank(), false, &Default::default()).unwrap();
    let schema = document_schema("tc_image", false, Some("toyclone"), None).unwrap();
    assert_eq!(
        schema["$schema"],
        "https://json-schema.org/draft/2020-12/schema"
    );
    assert_eq!(schema["x-rigpack"]["mode"], "plain");
    let exact = document_schema("tc_image", true, None, Some("a")).unwrap();
    assert_eq!(exact["x-rigpack"]["layout"], "a");
    assert_eq!(exact["x-rigpack"]["mode"], "lossless");
    let ok = validate_document(&doc, false, None, None).unwrap();
    assert_eq!(ok["valid"], true);
    assert_eq!(ok["violations"], json!([]));
    let mut bad = doc.clone();
    bad["settings"]["squelch"] = json!("loud-secret-text");
    let r = validate_document(&bad, false, None, None).unwrap();
    assert_eq!(r["valid"], false);
    assert_eq!(r["violations"][0]["path"], "/settings/squelch");
    assert_eq!(r["violations"][0]["keyword"], "type");
    assert!(!r.to_string().contains("loud-secret-text"));
    // the errors
    assert_eq!(
        validate_document(&doc, false, Some("no_pack"), None)
            .unwrap_err()
            .kind,
        "request"
    );
    assert_eq!(
        document_schema("no_format", false, None, None)
            .unwrap_err()
            .kind,
        "request"
    );
    let mut no_format = doc.clone();
    no_format.as_object_mut().unwrap().remove("source");
    assert_eq!(
        validate_document(&no_format, false, None, None)
            .unwrap_err()
            .kind,
        "document"
    );
}

#[test]
fn the_list_and_get_functions_give_the_limits_of_toypacket() {
    ready();
    let lists = channel_lists("toypacket").unwrap();
    assert_eq!(lists["lists"][0]["limits"], json!({"minimum": 1}));
    assert_eq!(lists["lists"][1]["limits"], json!({"capacity": 6}));
    let get = |name: &str, list: &str| {
        let img = fixture(&format!("toypacket/files/{name}"));
        channels_get(
            &export(&img, true, &Default::default()).unwrap(),
            Some(&img),
            list,
        )
        .unwrap()
    };
    for (name, limits) in [
        ("image_a_basic.tpimg", json!({"capacity": 8, "minimum": 1})),
        ("image_b_wide.tpimg", json!({"capacity": 3, "minimum": 1})),
        ("image_c_narrow.tpimg", json!({"minimum": 1})),
    ] {
        assert_eq!(get(name, "tp.channels")["limits"], limits, "{name}");
    }
    let got = get("image_d_lists.tpimg", "tp.lists");
    let members = got["columns"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["key"] == "members")
        .unwrap();
    assert_eq!(members["limits"], json!({"capacity": 6, "minimum": 1}));
}

#[test]
fn an_ineligible_target_is_refused_and_the_get_functions_give_the_references() {
    ready();
    let file = |name: &str| {
        let bytes = fixture(name);
        let doc = export(&bytes, true, &Default::default()).unwrap();
        (bytes, doc)
    };
    let (bytes, doc) = file("toypacket/files/image_d_lists.tpimg");
    for (priority, applied) in [(5, true), (0, true), (3, false)] {
        let e = channels_set(
            &doc,
            Some(&bytes),
            "tp.lists",
            5,
            &json!({"priority": priority}),
        )
        .unwrap();
        assert_eq!(e.facts["applied"], applied, "{priority}");
        if !applied {
            assert_eq!(e.facts["findings"][0]["code"], "ineligible-target");
        }
    }
    let column = |got: &Value, key: &str| -> Value {
        got["columns"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["key"] == key)
            .unwrap()["references"]
            .clone()
    };
    let got = channels_get(&doc, Some(&bytes), "tp.lists").unwrap();
    let members = column(&got, "members");
    assert_eq!(members[0]["list"], "tp.channels");
    // the table `tp.channels` declares a name with a substitute (ADR 0048): a member list of plain values has both keys
    assert!(members[0].get("target_key").is_none());
    assert_eq!(
        (&members[0]["name_key"], &members[0]["substitute_key"]),
        (&json!("name"), &json!("freq_khz"))
    );
    let priority = column(&got, "priority");
    assert_eq!(
        (&priority[0]["name_key"], &priority[0]["substitute_key"]),
        (&json!("name"), &json!("freq_khz"))
    );
    let (bytes, doc) = file("toypacket/files/image_d_tagged.tpimg");
    let got = channels_get(&doc, Some(&bytes), "tp.crews").unwrap();
    let crew = column(&got, "crew");
    assert_eq!(crew[0]["tag"], json!({"key": "kind", "value": 0}));
    let (team_bytes, team_doc) = file("toypacket/files/image_d_teams.tpimg");
    let teams = channels_get(&team_doc, Some(&team_bytes), "tp.teams").unwrap();
    assert_eq!(column(&teams, "lead")[0]["none"], json!([255]));
    // `tp.teams` names marks or spots, which declare no name
    for key in ["lead", "members"] {
        let r = &column(&teams, key)[0];
        assert!(
            r.get("name_key").is_none() && r.get("substitute_key").is_none(),
            "{key}"
        );
    }
    assert_eq!(crew[1]["tag"], json!({"key": "kind", "value": 1}));
    assert_eq!(
        (&crew[0]["list"], &crew[1]["list"]),
        (&json!("tp.marks"), &json!("tp.spots"))
    );
    let (bytes, doc) = file("toyclone/files/image_a_basic.tcimg");
    let got = settings_get(&doc, Some(&bytes), Some("scan_list")).unwrap();
    assert_eq!(
        got["settings"][0]["references"],
        json!([{"list": "tc.channels", "base": 0, "none": []}])
    );
}

#[test]
fn export_and_build_pass_the_pack_options() {
    ready();
    let a = blank();
    let b = PackOptions::from([("region".to_owned(), "b".to_owned())]);
    let plain = export(&a, true, &PackOptions::new()).unwrap();
    assert!(plain["channels"][0].get("tx_hz").is_none());
    let doc = export(&a, true, &b).unwrap();
    assert!(doc["channels"][0].get("tx_hz").is_some());
    let tpl = Source::Bytes(a.clone());
    let built = build(&doc, Some(&tpl), None, false, &b).unwrap();
    assert_eq!(built.data, a);
    let e = build(&doc, Some(&tpl), None, false, &PackOptions::new()).unwrap_err();
    assert!(e.message.contains("tx_hz"), "{}", e.message);
    let c = PackOptions::from([("region".to_owned(), "c".to_owned())]);
    let e = export(&a, true, &c).unwrap_err();
    assert_eq!(e.kind, "request");
    assert!(e.message.contains("region"), "{}", e.message);
}

#[test]
fn build_returns_the_rewritten_note_of_a_wrong_load_length_in_both_forms() {
    ready();
    let c = container();
    let mut doc = export(&c, true, &Default::default()).unwrap();
    doc["container"]["load_len"] = json!(9999);
    let want =
        json!([{"code": "rewritten", "path": "container.load_len", "from": 9999, "to": 1734}]);
    let slim = |notes: &Value| -> Value {
        Value::Array(
            notes
                .as_array()
                .unwrap()
                .iter()
                .map(|n| json!({"code": n["code"], "path": n["path"], "from": n["from"], "to": n["to"]}))
                .collect(),
        )
    };
    let tpl = Source::Bytes(c.clone());
    let with = build(&doc, Some(&tpl), None, false, &Default::default()).unwrap();
    assert_eq!(slim(&with.facts["notes"]), want);
    assert_eq!(with.data, c);
    // without a template the redacted secret is replaced by its value
    doc["settings"]["lock_code"] = json!(1234);
    let bare = build(&doc, None, None, false, &Default::default()).unwrap();
    assert_eq!(slim(&bare.facts["notes"]), want);
    assert!(!bare.facts.to_string().contains("1234"));
    // the clean document has none
    let clean = export(&c, true, &Default::default()).unwrap();
    let ok = build(&clean, Some(&tpl), None, false, &Default::default()).unwrap();
    assert_eq!(ok.facts["notes"], json!([]));
}
