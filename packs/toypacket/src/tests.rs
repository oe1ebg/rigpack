//! Unit tests of the toypacket pack: data-free (the images are built here from documents), fast.

use serde_json::{json, Value};

use rigpack_codec::format::walker::At;
use rigpack_codec::secrets::SecretsSource;
use rigpack_codec::{
    ExportMode, ExportOptions, Format, ImportOptions, Kit, Pack, Parsed, Severity,
};

use crate::image::{self, residual_mask, skipped_fields};
use crate::seal::{self, compress, decompress, xor};
use crate::{
    tp_codec, tp_spec, TpContainer, TpImage, TpSealed, CONTAINER, IMAGE, SEALED, TOYPACKET,
};

static KIT: Kit = Kit::new(&[&TOYPACKET]);

fn doc_with(cs: usize, zs: usize, channels: usize) -> Value {
    let names = ["Home", "Tür1", "Air", ""];
    let modes = [json!("FM"), json!("NFM"), json!("AM"), json!(7)];
    let chans: Vec<Value> = (0..channels)
        .map(|i| {
            json!({"freq_khz": 446006 + i, "name": names[i % 4], "mode": modes[i % 4].clone(),
                   "power": i % 4, "dwell_ms": 40 * i})
        })
        .collect();
    json!({
        "header": {"magic": "TPKT", "model_code": "TP1A", "firmware": "1.01"},
        "directory": [
            {"table": "channels", "flags": 0, "record_size": cs},
            {"table": "zones", "flags": 0, "record_size": zs},
            {"table": "settings", "flags": 0, "record_size": 12}],
        "channels": chans,
        "zones": [{"name": "Local", "members": 3, "first_channel": 0, "locked": true, "depth": 2}],
        "settings": {"pin": 7316, "volume": 11, "language": "de", "label": "Base"},
    })
}

fn image_of(cs: usize, zs: usize) -> Vec<u8> {
    image::encode(&tp_codec(), &doc_with(cs, zs, 4)).unwrap()
}

fn plain(p: &Parsed) -> Value {
    p.export(ExportOptions {
        mode: ExportMode::Plain,
    })
    .unwrap()
}

fn lossless(p: &Parsed) -> Value {
    p.export(ExportOptions {
        mode: ExportMode::Lossless,
    })
    .unwrap()
}

fn edit(bytes: &[u8], at: usize, value: &[u8]) -> Vec<u8> {
    let mut b = bytes.to_vec();
    b[at..at + value.len()].copy_from_slice(value);
    b
}

fn container_of(image: &[u8], version: usize) -> Vec<u8> {
    seal::seal(tp_spec(), version, &compress(image), image.len()).unwrap()
}

fn findings(bytes: &[u8]) -> Vec<(String, String, Option<usize>)> {
    KIT.check(bytes)
        .unwrap()
        .findings
        .iter()
        .map(|f| (f.code.clone(), f.rule.clone(), f.offset))
        .collect()
}

#[test]
fn the_pack_is_valid_and_describes_itself() {
    KIT.validate().unwrap();
    assert_eq!(TOYPACKET.id(), "toypacket");
    assert!(TOYPACKET.display_name().contains("synthetic"));
    assert_eq!(TOYPACKET.formats().len(), 7);
    assert!(TOYPACKET.field_types().is_empty());
    assert_eq!(TOYPACKET.check_rules().len(), 4);
    assert!(!tp_spec().formats.iter().any(|f| f.key.contains("proto")));
}

// ------------------------------------------------------------------------------------ run-time tables

#[test]
fn records_of_two_sizes_parse_and_rebuild_byte_for_byte() {
    for (cs, zs) in [(16, 20), (15, 19), (20, 24), (14, 20)] {
        let bytes = image_of(cs, zs);
        let parsed = KIT.parse(&bytes).unwrap();
        assert_eq!(KIT.build(&parsed).unwrap(), bytes, "sizes {cs} {zs}");
        let d = plain(&parsed);
        assert_eq!(d["directory"][0]["record_size"], cs);
        assert_eq!(d["channels"][1]["dwell_ms"].is_null(), cs < 16, "{cs}");
        assert_eq!(d["zones"][0]["depth"].is_null(), zs < 20, "{zs}");
    }
}

#[test]
fn a_field_beyond_the_run_time_size_is_not_decoded_and_its_bytes_are_kept() {
    let codec = tp_codec();
    let mut rec = vec![0u8; 16];
    rec[14] = 0x2A;
    rec[15] = 0x01;
    let mut out = serde_json::Map::new();
    let d = codec
        .decode_record_sized("tp.channel", &rec, 15, At::new(0, "t"), &mut out)
        .unwrap();
    assert_eq!(d.skipped, ["tp.channel.dwell"]);
    assert!(!out.contains_key("dwell_ms") && out.contains_key("power"));
    assert_eq!(
        skipped_fields(tp_spec(), "tp.channel", 15),
        ["tp.channel.dwell"]
    );
    assert!(skipped_fields(tp_spec(), "tp.channel", 16).is_empty());
    // the mask keeps byte 14 (it exists), nothing of the decoded fields, and all bytes behind the spec's record
    let m = residual_mask(&codec, "tp.channel", 15).unwrap();
    assert_eq!((m[13], m[14]), (0, 0xFF));
    assert!(residual_mask(&codec, "tp.channel", 20).unwrap()[16..]
        .iter()
        .all(|&b| b == 0xFF));
    // the kept byte is in the lossless document and comes back
    let mut doc = doc_with(15, 20, 2);
    doc["channels"][0]["unknown_hex"] = json!(format!("{}2a", "00".repeat(14)));
    let bytes = image::encode(&codec, &doc).unwrap();
    let parsed = KIT.parse(&bytes).unwrap();
    assert_eq!(
        lossless(&parsed)["channels"][0]["unknown_hex"],
        doc["channels"][0]["unknown_hex"]
    );
    assert_eq!(KIT.build(&parsed).unwrap(), bytes);
}

#[test]
fn the_regions_tile_the_file_and_the_generic_check_finds_no_structure_error() {
    for (cs, zs, n) in [(16, 20, 4), (15, 19, 2), (20, 24, 0), (16, 20, 1)] {
        let bytes = image::encode(&tp_codec(), &doc_with(cs, zs, n)).unwrap();
        let regions = TpImage.regions(tp_spec(), &bytes).unwrap();
        let mut at = 0;
        for r in &regions {
            assert_eq!(r.offset, at, "{}", r.key);
            at += r.size;
        }
        assert_eq!(at, bytes.len());
        assert!(regions.iter().any(|r| r.key == "tp_image.header"));
        let ch = regions.iter().find(|r| r.key == "tp_image.channels");
        assert_eq!(ch.is_some(), n > 0);
        // the record is kept for every size: readers walk it by the stride of the region
        if let Some(r) = ch {
            assert_eq!(r.record.as_deref(), Some("tp.channel"));
            assert_eq!(r.kind, "decoded");
        }
        assert!(KIT
            .check(&bytes)
            .unwrap()
            .findings
            .iter()
            .all(|f| f.code != "structure"));
    }
    assert!(TpImage
        .regions(tp_spec(), &edit(&image_of(16, 20), 4, b"TP1A")[..40])
        .is_err());
}

#[test]
fn an_enum_violation_in_a_wide_record_image_is_found_by_the_generic_accounting_at_the_run_time_offset(
) {
    // channel 1 of a 20-byte-record image: the mode code (byte 12 of the record) is 5, which the enum does not list
    let bytes = image_of(20, 24);
    assert!(findings(&bytes).is_empty());
    let at = 32 + 3 * 8 + 20 + 12;
    let bad = edit(&bytes, at, &[5]);
    let report = KIT.check(&bad).unwrap();
    let hit: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.code == "value")
        .collect();
    assert_eq!(hit.len(), 1);
    assert_eq!(
        (hit[0].rule.as_str(), hit[0].offset, hit[0].region.as_str()),
        ("field_enum", Some(at), "tp_image.channels")
    );
    assert!(hit[0].message.contains("is not in enum tp.mode"));
}

#[test]
fn a_value_finding_has_the_document_path_of_a_table_entry_or_a_setting() {
    let bytes = image_of(16, 20);
    let paths = |b: &[u8]| -> Vec<Option<String>> {
        KIT.check(b)
            .unwrap()
            .findings
            .iter()
            .filter(|f| f.code == "value")
            .map(|f| f.path.clone())
            .collect()
    };
    assert_eq!(
        paths(&edit(&bytes, 56 + 16 + 12, &[9])),
        [Some("channels.1.mode".to_owned())]
    );
    let st = 56 + 4 * 16 + 20;
    assert_eq!(
        paths(&edit(&bytes, st + 2, &[99])),
        [Some("settings.volume".to_owned())]
    );
}

