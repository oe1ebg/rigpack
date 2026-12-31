//! convert over the cases of `conformance/toyclone/convert/`.

use std::fs;

use serde_json::Value;

use rigpack_conformance::{assert_result, assert_same, json_file};

use crate::common::{cli, root, s, Dir};

#[test]
fn every_convert_case_writes_the_expected_bytes_and_notes() {
    let (mut cases, mut refused) = (0, 0);
    let dir = root("toyclone").join("convert");
    let mut names: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    names.sort();
    for case in names {
        let spec = json_file(&case.join("case.json"));
        let field = |k: &str| spec[k].as_str().unwrap().to_owned();
        let name = case.file_name().unwrap().to_string_lossy().into_owned();
        let d = Dir::new(&format!("convert-{name}"));
        let (input, out) = (s(&case.join(field("source"))), d.path("out.bin"));
        let (pack, format) = (field("target_pack"), field("target_format"));
        let mut args: Vec<String> = [
            "convert",
            "--json",
            &input,
            "--to-pack",
            &pack,
            "--to",
            &format,
            "-o",
            &out,
        ]
        .iter()
        .map(|x| (*x).to_owned())
        .collect();
        let param_args = |params: &Value| -> Vec<String> {
            let mut out = Vec::new();
            for (k, v) in params.as_object().into_iter().flatten() {
                let v = v
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| v.to_string());
                out.extend(["--param".into(), format!("{k}={v}")]);
            }
            out
        };
        if let Some(t) = spec["base"].get("template") {
            args.extend(["--template".into(), s(&case.join(t.as_str().unwrap()))]);
            args.extend(param_args(&spec["base"]["params"]));
        } else {
            let defaults = &spec["base"]["defaults"];
            args.extend([
                "--model".into(),
                defaults["model"].as_str().unwrap().to_owned(),
            ]);
            for (k, v) in defaults["params"].as_object().into_iter().flatten() {
                let v = v
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| v.to_string());
                args.extend(["--param".into(), format!("{k}={v}")]);
            }
        }
        for (k, v) in spec
            .get("options")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
        {
            args.extend(["--option".into(), format!("{k}={}", v.as_str().unwrap())]);
        }
        if let Some(rule) = spec.get("rule").and_then(Value::as_str) {
            args.extend(["--rule".into(), rule.to_owned()]);
        }
        let argv: Vec<&str> = args.iter().map(String::as_str).collect();
        let o = cli(&argv);
        if let Some(words) = spec.get("refused") {
            // a refusal: exit code 1, the words in the message, no file
            assert_eq!(o.code, 1, "{name}: {}", o.err);
            for w in words.as_array().unwrap() {
                assert!(o.err.contains(w.as_str().unwrap()), "{name}: {}", o.err);
            }
            assert!(!d.has("out.bin"), "{name}");
            refused += 1;
            continue;
        }
        assert_eq!(o.code, 0, "{name}: {}", o.err);
        assert_eq!(
            d.get("out.bin"),
            fs::read(case.join(field("expect"))).unwrap(),
            "{name}"
        );
        let result = &o.json_lines()[0];
        assert_result("convert.schema.json", None, result, &name);
        let want_notes = json_file(&case.join(field("notes")));
        assert_same(&result["notes"], &want_notes, &format!("{name} notes"));
        assert_eq!(result["pack"], Value::String(pack));
        cases += 1;
    }
    assert!(
        cases >= 4 && refused >= 2,
        "{cases} cases, {refused} refused"
    );
}

#[test]
fn a_refused_conversion_and_an_unknown_pack_write_nothing() {
    let d = Dir::new("convert-refused");
    let source = s(&root("toyclone").join("convert/container_to_image_defaults/source.tcx"));
    let out = d.path("out.bin");
    // an unknown target pack: usage error, the compiled ids are listed
    let o = cli(&[
        "convert",
        &source,
        "--to-pack",
        "nope",
        "--to",
        "tc_image",
        "-o",
        &out,
        "--model",
        "TC1A",
    ]);
    assert_eq!(o.code, 2);
    assert!(
        o.err.contains("toyclone") && o.err.contains("toypacket"),
        "{}",
        o.err
    );
    // no rule from a toyclone container to a toypacket image
    let o = cli(&[
        "convert",
        &source,
        "--to-pack",
        "toypacket",
        "--to",
        "tp_image",
        "-o",
        &out,
        "--model",
        "TP1A",
    ]);
    assert_eq!(o.code, 1, "{}", o.out);
    assert!(!d.has("out.bin"));
}

#[test]
fn a_json_source_is_read_with_the_options_of_its_own_pack() {
    // the target pack declares the option `region`, the source pack does not: the option of the target must not
    // refuse the source document
    let d = Dir::new("convert-json-source");
    let case = root("toyclone").join("convert/numbered_defaults_region_b");
    let exported = cli(&["export", "--lossless", &s(&case.join("source.tpimg"))]);
    assert_eq!(exported.code, 0, "{}", exported.err);
    let mut doc: Value = serde_json::from_str(&exported.out).unwrap();
    // the export redacts the pin; a document that is to be built needs a value
    doc["settings"]["pin"] = Value::from(1234);
    fs::write(d.path("source.json"), doc.to_string()).unwrap();
    let (input, out) = (d.path("source.json"), d.path("out.bin"));
    let o = cli(&[
        "convert",
        &input,
        "--to-pack",
        "toyclone",
        "--to",
        "tc_image",
        "-o",
        &out,
        "--model",
        "TC1B",
        "--param",
        "model=TC1B",
        "--option",
        "region=b",
    ]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert!(d.has("out.bin"));
    // an option that the target pack does not declare is still refused
    let o = cli(&[
        "convert",
        &input,
        "--to-pack",
        "toyclone",
        "--to",
        "tc_image",
        "-o",
        &d.path("no.bin"),
        "--model",
        "TC1B",
        "--param",
        "model=TC1B",
        "--option",
        "nope=b",
    ]);
    assert_ne!(o.code, 0);
    assert!(!d.has("no.bin"));
}
