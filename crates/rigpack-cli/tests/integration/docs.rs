//! export and import over the fixtures.

use serde_json::Value;

use rigpack_codec::yaml::document_from_yaml;
use rigpack_conformance::{assert_result, assert_same, b64z_normalised, sidecar};

use crate::common::{cli, files, s, Dir, PACKS};

fn norm(v: &Value) -> Value {
    b64z_normalised(v)
}

/// No secret value is in `doc` (at its path the document holds a marker or nothing) or in the diagnostics `err`.
fn assert_no_secrets(secrets: &Value, doc: &Value, err: &str, what: &str) {
    for (path, value) in secrets["secrets"].as_object().into_iter().flatten() {
        let mut at = Some(doc);
        for key in path.split('.') {
            at = at.and_then(|v| v.get(key));
        }
        assert!(
            at != Some(value),
            "{what}: the value of {path} is in the document"
        );
        let text = value.to_string();
        assert!(
            text.len() < 4 || !err.contains(&text),
            "{what}: {path} leaked on stderr"
        );
    }
}

#[test]
fn export_equals_the_sidecars_and_keeps_secrets_out_of_the_streams() {
    for (pack, exts) in PACKS {
        for (name, path) in files(pack, exts) {
            let p = s(&path);
            let d = Dir::new(&format!("export-{pack}-{name}"));
            let plain = cli(&["export", &p]);
            assert_eq!(plain.code, 0, "{name}: {}", plain.err);
            let doc: Value = serde_json::from_str(&plain.out).unwrap();
            assert_same(
                &norm(&doc),
                &norm(&sidecar(&path, "plain.json")),
                &format!("{name} plain"),
            );
            assert_result("document.schema.json", None, &doc, &format!("{name} plain"));

            let o = cli(&["export", &p, "--lossless", "--secrets", &d.path("s.json")]);
            assert_eq!(o.code, 0, "{name}: {}", o.err);
            let lossless: Value = serde_json::from_str(&o.out).unwrap();
            assert_same(
                &norm(&lossless),
                &norm(&sidecar(&path, "lossless.json")),
                &format!("{name} lossless"),
            );
            assert_result(
                "document.schema.json",
                None,
                &lossless,
                &format!("{name} lossless"),
            );

            let side = path.with_extension("secrets.json");
            if side.exists() {
                let want = sidecar(&path, "secrets.json");
                let got: Value = serde_json::from_slice(&d.get("s.json")).unwrap();
                assert_same(&got, &want, &format!("{name} secrets"));
                assert_no_secrets(&want, &lossless, &o.err, &name);
                // without --secrets the export stays redacted and stderr says so
                let bare = cli(&["export", &p, "--lossless"]);
                assert!(bare.err.contains("not written"), "{name}: {}", bare.err);
                let bare_doc: Value = serde_json::from_str(&bare.out).unwrap();
                assert_no_secrets(&want, &bare_doc, &bare.err, &name);
            } else {
                assert!(!d.has("s.json"));
            }

            let y = cli(&["export", &p, "--lossless", "--format", "yaml"]);
            assert_eq!(y.code, 0, "{name}: {}", y.err);
            let from_yaml = document_from_yaml(&y.out).unwrap();
            assert_same(&norm(&from_yaml), &norm(&lossless), &format!("{name} yaml"));
        }
    }
}

#[test]
fn import_of_a_lossless_export_gives_the_fixture_bytes() {
    for (pack, exts) in PACKS {
        for (name, path) in files(pack, exts) {
            let want = std::fs::read(&path).unwrap();
            let p = s(&path);
            let d = Dir::new(&format!("import-{pack}-{name}"));
            let exported = cli(&[
                "export",
                &p,
                "--lossless",
                "--secrets",
                &d.path("s.json"),
                "-o",
                &d.path("l.json"),
            ]);
            assert_eq!(exported.code, 0, "{}", exported.err);
            let has_secrets = d.has("s.json");

            let mut args = vec!["import", "--json", "-o", "", ""];
            let (out, doc) = (d.path("o.bin"), d.path("l.json"));
            args[3] = &out;
            args[4] = &doc;
            let secrets = d.path("s.json");
            if has_secrets {
                args.extend(["--secrets", &secrets]);
            }
            let o = cli(&args);
            assert_eq!(o.code, 0, "{name}: {}", o.err);
            assert_eq!(d.get("o.bin"), want, "{name}: import is not byte-identical");
            let facts = &o.json_lines()[0];
            assert_result(
                "build_result.schema.json",
                Some("build_facts"),
                facts,
                &name,
            );
            assert_eq!(facts["bytes"], want.len());
            assert_eq!(
                facts["sha256"],
                rigpack_codec::format::walker::sha256_hex(&want)
            );

            if has_secrets {
                // a redacted document is refused, with no output file
                let bare = cli(&["import", &doc, "-o", &d.path("refused.bin")]);
                assert_eq!(bare.code, 1, "{name}");
                assert!(!d.has("refused.bin"));
                let from = cli(&[
                    "import",
                    &doc,
                    "-o",
                    &d.path("from.bin"),
                    "--secrets-from",
                    &p,
                ]);
                assert_eq!(from.code, 0, "{name}: {}", from.err);
                assert_eq!(d.get("from.bin"), want);
            }

            // the YAML form builds the same bytes
            let y = cli(&[
                "export",
                &p,
                "--lossless",
                "--format",
                "yaml",
                "-o",
                &d.path("l.yaml"),
            ]);
            assert_eq!(y.code, 0);
            let yaml_doc = d.path("l.yaml");
            let mut args = vec!["import", "-o", &out, &yaml_doc];
            if has_secrets {
                args.extend(["--secrets", &secrets]);
            }
            assert_eq!(cli(&args).code, 0, "{name}");
            assert_eq!(d.get("o.bin"), want);
        }
    }
}