#[test]
fn names_enums_and_ranges_round_trip_in_both_directions() {
    let bytes = image_of(16, 20);
    let parsed = KIT.parse(&bytes).unwrap();
    let d = plain(&parsed);
    assert_eq!(d["channels"][1]["name"], "Tür1");
    assert_eq!(d["channels"][3]["name"], "");
    assert_eq!(d["channels"][3]["mode"], 7); // a raw code without a name
    assert_eq!(d["channels"][1]["mode"], "NFM");
    assert_eq!(d["channels"][2]["dwell_ms"], 80);
    assert_eq!(d["zones"][0]["name"], "Local");
    assert_eq!(d["settings"]["language"], "de");
    // UTF-16LE on the wire, zero padded; zone names space padded
    let ch = 56;
    assert_eq!(&bytes[ch + 16 + 4..ch + 16 + 8], &[b'T', 0, 0xFC, 0]);
    let zone = ch + 4 * 16;
    assert_eq!(&bytes[zone + 10..zone + 12], &[0x20, 0]);
    // an unknown raw code is kept as a number and written back
    let odd = edit(&bytes, ch + 12, &[5]);
    let p = KIT.parse(&odd).unwrap();
    assert_eq!(plain(&p)["channels"][0]["mode"], 5);
    assert_eq!(KIT.build(&p).unwrap(), odd);
    // a name and a number written from a document, then read again
    let mut doc = doc_with(16, 20, 4);
    doc["channels"][0]["name"] = json!("Ä€");
    doc["channels"][0]["mode"] = json!("AM");
    doc["channels"][0]["dwell_ms"] = json!(5000);
    let back = KIT
        .parse(&image::encode(&tp_codec(), &doc).unwrap())
        .unwrap();
    let b = plain(&back);
    assert_eq!(
        (
            &b["channels"][0]["name"],
            &b["channels"][0]["mode"],
            &b["channels"][0]["dwell_ms"]
        ),
        (&json!("Ä€"), &json!("AM"), &json!(5000))
    );
}

/// The error of the build of the standard document after `spoil`; it must not hold the planted text.
fn planted_error(spoil: impl Fn(&mut Value)) -> String {
    let mut d = doc_with(16, 20, 4);
    spoil(&mut d);
    let e = image::encode(&tp_codec(), &d).unwrap_err();
    let (shown, debug) = (e.to_string(), format!("{e:?}"));
    assert!(
        !shown.contains("ZQXMARK") && !debug.contains("ZQXMARK"),
        "{shown}"
    );
    shown
}

#[test]
fn a_directory_error_names_the_entry_and_never_the_table_name() {
    let shown = planted_error(|d| d["directory"][2]["table"] = json!("ZQXMARK"));
    assert!(shown.contains("directory[2].table"), "{shown}");
    let shown = planted_error(|d| d["directory"][1] = json!({"flags": 0}));
    assert!(shown.contains("directory[1]"), "{shown}");
    let shown = planted_error(|d| d["directory"][2]["record_size"] = json!(0));
    assert!(shown.contains("directory[2]"), "{shown}");
}

#[test]
fn a_table_entry_error_names_the_table_and_the_index_and_never_the_value() {
    let shown = planted_error(|d| d["channels"][3]["mode"] = json!("ZQXMARK"));
    assert!(shown.contains("channels[3]"), "{shown}");
    let shown = planted_error(|d| d["channels"][3]["unknown_hex"] = json!("ZQXMARK"));
    assert!(shown.contains("channels[3]"), "{shown}");
}

#[test]
fn an_unknown_firmware_version_is_a_finding_without_the_version() {
    let mut d = doc_with(16, 20, 4);
    d["header"]["firmware"] = json!("9.9");
    let bytes = image::encode(&tp_codec(), &d).unwrap();
    let report = KIT.check(&bytes).unwrap();
    let f = report
        .findings
        .iter()
        .find(|f| f.code == "unknown-version")
        .expect("a finding");
    assert!(f.message.contains("firmware"), "{}", f.message);
    assert!(!f.message.contains("9.9"), "{}", f.message);
    // a known version passes
    let known = image_of(16, 20);
    assert!(!findings(&known).iter().any(|f| f.0 == "unknown-version"));
}

#[test]
fn documents_that_cannot_be_built_are_refused() {
    let codec = tp_codec();
    type Spoil = Box<dyn Fn(&mut Value)>;
    let cases: Vec<(&str, Spoil)> = vec![
        (
            "no header",
            Box::new(|d| {
                d.as_object_mut().unwrap().remove("header");
            }),
        ),
        (
            "directory not a list",
            Box::new(|d| d["directory"] = json!(5)),
        ),
        (
            "entry without table",
            Box::new(|d| d["directory"][0] = json!({"flags": 0})),
        ),
        (
            "unknown table",
            Box::new(|d| d["directory"][0]["table"] = json!("nope")),
        ),
        (
            "zero record size",
            Box::new(|d| d["directory"][0]["record_size"] = json!(0)),
        ),
        (
            "no table section",
            Box::new(|d| {
                d.as_object_mut().unwrap().remove("zones");
            }),
        ),
        ("table not a list", Box::new(|d| d["zones"] = json!("x"))),
        (
            "bad residual",
            Box::new(|d| d["channels"][0]["unknown_hex"] = json!("zz")),
        ),
        (
            "value out of the field",
            Box::new(|d| d["channels"][0]["power"] = json!(300)),
        ),
    ];
    for (what, f) in cases {
        let mut d = doc_with(16, 20, 4);
        f(&mut d);
        assert!(image::encode(&codec, &d).is_err(), "{what}");
    }
}

#[test]
fn a_secret_is_redacted_and_comes_back_from_each_source() {
    let bytes = image_of(16, 20);
    let parsed = KIT.parse(&bytes).unwrap();
    let doc = lossless(&parsed);
    assert_eq!(doc["settings"]["pin"], json!({"redacted": true}));
    assert!(!plain(&parsed).to_string().contains("7316"));
    let sec = parsed.secrets_document().unwrap();
    let with = |s| {
        KIT.import(
            &doc,
            &ImportOptions {
                secrets: s,
                ..ImportOptions::default()
            },
        )
    };
    assert_eq!(with(SecretsSource::Document(sec)).unwrap(), bytes);
    assert_eq!(
        with(SecretsSource::Original(parsed.secrets())).unwrap(),
        bytes
    );
    let e = with(SecretsSource::Refuse).unwrap_err().to_string();
    assert!(e.contains("redacted") && !e.contains("7316"));
}

// ------------------------------------------------------------------------------------ compression and key

#[test]
fn the_run_length_scheme_has_one_canonical_encoding_and_reads_any_stream() {
    let mut data = vec![7u8; 3];
    data.extend([1, 2, 3, 3, 4]);
    data.extend(vec![9u8; 200]);
    data.extend((0..300).map(|i| (i % 251) as u8 ^ 0x55));
    let s = compress(&data);
    assert_eq!(decompress(&s, data.len()).unwrap(), data);
    // 7 7 7 is a repeat, 1 2 3 3 4 literal, the run of 200 is 129 + 71, then literals of at most 128
    assert_eq!(&s[..2], &[0x80, 7]);
    assert_eq!(&s[2..8], &[4, 1, 2, 3, 3, 4]);
    assert_eq!(&s[8..12], &[0x80 + 126, 9, 0x80 + 68, 9]);
    assert_eq!(s[12], 127);
    // two equal bytes are literal, three are a repeat; 129 equal bytes are one token, 130 are two
    assert_eq!(compress(&[5, 5]), [1, 5, 5]);
    assert_eq!(compress(&[5, 5, 5]), [0x80, 5]);
    assert_eq!(compress(&[5; 129]), [0xFE, 5]);
    assert_eq!(compress(&[5; 130]), [0xFE, 5, 0, 5]);
    assert_eq!(compress(&[]), Vec::<u8>::new());
    // a valid stream that is not canonical is still read
    let loose = [2u8, 5, 5, 5];
    assert_eq!(decompress(&loose, 3).unwrap(), [5, 5, 5]);
    assert_ne!(compress(&[5, 5, 5]), loose);
}

#[test]
fn a_bad_stream_is_an_error_with_an_offset() {
    for (stream, want, at) in [
        (vec![0xFFu8, 1], 1usize, 0usize),
        (vec![3, 1, 2], 4, 0), // a literal of 4 bytes runs past the end
        (vec![0x80], 3, 0),    // a repeat without its byte
        (vec![0x80, 1], 2, 0), // more than wanted
        (vec![1, 1, 1], 1, 0), // a literal too long
        (vec![0, 1], 2, 2),    // fewer than wanted
    ] {
        let (got, msg) = decompress(&stream, want).unwrap_err();
        assert_eq!(got, at, "{stream:?}: {msg}");
    }
}

#[test]
fn the_body_is_obfuscated_and_the_key_applied_twice_is_the_identity() {
    let key = seal::key(tp_spec()).unwrap();
    assert_eq!(key.len(), 5);
    let image = image_of(16, 20);
    let stream = compress(&image);
    let sealed = seal::seal(tp_spec(), 1, &stream, image.len()).unwrap();
    let body = &sealed[seal::header_size(tp_spec())..];
    assert_ne!(body, stream.as_slice());
    assert_eq!(xor(body, &key), stream);
    assert_eq!(xor(&xor(&stream, &key), &key), stream);
}

fn byte_sum(bytes: &[u8]) -> u16 {
    bytes
        .iter()
        .fold(0u16, |a, &b| a.wrapping_add(u16::from(b)))
}

#[test]
fn the_stored_sum_is_the_body_sum_plus_the_declared_suffix() {
    let image = image_of(16, 20);
    let c = container_of(&image, 1);
    let head = seal::header_size(tp_spec());
    let decl = &tp_spec().format(CONTAINER).unwrap().checksums[0];
    // the suffix is a fact of the spec; this test adds it by hand
    let suffix =
        rigpack_codec::format::walker::from_hex(decl.suffix_hex.as_deref().unwrap()).unwrap();
    assert_eq!(suffix.len(), 3);
    let want = byte_sum(&c[head..]).wrapping_add(byte_sum(&suffix));
    assert_eq!(u16::from_le_bytes([c[14], c[15]]), want);
    assert_ne!(want, byte_sum(&c[head..]));
    // a container whose sum covers only the body fails to unseal at the checksum offset, and check says so
    let mut old = c.clone();
    old[14..16].copy_from_slice(&byte_sum(&c[head..]).to_le_bytes());
    let e = seal::unseal(tp_spec(), &old).unwrap_err();
    let l = e.location().unwrap();
    assert_eq!((l.offset, l.region.as_str()), (14, "tp_container.header"));
    assert_eq!(
        findings(&old),
        [("tp-checksum".to_owned(), "tp_checksum".to_owned(), Some(14))]
    );
}

// ------------------------------------------------------------------------------------ the container

#[test]
fn a_container_rebuilds_byte_for_byte_and_embeds_the_image() {
    let image = image_of(20, 24);
    let c = container_of(&image, 2);
    let parsed = KIT.parse(&c).unwrap();
    assert_eq!(parsed.detected().format, CONTAINER);
    assert_eq!(KIT.build(&parsed).unwrap(), c);
    assert_eq!(seal::unseal(tp_spec(), &c).unwrap().image, image);
    let d = lossless(&parsed);
    assert_eq!(d["container"], json!({"magic": "TPKC", "version": 2}));
    // an export imports to the same container
    let again = KIT
        .import(
            &d,
            &ImportOptions {
                secrets: SecretsSource::Original(parsed.secrets()),
                ..ImportOptions::default()
            },
        )
        .unwrap();
    assert_eq!(again, c);
    // the views: the file and the embedded image with the run-time regions
    let views = KIT.views(&parsed).unwrap();
    assert_eq!(views.len(), 2);
    assert_eq!(views[0].format, CONTAINER);
    assert_eq!(views[1].format, IMAGE);
    assert_eq!(views[1].bytes.as_ref(), image.as_slice());
    let keys: Vec<_> = views[1]
        .regions
        .as_ref()
        .unwrap()
        .iter()
        .map(|r| r.key.as_str())
        .collect();
    assert!(keys.contains(&"tp_image.channels") && keys.contains(&"tp_image.zones"));
}

#[test]
fn a_valid_but_non_canonical_body_keeps_its_stream() {
    let image = image_of(16, 20);
    let mut literal = Vec::new();
    for chunk in image.chunks(128) {
        literal.push((chunk.len() - 1) as u8);
        literal.extend(chunk);
    }
    assert_ne!(literal, compress(&image));
    let c = seal::seal(tp_spec(), 1, &literal, image.len()).unwrap();
    let parsed = KIT.parse(&c).unwrap();
    assert_eq!(KIT.build(&parsed).unwrap(), c);
    assert!(!seal::unseal(tp_spec(), &c).unwrap().canonical);
    assert!(lossless(&parsed)["container"]["stream_hex"].is_string());
    assert!(plain(&parsed)["container"].get("stream_hex").is_none());
    // a stream of the document that does not decode to its image
    let mut d = lossless(&parsed);
    d["container"]["stream_hex"] = json!("00ff");
    let o = ImportOptions {
        secrets: SecretsSource::Original(parsed.secrets()),
        ..ImportOptions::default()
    };
    assert!(KIT.import(&d, &o).is_err());
    d["container"]["stream_hex"] = json!("not hex");
    assert!(KIT.import(&d, &o).is_err());
    d["container"].as_object_mut().unwrap().remove("version");
    assert!(KIT.import(&d, &o).is_err());
}

#[test]
fn a_damaged_container_is_an_error_with_an_offset_and_a_region_and_never_a_panic() {
    let image = image_of(16, 20);
    let stream = compress(&image);
    let head = seal::header_size(tp_spec());
    let good = container_of(&image, 1);
    let mut bad_sum = good.clone();
    bad_sum[14] ^= 1;
    let truncated_body =
        seal::seal(tp_spec(), 1, &stream[..stream.len() - 1], image.len()).unwrap();
    let mut bad_run = stream.clone();
    bad_run[0] = 0xFF;
    let bad_run = seal::seal(tp_spec(), 1, &bad_run, image.len()).unwrap();
    let wrong_len = seal::seal(tp_spec(), 1, &stream, image.len() + 1).unwrap();
    let short_len = {
        let mut c = good.clone();
        c.truncate(head + 3);
        c
    };
    for (what, bytes, offset) in [
        ("checksum", bad_sum, 14),
        (
            "truncated body",
            truncated_body,
            head + decompress(&stream[..stream.len() - 1], image.len())
                .unwrap_err()
                .0,
        ),
        ("bad run length", bad_run, head),
        ("image length", wrong_len, head + stream.len()),
        ("body length", short_len, head),
    ] {
        let e = seal::unseal(tp_spec(), &bytes).unwrap_err();
        let l = e.location().unwrap_or_else(|| panic!("{what}: {e}"));
        assert_eq!(
            (l.offset, l.region.starts_with("tp_container")),
            (offset, true),
            "{what}: {e}"
        );
    }
    assert!(seal::unseal(tp_spec(), &good[..5]).is_err());
    assert!(KIT.parse(&good[..5]).is_err());
    // an embedded image that is not one is a parse error, too
    let junk = seal::seal(tp_spec(), 1, &compress(&[9u8; 40]), 40).unwrap();
    assert!(TpContainer
        .parse(TpContainer.detect(&junk).unwrap(), &junk)
        .is_err());
}

// ------------------------------------------------------------------------------------ the sealed image (F30)

fn options_of(parsed: &Parsed) -> ImportOptions {
    ImportOptions {
        secrets: SecretsSource::Original(parsed.secrets()),
        ..ImportOptions::default()
    }
}

fn sealed_of(image: &[u8], unit: u64, mode: u64) -> Vec<u8> {
    let container = json!({"magic": "TPKS", "unit": unit, "mode": mode});
    seal::seal_image(&tp_codec(), &container, image).unwrap()
}

#[test]
fn the_sealed_header_sum_is_the_u8_sum_of_its_declared_range() {
    let image = image_of(16, 20);
    let bytes = sealed_of(&image, 0x1234, 1);
    let decl = &tp_spec().format(SEALED).unwrap().checksums[0];
    assert_eq!((decl.kind.as_str(), decl.length), ("sum8", Some(7)));
    let sum = bytes[..7].iter().fold(0u8, |a, &b| a.wrapping_add(b));
    assert_eq!(bytes[7], sum);
    assert_eq!(&bytes[8..], image.as_slice());
    // a larger sum wraps around 255
    let big = sealed_of(&image, 0xFFFF, 0xFF);
    assert_eq!(big[7], big[..7].iter().fold(0u8, |a, &b| a.wrapping_add(b)));
    assert!(big[..7].iter().map(|&b| u32::from(b)).sum::<u32>() > 255);
    assert!(findings(&bytes).is_empty());
}

#[test]
fn a_sealed_file_parses_and_builds_byte_for_byte_and_a_header_edit_gets_a_new_sum() {
    let bytes = sealed_of(&image_of(16, 20), 0x1234, 1);
    let parsed = KIT.parse(&bytes).unwrap();
    assert_eq!(parsed.detected().format, SEALED);
    assert_eq!(KIT.build(&parsed).unwrap(), bytes);
    let d = plain(&parsed);
    assert_eq!(
        d["container"],
        json!({"magic": "TPKS", "unit": 0x1234, "mode": 1})
    );
    // the lossless document is the same bytes after an import
    let doc = lossless(&parsed);
    let again = KIT.import(&doc, &options_of(&parsed)).unwrap();
    assert_eq!(again, bytes);
    // an edit inside the header range: the build writes the sum that verifies
    let mut doc = lossless(&parsed);
    doc["container"]["unit"] = json!(0x4321);
    let edited = KIT.import(&doc, &options_of(&parsed)).unwrap();
    assert_ne!(edited, bytes);
    assert_eq!(&edited[4..6], &[0x43, 0x21]);
    let views = KIT.views(&parsed).unwrap();
    assert_eq!(
        (
            views[0].format.as_str(),
            views[1].format.as_str(),
            views[1].base
        ),
        (SEALED, IMAGE, 8)
    );
    assert!(seal::unseal_image(tp_spec(), &edited).is_ok());
    assert!(findings(&edited).is_empty());
}

#[test]
fn a_sealed_file_with_a_wrong_sum_is_refused_with_the_offset_and_the_region() {
    let bytes = sealed_of(&image_of(16, 20), 7, 2);
    let bad = edit(&bytes, 7, &[bytes[7] ^ 0xFF]);
    let e = seal::unseal_image(tp_spec(), &bad).unwrap_err();
    let l = e.location().unwrap();
    assert_eq!((l.offset, l.region.as_str()), (7, "tp_sealed.header"));
    assert!(KIT.parse(&bad).is_err());
    // the check reports a structure finding at the stored sum
    assert_eq!(
        findings(&bad),
        vec![("structure".to_owned(), "tp_sealed".to_owned(), Some(7))]
    );
    // a file that ends inside the header
    assert!(seal::unseal_image(tp_spec(), &bytes[..5]).is_err());
}

#[test]
fn only_the_sealed_format_detects_a_sealed_file() {
    let image = image_of(16, 20);
    let bytes = sealed_of(&image, 3, 0);
    assert!(TpSealed.detect(&bytes).is_some());
    assert!(TpImage.detect(&bytes).is_none() && TpContainer.detect(&bytes).is_none());
    assert!(TpSealed.detect(&image).is_none());
    assert!(TpSealed.detect(&container_of(&image, 1)).is_none());
    assert!(TpSealed.detect(&bytes[..bytes.len() - 1]).is_none());
    assert!(TpSealed.detect(&bytes[..8]).is_none());
    assert!(TpSealed.identify_loose(&bytes[..6]));
    assert_eq!(KIT.detect(&bytes).unwrap().1.key(), SEALED);
}

// ------------------------------------------------------------------------------------ detection

#[test]
fn detection_is_by_content_and_sane() {
    let bytes = image_of(16, 20);
    assert!(TpImage.detect(&bytes).is_some());
    assert!(TpImage.identify_loose(&bytes[..10]));
    assert!(TpImage.detect(&bytes[..bytes.len() - 1]).is_none());
    assert!(TpImage.detect(&edit(&bytes, 0, b"XXXX")).is_none());
    assert!(TpImage.detect(&edit(&bytes, 4, b"T P ")).is_none());
    assert!(TpImage.detect(&edit(&bytes, 16, &[200, 0])).is_none()); // the directory runs past the file
    assert!(TpImage.detect(&bytes[..3]).is_none());
    let c = container_of(&bytes, 1);
    assert!(TpContainer.detect(&c).is_some() && TpImage.detect(&c).is_none());
    assert!(TpContainer.detect(&c[..c.len() - 1]).is_none());
    assert!(TpContainer.identify_loose(&c[..6]));
    assert!(TpImage.parse(TpContainer.detect(&c).unwrap(), &c).is_err());
    assert!(TpContainer
        .parse(TpImage.detect(&bytes).unwrap(), &bytes)
        .is_err());
    let (_, f, d) = KIT.detect(&bytes).unwrap();
    assert_eq!((f.key(), d.model.as_deref()), (IMAGE, Some("TP1A")));
    assert!(KIT.check(b"nothing like it").is_err());
}

// ------------------------------------------------------------------------------------ checks

#[test]
fn a_clean_image_and_container_have_no_findings() {
    let bytes = image_of(16, 20);
    assert!(findings(&bytes).is_empty());
    assert!(findings(&image_of(15, 19)).is_empty());
    assert!(findings(&container_of(&bytes, 2)).is_empty());
}

#[test]
fn the_directory_rule_names_each_kind_of_problem() {
    let bytes = image_of(16, 20);
    let l = image::read_layout(tp_spec(), &bytes).unwrap();
    let (e0, e1, e2) = (l.entries[0].at, l.entries[1].at, l.entries[2].at);
    let word = |v: usize| (v as u16).to_le_bytes();
    let tp = |code: &str, rule: &str, at: usize| (code.to_owned(), rule.to_owned(), Some(at));
    let off = |e: usize, v: usize| edit(&bytes, e + 2, &word(v));
    let cases = vec![
        (
            "overlap",
            off(e2, l.entries[2].offset - 4),
            vec![tp("tp-directory", "tp_directory", e2 + 2)],
        ),
        (
            "outside",
            off(e2, 0xF000),
            vec![tp("tp-directory", "tp_directory", e2 + 2)],
        ),
        (
            "gap",
            off(e0, l.entries[0].offset + 4),
            vec![
                tp("tp-directory", "tp_directory", e0 + 2),
                tp("tp-directory", "tp_directory", e1 + 2),
            ],
        ),
        (
            "unknown table",
            edit(&bytes, e0, &[10]),
            vec![tp("tp-directory", "tp_directory", e0)],
        ),
        (
            "twice",
            edit(&bytes, e1, &[1]),
            vec![tp("tp-directory", "tp_directory", e1)],
        ),
        (
            "zero size",
            edit(&bytes, e0 + 4, &[0, 0]),
            vec![
                tp("tp-directory", "tp_directory", e0 + 4),
                tp("tp-directory", "tp_directory", e1 + 2),
            ],
        ),
        (
            "settings count",
            edit(&bytes, e2 + 6, &[2, 0]),
            vec![tp("tp-directory", "tp_directory", e2 + 6)],
        ),
    ];
    for (what, b, want) in cases {
        let got = findings(&b);
        assert_eq!(got, want, "{what}");
    }
    // the entries are fine but the tables end early: the image is longer than they say
    let short = edit(&bytes, e1 + 6, &[0, 0]);
    let got = findings(&short);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, "tp-directory");
    assert!(TpImage.regions(tp_spec(), &short).is_err());
}

#[test]
fn the_size_rule_and_the_header_errors() {
    let bytes = image_of(16, 20);
    let n = bytes.len();
    let st = |code: &str, at: usize| (code.to_owned(), "size".to_owned(), Some(at));
    assert_eq!(findings(&bytes[..n - 10]), [st("structure", n - 10)]);
    assert_eq!(
        findings(&[bytes.clone(), vec![0; 5]].concat()),
        [st("structure", n)]
    );
    assert_eq!(findings(&bytes[..20]), [st("structure", 20)]); // inside the header
    assert_eq!(findings(&bytes[..40]), [st("structure", 40)]); // inside the directory
    assert!(image::read_layout(tp_spec(), &bytes[..10]).is_err());
    assert!(image::sound_layout(tp_spec(), &[bytes.clone(), vec![0]].concat()).is_err());
}

#[test]
fn zero_ranges_versions_enums_and_ranges_are_checked() {
    let bytes = image_of(16, 20);
    let tp = |code: &str, rule: &str, at: usize| (code.to_owned(), rule.to_owned(), Some(at));
    assert_eq!(
        findings(&edit(&bytes, 25, &[1])),
        [tp("unknown-bytes", "zero_range_nonzero", 25)]
    );
    assert_eq!(
        findings(&edit(&bytes, 8, b"9.99    ")),
        [tp("unknown-version", "known_version", 8)]
    );
    assert_eq!(
        findings(&edit(&bytes, 56 + 16 + 12, &[9])),
        [tp("value", "field_enum", 56 + 16 + 12)]
    );
    let st = 56 + 4 * 16 + 20;
    assert_eq!(
        findings(&edit(&bytes, st + 2, &[99])),
        [tp("value", "field_range", st + 2)]
    );
    // dwell above its range: raw 600 is 6000 ms
    assert_eq!(
        findings(&edit(&bytes, 56 + 14, &600u16.to_le_bytes())),
        [tp("value", "field_range", 56 + 14)]
    );
    // a model that is not listed or not verified: warnings
    let r = KIT.check(&edit(&bytes, 4, b"TP9Z")).unwrap();
    assert_eq!(
        (r.findings[0].code.as_str(), r.findings[0].severity),
        ("unknown-model", Severity::Warning)
    );
    let r = KIT.check(&edit(&bytes, 4, b"TP1C")).unwrap();
    assert_eq!(r.findings[0].code, "unverified-model");
    assert!(r.ok());
}

#[test]
fn the_container_rules_report_the_checksum_the_stream_and_the_embedded_image() {
    let image = image_of(16, 20);
    let c = container_of(&image, 1);
    let tp = |code: &str, rule: &str, at: usize| (code.to_owned(), rule.to_owned(), Some(at));
    let mut sum = c.clone();
    sum[14] ^= 0xFF;
    assert_eq!(findings(&sum), [tp("tp-checksum", "tp_checksum", 14)]);
    assert_eq!(
        findings(&edit(&c, 4, &[9, 0])),
        [tp("unknown-version", "known_version", 4)]
    );
    assert_eq!(
        findings(&c[..c.len() - 3]),
        [tp("structure", "tp_container", c.len() - 3)]
    );
    let mut stream = compress(&image);
    stream[0] = 0xFF;
    let bad = seal::seal(tp_spec(), 1, &stream, image.len()).unwrap();
    assert_eq!(findings(&bad), [tp("structure", "tp_container", 16)]);
    // a finding in the embedded image has an offset inside the image
    let inner = container_of(&edit(&image, 25, &[1]), 1);
    assert_eq!(
        findings(&inner),
        [tp("unknown-bytes", "zero_range_nonzero", 25)]
    );
    // a document is checked, too
    let parsed = KIT.parse(&image).unwrap();
    let text = serde_json::to_vec(&plain(&parsed)).unwrap();
    assert!(KIT.check(&text).unwrap().findings.is_empty());
}

#[test]
fn a_diff_of_two_images_lists_the_edit() {
    let a = image_of(16, 20);
    let mut d = doc_with(16, 20, 4);
    d["channels"][1]["name"] = json!("Tür2");
    let b = image::encode(&tp_codec(), &d).unwrap();
    let (pa, pb) = (KIT.parse(&a).unwrap(), KIT.parse(&b).unwrap());
    let r = KIT.diff(&pa, &pb, &Default::default()).unwrap();
    assert_eq!(r.named.len(), 1, "{:?}", r.named);
    assert!(r.ranges.is_empty());
}

// ---------------------------------------------------------------------------------------------- table edits (R21)

use rigpack_codec::edit::{Edit, EditOutcome};

/// An image with the two edit tables: three channels, a zone on channel 2, two lists and the index.
fn edit_image() -> Parsed {
    let list = |id: u8, name: &str| {
        json!({"id": id, "name": name, "members": [1, 3], "priority": 3, "size": 2, "size_copy": 2,
               "first_member": 1, "priority_is_first": false, "in_use": id == 9})
    };
    let mut doc = doc_with(16, 20, 3);
    doc["zones"][0]["first_channel"] = json!(2);
    doc["directory"] = json!([
        {"table": "channels", "flags": 0, "record_size": 16},
        {"table": "zones", "flags": 0, "record_size": 20},
        {"table": "settings", "flags": 0, "record_size": 12},
        {"table": "lists", "flags": 0, "record_size": 21},
        {"table": "index", "flags": 0, "record_size": 27}]);
    doc["lists"] = json!([list(4, "Bb"), list(9, "Dd")]);
    doc["index"] = json!({"slots": [1, 2, 3, 0, 0, 0, 0, 0], "home": 255, "home_list": 9, "band_low": [],
        "band_mid": [], "band_high": [0, 1, 2], "band_any": [0, 1, 2], "channel_total": 3});
    for (i, e) in doc["channels"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .enumerate()
    {
        e["index"] = json!(i);
    }
    for (i, e) in doc["lists"].as_array_mut().unwrap().iter_mut().enumerate() {
        e["index"] = json!(i);
    }
    doc["zones"][0]["index"] = json!(0);
    let bytes = image::encode(&tp_codec(), &doc).unwrap();
    KIT.parse(&bytes).unwrap()
}

fn refused(p: &Parsed, edits: &[Edit]) -> Vec<rigpack_codec::Finding> {
    match KIT.edit(p, edits).unwrap() {
        EditOutcome::Refused(f) => f,
        EditOutcome::Applied(_) => panic!("the edit was applied"),
    }
}

fn request_error(p: &Parsed, edits: &[Edit]) -> String {
    match KIT.edit(p, edits) {
        Err(rigpack_spec::Error::Request(m)) => m,
        other => panic!("{edits:?}: {other:?}"),
    }
}

fn delete_channel(index: usize) -> Edit {
    Edit::Delete {
        table: "tp.channels".into(),
        index,
    }
}

#[test]
fn an_empty_edit_list_gives_the_input_and_a_refused_edit_changes_nothing() {
    let p = edit_image();
    let before = p.bytes().to_vec();
    let EditOutcome::Applied(a) = KIT.edit(&p, &[]).unwrap() else {
        panic!("applied");
    };
    assert_eq!(a.bytes, before);
    refused(&p, &[delete_channel(2)]);
    assert_eq!(p.bytes(), before);
}

#[test]
fn a_delete_of_a_channel_a_zone_names_is_refused_at_the_zone_field() {
    let f = refused(&edit_image(), &[delete_channel(2)]);
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].code, "dangling-reference");
    assert_eq!(
        (f[0].offset, f[0].region.as_str()),
        (Some(32 + 5 * 8 + 3 * 16 + 17), "tp_image.zones")
    );
    assert_eq!(f[0].path.as_deref(), Some("zones.0.first_channel"));
}

#[test]
fn a_delete_below_min_live_is_refused_at_the_table() {
    let p = edit_image();
    let f = refused(
        &p,
        &[delete_channel(0), delete_channel(0), delete_channel(0)],
    );
    assert_eq!(f[0].code, "min-live");
    assert_eq!(
        (f[0].offset, f[0].region.as_str()),
        (Some(32 + 5 * 8), "tp_image.channels")
    );
}

#[test]
fn an_id_table_gives_the_smallest_unused_id_and_refuses_a_duplicate_and_a_move() {
    let p = edit_image();
    let mut e = lossless(&p)["lists"][0].clone();
    e.as_object_mut().unwrap().remove("id");
    e["name"] = json!("Aa");
    // the copy is a new entry: it may not name the ineligible channels of the source (ADR 0046)
    e["priority"] = json!(0);
    e["members"] = json!([2]);
    let outcome = KIT
        .edit(
            &p,
            &[Edit::Add {
                table: "tp.lists".into(),
                at: None,
                entry: e.clone(),
            }],
        )
        .unwrap();
    let a = match outcome {
        EditOutcome::Applied(a) => a,
        EditOutcome::Refused(f) => panic!("{f:?}"),
    };
    assert_eq!(
        a.document["lists"][0]["id"], 1,
        "above the none value 0, unused"
    );
    assert_eq!(a.document["lists"][0]["name"], "Aa", "sorted by name");
    assert_eq!(a.document["index"]["home_list"], 9, "ids do not change");
    e["id"] = json!(4);
    let m = request_error(
        &p,
        &[Edit::Add {
            table: "tp.lists".into(),
            at: None,
            entry: e,
        }],
    );
    assert!(
        m.contains("tp.lists") && m.contains("already in use"),
        "{m}"
    );
    let m = request_error(
        &p,
        &[Edit::Move {
            table: "tp.lists".into(),
            from: 0,
            to: 1,
        }],
    );
    assert!(m.contains("tp.lists") && m.contains("sorted"), "{m}");
}

#[test]
fn no_error_or_finding_of_an_edit_holds_a_secret() {
    let p = edit_image();
    let pin = "7316";
    let mut seen = vec![request_error(&p, &[delete_channel(9)])];
    seen.push(request_error(
        &p,
        &[Edit::Add {
            table: "tp.channels".into(),
            at: None,
            entry: json!({"freq_khz": 1}),
        }],
    ));
    seen.extend(
        refused(&p, &[delete_channel(2)])
            .into_iter()
            .map(|f| f.message),
    );
    assert!(seen.iter().all(|m| !m.contains(pin)), "{seen:?}");
}

#[test]
fn the_expected_identity_of_a_model_code_has_the_plan_size_and_no_firmware() {
    let i = crate::driver::expected_identity("TP1A").unwrap();
    assert_eq!(i.model, "TP1A");
    assert_eq!(i.firmware, "");
    assert!(i.size > 0);
    assert_eq!(crate::driver::expected_identity("TP9Z"), None);
}

// ---------------------------------------------------------------------------------------------- dependency rules (F33)

mod dependencies {
    use rigpack_codec::edit_api::{channels_get, channels_set, settings_get, settings_set};

    use super::*;

    fn lossless_doc(p: &Parsed) -> Value {
        lossless(p)
    }

    fn again(o: &rigpack_codec::edit_api::Outcome) -> Parsed {
        KIT.parse(o.bytes.as_ref().expect("bytes")).unwrap()
    }

    fn set(p: &Parsed, slot: i64, values: Value) -> rigpack_codec::edit_api::ChannelsSet {
        channels_set(&KIT, p, "tp.channels", slot, &values).unwrap()
    }

    #[test]
    fn a_changed_locked_field_is_refused_with_one_finding_and_nothing_changes() {
        let p = edit_image();
        let before = lossless_doc(&p);
        let r = set(&p, 2, json!({"dwell_ms": 100}));
        assert!(!r.outcome.applied);
        assert!(r.outcome.document.is_none() && r.outcome.bytes.is_none());
        assert!(r.effects.is_empty());
        assert_eq!(r.outcome.findings.len(), 1);
        let f = &r.outcome.findings[0];
        assert_eq!(f.code, "field-not-editable");
        assert_eq!(f.region, "tp_image.channels");
        assert!(f.message.contains("dwell_ms") && f.message.contains("mode"));
        assert!(!f.message.contains("100") && !f.message.contains("AM"));
        assert_eq!(lossless_doc(&p), before);
    }

    #[test]
    fn a_locked_field_re_sent_with_its_value_is_not_refused() {
        let p = edit_image();
        let r = set(&p, 2, json!({"dwell_ms": 80}));
        assert!(r.outcome.applied, "{:?}", r.outcome.findings);
        assert!(r.changed.is_empty());
    }

    #[test]
    fn the_condition_field_and_the_dependent_field_change_together() {
        let p = edit_image();
        let r = set(&p, 2, json!({"mode": "FM", "dwell_ms": 100}));
        assert!(r.outcome.applied, "{:?}", r.outcome.findings);
        assert!(r.effects.is_empty());
        let g = channels_get(&KIT, &again(&r.outcome), "tp.channels").unwrap();
        assert_eq!(g.entries[2]["dwell_ms"], 100);
        assert!(g.locked.is_empty());
    }

    #[test]
    fn a_created_entry_with_a_locked_field_that_differs_from_its_default_is_refused() {
        let p = edit_image();
        let values =
            json!({"freq_khz": 433000, "name": "New", "mode": "AM", "power": 1, "dwell_ms": 100});
        let r = set(&p, 3, values);
        assert!(!r.outcome.applied && r.created);
        assert_eq!(r.outcome.findings[0].code, "field-not-editable");
        // the default dwell (0) of a locked field is accepted
        let values =
            json!({"freq_khz": 433000, "name": "New", "mode": "AM", "power": 1, "dwell_ms": 0});
        let r = set(&p, 3, values);
        assert!(r.outcome.applied, "{:?}", r.outcome.findings);
    }

    #[test]
    fn a_change_that_fires_a_set_and_a_reset_equals_the_same_edit_by_hand() {
        let p = edit_image();
        // channel 1 is NFM with power 1 and dwell 40: give it power 3 and dwell 60 first
        let first = set(&p, 1, json!({"power": 3, "dwell_ms": 60}));
        let p = again(&first.outcome);
        let r = set(&p, 1, json!({"mode": "AM"}));
        assert!(r.outcome.applied, "{:?}", r.outcome.findings);
        // by hand: the dwell is locked once the mode is AM, so the target fields are set first
        let by_hand = set(&p, 1, json!({"power": 1, "dwell_ms": 0}));
        let by_hand = set(&again(&by_hand.outcome), 1, json!({"mode": "AM"}));
        assert!(by_hand.effects.is_empty());
        assert_eq!(r.outcome.bytes, by_hand.outcome.bytes);
        assert_eq!(r.effects.len(), 2);
        let e = serde_json::to_value(&r.effects).unwrap();
        assert_eq!(
            e,
            json!([
                {"target": "power", "action": "set", "old": 3, "new": 1, "cause": "mode"},
                {"target": "dwell_ms", "action": "reset", "old": 60, "new": 0, "cause": "mode"}
            ])
        );
        assert!(
            r.changed.contains(&"power".to_owned()) && r.changed.contains(&"dwell_ms".to_owned())
        );
    }

    #[test]
    fn a_side_effect_whose_comparison_does_not_match_is_not_applied() {
        let p = edit_image();
        let r = set(&p, 0, json!({"mode": "NFM"}));
        assert!(r.outcome.applied);
        assert!(r.effects.is_empty());
    }

    #[test]
    fn a_requested_value_for_a_target_overrides_the_side_effect() {
        let p = edit_image();
        let r = set(&p, 1, json!({"mode": "AM", "power": 3}));
        assert!(r.outcome.applied, "{:?}", r.outcome.findings);
        let targets: Vec<&str> = r.effects.iter().map(|e| e.target.as_str()).collect();
        assert_eq!(targets, ["dwell_ms"]);
        let g = channels_get(&KIT, &again(&r.outcome), "tp.channels").unwrap();
        assert_eq!(g.entries[1]["power"], 3);
    }

    #[test]
    fn channels_get_lists_the_locked_fields_and_the_columns_say_what_a_rule_says() {
        let p = edit_image();
        let g = channels_get(&KIT, &p, "tp.channels").unwrap();
        assert_eq!(g.locked.len(), 1);
        assert_eq!(
            (
                g.locked[0].slot,
                g.locked[0].key.as_str(),
                g.locked[0].blocked_by.as_str()
            ),
            (2, "dwell_ms", "mode")
        );
        let col = |k: &str| g.columns.iter().find(|c| c.key == k).unwrap();
        let free = col("freq_khz");
        assert!(free.editable && free.blocked_by.is_none());
        assert!(free.condition.is_none() && free.effects.is_empty());
        let dwell = col("dwell_ms");
        assert!(dwell.editable);
        let c = dwell.condition.as_ref().unwrap();
        assert_eq!((c.field.as_str(), c.comparison.op.as_str()), ("mode", "ne"));
        assert_eq!(col("mode").effects.len(), 2);
    }

    #[test]
    fn a_setting_is_locked_until_its_condition_holds() {
        let p = edit_image();
        let s = settings_get(&KIT, &p, Some("volume")).unwrap();
        assert!(!s.settings[0].field.editable);
        assert_eq!(s.settings[0].field.blocked_by.as_deref(), Some("language"));
        let r = settings_set(&KIT, &p, "volume", &json!(9)).unwrap();
        assert!(!r.outcome.applied && r.outcome.document.is_none() && r.effects.is_empty());
        assert_eq!(r.outcome.findings[0].code, "field-not-editable");
        assert_eq!(r.outcome.findings[0].region, "tp_image.settings");
        // the language changes to en: the volume is set to 8 and unlocks
        let r = settings_set(&KIT, &p, "language", &json!("en")).unwrap();
        assert!(r.outcome.applied, "{:?}", r.outcome.findings);
        assert_eq!(
            serde_json::to_value(&r.effects).unwrap(),
            json!([{"target": "volume", "action": "set", "old": 11, "new": 8, "cause": "language"}])
        );
        let p = again(&r.outcome);
        let s = settings_get(&KIT, &p, Some("volume")).unwrap();
        assert!(s.settings[0].field.editable && s.settings[0].field.blocked_by.is_none());
        assert_eq!(s.settings[0].value, 8);
        let r = settings_set(&KIT, &p, "volume", &json!(9)).unwrap();
        assert!(r.outcome.applied && r.effects.is_empty());
    }
}

mod readback {
    use rigpack_codec::volatile_spans;
    use rigpack_proto::DriverPack;

    use crate::driver::expected_identity;
    use crate::gate::TpGate;
    use crate::proto::protocol;

    #[test]
    fn the_declared_masks_and_ranges_are_disjoint_from_the_volatile_ranges_of_every_model_they_name(
    ) {
        let set = protocol().readback();
        assert!(!set.is_empty());
        for model in set.models() {
            let id = expected_identity(&model).unwrap();
            let spans = volatile_spans(TpGate::regions(&id));
            let one = TpGate::readback(&id);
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
    }

    #[test]
    fn every_model_has_the_masks_and_ranges_and_no_secret_view_or_drift_check() {
        for model in ["TP1A", "TP1B", "TP1C"] {
            let r = TpGate::readback(&expected_identity(model).unwrap());
            assert_eq!((r.masks().len(), r.rewritten().len()), (1, 2), "{model}");
            assert!(r.secret_view().is_none() && r.drift_check().is_none());
        }
        assert!(TpGate::privileged_read_machine(&expected_identity("TP1A").unwrap()).is_err());
        assert!(TpGate::drift_machine(&expected_identity("TP1A").unwrap()).is_err());
    }
}

// ------------------------------------------------------------------------------------ keyed masking (F37)

mod masking {
    use super::*;
    use rigpack_codec::edit_api;
    use rigpack_codec::DeterministicSeeds;

    static SEEDS: DeterministicSeeds = DeterministicSeeds::new(11);
    static OTHER_SEEDS: DeterministicSeeds = DeterministicSeeds::new(11);
    static SEEDED: Kit = Kit::new(&[&TOYPACKET]).with_seed_source(&SEEDS);
    static TWIN: Kit = Kit::new(&[&TOYPACKET]).with_seed_source(&OTHER_SEEDS);
    static THIRD_SEEDS: DeterministicSeeds = DeterministicSeeds::new(11);
    static THIRD: Kit = Kit::new(&[&TOYPACKET]).with_seed_source(&THIRD_SEEDS);

    fn plain_doc(callsign: &str, gain: u64) -> Value {
        json!({
            "radio": "TP-1", "pack": "toypacket", "layout": "main",
            "source": {"format": "tp_masked"},
            "header": {"magic": "TPMK", "model": "TP1A"},
            "settings": {"callsign": callsign, "passcode": "sesame", "gain": gain},
        })
    }

    fn build(kit: &Kit, doc: &Value) -> Vec<u8> {
        kit.import(doc, &ImportOptions::default()).unwrap()
    }

    fn seed_of(bytes: &[u8]) -> (Vec<u8>, Vec<u8>) {
        (bytes[16..20].to_vec(), bytes[26..28].to_vec())
    }

    #[test]
    fn a_plain_import_draws_seeds_and_the_file_parses_to_the_plain_values() {
        let bytes = build(&SEEDED, &plain_doc("OE1ABC", 7));
        assert_eq!(bytes.len(), 29);
        let p = KIT.parse(&bytes).unwrap();
        let d = plain(&p);
        assert_eq!(d["settings"]["callsign"], "OE1ABC");
        assert_eq!(d["settings"]["gain"], 7);
        assert_eq!(d["settings"]["passcode"], json!({"redacted": true}));
        assert!(d["settings"].get("callsign_seed").is_none());
        assert!(d["settings"].get("passcode_seed").is_none());
        let l = lossless(&p);
        assert_eq!(l["settings"]["callsign_seed"].as_str().unwrap().len(), 8);
        assert_eq!(l["settings"]["passcode_seed"].as_str().unwrap().len(), 4);
        // the stored text is masked
        assert_ne!(&bytes[8..14], b"OE1ABC");
        // the secrets document holds the unmasked value
        assert_eq!(
            p.secrets_document().unwrap()["secrets"]["settings.passcode"],
            "sesame"
        );
    }

    #[test]
    fn two_builds_store_different_seeds_and_the_same_plain_values() {
        let doc = plain_doc("OE1ABC", 7);
        let (a, b) = (build(&SEEDED, &doc), build(&SEEDED, &doc));
        assert_ne!(seed_of(&a).0, seed_of(&b).0);
        assert_ne!(a[8..16], b[8..16]);
        let (pa, pb) = (
            plain(&KIT.parse(&a).unwrap()),
            plain(&KIT.parse(&b).unwrap()),
        );
        let strip = |mut v: Value| {
            v.as_object_mut().unwrap().remove("source");
            v
        };
        assert_eq!(strip(pa), strip(pb));
    }

    #[test]
    fn the_same_start_value_builds_the_same_bytes() {
        let doc = plain_doc("OE1ABC", 7);
        // two kits with the same start value: the first draw of each is the same
        assert_eq!(build(&TWIN, &doc), build(&THIRD, &doc));
    }

    #[test]
    fn a_kit_without_a_source_refuses_a_fresh_seed_and_names_the_field() {
        let e = KIT
            .import(&plain_doc("OE1ABC", 7), &ImportOptions::default())
            .unwrap_err()
            .to_string();
        assert!(e.contains("tp.masked_settings.callsign"), "{e}");
        assert!(e.contains("tp_masked"), "{e}");
        assert!(!e.contains("OE1ABC") && !e.contains("sesame"), "{e}");
    }

    #[test]
    fn a_kit_without_a_source_still_parses_exports_checks_and_builds() {
        let bytes = build(&SEEDED, &plain_doc("OE1ABC", 7));
        let p = KIT.parse(&bytes).unwrap();
        assert_eq!(KIT.build(&p).unwrap(), bytes);
        assert!(KIT.check(&bytes).unwrap().findings.is_empty());
        let doc = lossless(&p);
        let back = KIT
            .import(
                &doc,
                &ImportOptions {
                    secrets: SecretsSource::Original(p.secrets()),
                    ..ImportOptions::default()
                },
            )
            .unwrap();
        assert_eq!(back, bytes);
    }

    #[test]
    fn a_bad_lossless_seed_is_refused_without_showing_it() {
        let bytes = build(&SEEDED, &plain_doc("OE1ABC", 7));
        let p = KIT.parse(&bytes).unwrap();
        for bad in ["abcd", "0011223344", "zzzzzzzz", "ABCDEFGHI"] {
            let mut doc = lossless(&p);
            doc["settings"]["callsign_seed"] = json!(bad);
            let e = KIT
                .import(
                    &doc,
                    &ImportOptions {
                        secrets: SecretsSource::Original(p.secrets()),
                        ..ImportOptions::default()
                    },
                )
                .unwrap_err()
                .to_string();
            assert!(e.contains("callsign_seed"), "{e}");
            assert!(
                !e.contains(bad) && !e.contains("OE1ABC") && !e.contains("sesame"),
                "{e}"
            );
        }
    }

    #[test]
    fn an_applied_settings_edit_stores_a_fresh_seed_and_keeps_the_values() {
        let bytes = build(&SEEDED, &plain_doc("OE1ABC", 7));
        let p = KIT.parse(&bytes).unwrap();
        // the masked value itself
        let r = edit_api::settings_set(&SEEDED, &p, "callsign", &json!("N0CALL")).unwrap();
        let out = r.outcome.bytes.expect("applied");
        assert_ne!(seed_of(&out).0, seed_of(&bytes).0);
        let d = plain(&KIT.parse(&out).unwrap());
        assert_eq!(d["settings"]["callsign"], "N0CALL");
        assert_eq!(d["settings"]["gain"], 7);
        // another field: a fresh seed too, the masked value is kept
        let r = edit_api::settings_set(&SEEDED, &p, "gain", &json!(3)).unwrap();
        let out = r.outcome.bytes.expect("applied");
        assert_ne!(seed_of(&out).0, seed_of(&bytes).0);
        assert_ne!(seed_of(&out).1, seed_of(&bytes).1);
        let q = KIT.parse(&out).unwrap();
        assert_eq!(plain(&q)["settings"]["callsign"], "OE1ABC");
        assert_eq!(plain(&q)["settings"]["gain"], 3);
        assert_eq!(
            q.secrets_document().unwrap()["secrets"]["settings.passcode"],
            "sesame"
        );
    }

    #[test]
    fn a_refused_edit_returns_no_bytes_and_the_seed_is_no_setting() {
        let bytes = build(&SEEDED, &plain_doc("OE1ABC", 7));
        let p = KIT.parse(&bytes).unwrap();
        assert!(edit_api::settings_set(&SEEDED, &p, "gain", &json!(99)).is_err());
        assert!(edit_api::settings_set(&SEEDED, &p, "callsign_seed", &json!("00000000")).is_err());
        let all = edit_api::settings_get(&SEEDED, &p, None).unwrap();
        let keys: Vec<&str> = all.settings.iter().map(|s| s.field.key.as_str()).collect();
        assert!(
            keys.contains(&"callsign") && keys.contains(&"gain"),
            "{keys:?}"
        );
        assert!(!keys.iter().any(|k| k.ends_with("_seed")), "{keys:?}");
    }

    #[test]
    fn the_masked_secret_stays_under_the_secrets_handling() {
        let bytes = build(&SEEDED, &plain_doc("OE1ABC", 7));
        let p = KIT.parse(&bytes).unwrap();
        let text = format!("{}{}", lossless(&p), plain(&p));
        assert!(!text.contains("sesame"));
        // a document that still has the marker needs the secrets
        let doc = lossless(&p);
        let e = KIT
            .import(&doc, &ImportOptions::default())
            .unwrap_err()
            .to_string();
        assert!(e.contains("redacted") && !e.contains("sesame"), "{e}");
    }
}

/// P43: the model access the driver gets is the status of the version dictionary (the one detection reports) with both
/// allowances open: toypacket's protocol declares no model access.
#[test]
fn the_model_access_is_the_detection_status_with_both_allowances_open() {
    use rigpack_proto::DriverPack;
    for code in ["TP1A", "TP1B", "TP1C", "TP9Z"] {
        let a = crate::gate::TpGate::model_access(code);
        assert_eq!(a.status, tp_spec().model_status(code), "{code}");
        assert!(a.read && a.write, "{code}");
    }
}

#[test]
fn the_restore_declaration_is_that_of_the_model_tp1a_only() {
    use rigpack_proto::{DriverPack, Identity};
    let id = |model: &str, firmware: &str| Identity {
        firmware: firmware.to_string(),
        ..crate::driver::expected_identity(model).unwrap()
    };
    let of = |identity: &Identity| crate::TpGate::restore(identity);
    for firmware in ["1.01", "ID-1.0"] {
        let r = of(&id("TP1A", firmware)).unwrap();
        assert_eq!(r.items, ["tone", "gain"]);
        assert_eq!((r.limit_ms, r.poll_ms), (3000, 250));
    }
    for model in ["TP1B", "TP1C"] {
        assert!(of(&id(model, "1.01")).is_none(), "{model}");
    }
}

#[test]
fn the_pack_declares_no_options() {
    assert!(TOYPACKET.options().is_empty());
}

// ------------------------------------------------------------------------------------ the dual file (ADR 0057)

mod dual {
    use super::*;
    use rigpack_codec::edit::{Edit, EditOutcome};
    use rigpack_codec::edit_api::{channels_get, settings_get, settings_set};

    /// A dual file: two rows, the level names row 1, the home row `Hom`.
    fn file(rows: &[(&str, u8)]) -> Vec<u8> {
        let mut b = b"TPDLTP1A".to_vec();
        b.extend([6, 1]);
        for i in 0..4 {
            match rows.get(i) {
                Some((n, s)) => {
                    b.extend(n.as_bytes());
                    b.push(*s);
                }
                None => b.extend([0, 0, 0, 0xFF]),
            }
        }
        b.extend(b"Hom");
        b.push(5);
        b
    }

    fn add() -> [Edit; 1] {
        [Edit::Add {
            table: "tp.dual_rows".into(),
            at: None,
            entry: json!({"name": "Ccc", "step": 30}),
        }]
    }

    #[test]
    fn the_file_rebuilds_byte_for_byte_and_nests_its_settings() {
        let bytes = file(&[("Aaa", 10), ("Bbb", 20)]);
        let p = KIT.parse(&bytes).unwrap();
        assert_eq!(KIT.build(&p).unwrap(), bytes);
        let d = plain(&p);
        assert_eq!(d["settings"], json!({"squelch": 6, "audio": {"level": 1}}));
        assert_eq!(d["rows"].as_array().unwrap().len(), 2);
        assert_eq!(d["home"][0]["name"], "Hom");
    }

    #[test]
    fn the_second_region_gives_the_rows_no_capacity_and_an_add_is_applied() {
        let p = KIT.parse(&file(&[("Aaa", 10), ("Bbb", 20)])).unwrap();
        let EditOutcome::Applied(done) = KIT.edit(&p, &add()).unwrap() else {
            panic!("the list has room");
        };
        assert_eq!(done.document["rows"].as_array().unwrap().len(), 3);
        let got = channels_get(&KIT, &p, "tp.dual_rows").unwrap();
        assert_eq!(got.limits, None);
    }

    #[test]
    fn an_add_to_four_rows_gives_an_error_and_no_bytes() {
        let full = [("Aaa", 1), ("Bbb", 2), ("Ccc", 3), ("Ddd", 4)];
        let p = KIT.parse(&file(&full)).unwrap();
        assert!(KIT.edit(&p, &add()).is_err());
    }

    #[test]
    fn the_settings_are_named_by_their_path_below_settings() {
        let p = KIT.parse(&file(&[("Aaa", 10), ("Bbb", 20)])).unwrap();
        let names: Vec<String> = settings_get(&KIT, &p, None)
            .unwrap()
            .settings
            .iter()
            .map(|s| s.field.key.clone())
            .collect();
        assert_eq!(names, ["squelch", "audio.level"]);
        let set = settings_set(&KIT, &p, "audio.level", &json!(0)).unwrap();
        assert!(set.outcome.applied);
        let refused = settings_set(&KIT, &p, "audio.level", &json!(3)).unwrap();
        assert!(!refused.outcome.applied);
        assert_eq!(refused.outcome.findings[0].code, "dangling-reference");
        assert_eq!(
            refused.outcome.findings[0].path.as_deref(),
            Some("settings.audio.level")
        );
    }
}

// ------------------------------------------------------------------------------------ the numbered file (ADR 0059)

mod numbered {
    use super::*;
    use rigpack_codec::edit::{Edit, EditOutcome};
    use rigpack_codec::edit_api::{
        channel_lists, channels_add, channels_delete, channels_duplicate, channels_get,
        channels_move, channels_set, settings_get,
    };
    use rigpack_spec::Error;

    const LIST: &str = "tp.numbered";

    /// A numbered file: the picked number and the places that are used (number, frequency).
    fn file(pick: u8, places: &[(i64, u16)]) -> Vec<u8> {
        let mut b = b"TPNQTP1A".to_vec();
        b.push(pick);
        for n in 1..=6i64 {
            match places.iter().find(|(k, _)| *k == n) {
                Some((_, f)) => {
                    b.extend(format!("P{n:03}").as_bytes());
                    b.extend(f.to_le_bytes());
                }
                None => b.extend([0; 6]),
            }
        }
        b
    }

    fn parsed(places: &[(i64, u16)]) -> Parsed {
        KIT.parse(&file(5, places)).unwrap()
    }

    fn base() -> Parsed {
        parsed(&[(1, 100), (2, 200), (5, 500)])
    }

    fn numbers(doc: &Value) -> Vec<i64> {
        doc["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["slot"].as_i64().unwrap())
            .collect()
    }

    fn is_request<T: std::fmt::Debug>(r: rigpack_codec::Result<T>) -> String {
        match r {
            Err(Error::Request(m)) => m,
            other => panic!("expected a request error, got {other:?}"),
        }
    }

    #[test]
    fn the_file_gives_each_entry_its_number_and_rebuilds_byte_for_byte() {
        let bytes = file(5, &[(1, 100), (2, 200), (5, 500)]);
        let p = KIT.parse(&bytes).unwrap();
        assert_eq!(KIT.build(&p).unwrap(), bytes);
        let d = plain(&p);
        assert_eq!(numbers(&d), [1, 2, 5]);
        assert_eq!(d["entries"][2]["label"], "P005");
        assert_eq!(d["settings"]["pick"], 5);
        // a document entry without a number is refused
        let mut bad = d.clone();
        bad["entries"][0].as_object_mut().unwrap().remove("slot");
        assert!(KIT.import(&bad, &ImportOptions::default()).is_err());
    }

    #[test]
    fn an_add_by_its_number_gives_the_label_of_the_number_in_the_returned_document() {
        let p = base();
        let done = channels_add(&KIT, &p, LIST, &json!({"freq": 400}), Some(4)).unwrap();
        assert!(done.outcome.applied);
        let doc = done.outcome.document.unwrap();
        assert_eq!(numbers(&doc), [1, 2, 4, 5]);
        assert_eq!(doc["entries"][2]["label"], "P004");
        let again = KIT.parse(&done.outcome.bytes.unwrap()).unwrap();
        assert_eq!(doc, again.export(ExportOptions::default()).unwrap());
        // the number in the values gives the same file; an add without a number gives 3
        let by_value =
            channels_add(&KIT, &p, LIST, &json!({"slot": 4, "freq": 400}), None).unwrap();
        assert_eq!(by_value.slot, Some(4));
        let free = channels_add(&KIT, &p, LIST, &json!({"freq": 300}), None).unwrap();
        assert_eq!(
            (free.slot, numbers(&free.outcome.document.unwrap())),
            (Some(3), vec![1, 2, 3, 5])
        );
    }

    /// Each refused number gives one request error that names the list, the number and the range. Each place has its
    /// own assertion: the edit engine (an add that holds the number), the add of the API (the place, a negative place,
    /// a value that differs from the place) and the set of the API (a value that differs from the slot).
    #[test]
    fn a_number_that_is_out_of_range_in_use_or_no_integer_is_a_request_error() {
        let p = base();
        let names = |m: &str, n: &str| m.contains(LIST) && m.contains(n) && m.contains("1 to 6");
        // the engine, through the add of the API: a number out of range, and a number in use
        for at in [0, 7] {
            let m = is_request(channels_add(&KIT, &p, LIST, &json!({"freq": 1}), Some(at)));
            assert!(names(&m, &at.to_string()), "{m}");
        }
        let m = is_request(channels_add(&KIT, &p, LIST, &json!({"freq": 1}), Some(5)));
        assert!(names(&m, "5") && m.contains("in use"), "{m}");
        // the engine itself
        let add = |n: i64| {
            is_request(KIT.edit(
                &p,
                &[Edit::Add {
                    table: LIST.into(),
                    at: None,
                    entry: json!({"slot": n, "freq": 1, "label": "x"}),
                }],
            ))
        };
        let m = add(2);
        assert!(names(&m, "2") && m.contains("in use"), "{m}");
        let m = add(9);
        assert!(names(&m, "9") && m.contains("outside"), "{m}");
        // a negative place
        let m = is_request(channels_add(&KIT, &p, LIST, &json!({"freq": 1}), Some(-3)));
        assert!(names(&m, "-3") && m.contains("negative"), "{m}");
        // a value under the key that differs from the place, in the add and in the set
        let m = is_request(channels_add(
            &KIT,
            &p,
            LIST,
            &json!({"slot": 3, "freq": 1}),
            Some(4),
        ));
        assert!(names(&m, "4") && m.contains("differs"), "{m}");
        let m = is_request(channels_set(&KIT, &p, LIST, 1, &json!({"slot": 2})));
        assert!(names(&m, "1") && m.contains("differs"), "{m}");
        let m = is_request(channels_set(
            &KIT,
            &p,
            LIST,
            3,
            &json!({"slot": 2, "freq": 1}),
        ));
        assert!(names(&m, "3") && m.contains("differs"), "{m}");
        for bad in [json!("4"), json!(null), json!(4.5)] {
            is_request(channels_add(
                &KIT,
                &p,
                LIST,
                &json!({"slot": bad, "freq": 1}),
                None,
            ));
            is_request(channels_set(
                &KIT,
                &p,
                LIST,
                3,
                &json!({"slot": bad, "freq": 1}),
            ));
        }
        let edit = [Edit::Add {
            table: LIST.into(),
            at: None,
            entry: json!({"slot": 4.5, "freq": 1, "label": "x"}),
        }];
        is_request(KIT.edit(&p, &edit));
    }

    #[test]
    fn a_full_list_gives_table_full_for_an_add_without_a_number_and_a_request_error_for_a_used_one()
    {
        let all: Vec<(i64, u16)> = (1..=6).map(|n| (n, n as u16)).collect();
        let p = parsed(&all);
        let done = channels_add(&KIT, &p, LIST, &json!({"freq": 9}), None).unwrap();
        assert!(!done.outcome.applied && done.outcome.bytes.is_none());
        assert_eq!(done.outcome.findings[0].code, "table-full");
        is_request(channels_add(&KIT, &p, LIST, &json!({"freq": 9}), Some(3)));
        assert_eq!(
            channels_get(&KIT, &p, LIST)
                .unwrap()
                .limits
                .unwrap()
                .capacity,
            Some(6)
        );
    }

    /// A file cannot store a number outside the range, so a document with one is refused on import. The edit on a
    /// file with the numbers 1 to 5 gives the free number 6. (The edit on a document that holds an entry outside the
    /// range is tested in rigpack-codec, where the engine takes any document.)
    #[test]
    fn an_entry_outside_the_range_is_no_used_place() {
        let mut d = plain(&base());
        d["entries"] = json!((1..=5)
            .map(|n| json!({"slot": n, "freq": 1}))
            .chain([json!({"slot": 9, "freq": 1})])
            .collect::<Vec<_>>());
        assert!(KIT.import(&d, &ImportOptions::default()).is_err());
        let EditOutcome::Applied(done) = KIT
            .edit(
                &parsed(&[(1, 1), (2, 2), (3, 3), (4, 4), (5, 5)]),
                &[Edit::Add {
                    table: LIST.into(),
                    at: None,
                    entry: json!({"freq": 6}),
                }],
            )
            .unwrap()
        else {
            panic!("number 6 is free");
        };
        assert_eq!(numbers(&done.document), [1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn duplicate_delete_set_and_move_follow_the_numbers() {
        let p = base();
        let dup = channels_duplicate(&KIT, &p, LIST, 2, Some(6)).unwrap();
        let doc = dup.outcome.document.unwrap();
        assert_eq!((dup.slot, numbers(&doc)), (Some(6), vec![1, 2, 5, 6]));
        assert_eq!(doc["entries"][3]["label"], "P006");
        let del = channels_delete(&KIT, &p, LIST, &[2]).unwrap();
        let doc = del.outcome.document.unwrap();
        assert_eq!(numbers(&doc), [1, 5]);
        assert_eq!(doc["settings"]["pick"], 5);
        let set = channels_set(&KIT, &p, LIST, 3, &json!({"freq": 300})).unwrap();
        let doc = set.outcome.document.unwrap();
        assert_eq!(numbers(&doc), [1, 2, 3, 5]);
        assert_eq!(doc["entries"][2]["label"], "P003");
        is_request(channels_set(&KIT, &p, LIST, 1, &json!({"slot": 2})));
        is_request(channels_move(&KIT, &p, LIST, 1, 2));
        let mv = [Edit::Move {
            table: LIST.into(),
            from: 0,
            to: 1,
        }];
        is_request(KIT.edit(&p, &mv));
    }

    #[test]
    fn the_lists_report_the_size_of_the_range_as_their_capacity() {
        let lists = channel_lists(&KIT, "toypacket").unwrap();
        let l = lists.iter().find(|l| l.list == LIST).unwrap();
        assert_eq!(l.limits.unwrap().capacity, Some(6));
        let got = channels_get(&KIT, &base(), LIST).unwrap();
        assert_eq!(
            got.entries
                .iter()
                .map(|e| e["slot"].as_i64().unwrap())
                .collect::<Vec<_>>(),
            [1, 2, 5]
        );
        let s = settings_get(&KIT, &base(), None).unwrap();
        assert!(s.settings.iter().any(|f| f.field.key == "pick"));
    }
}
