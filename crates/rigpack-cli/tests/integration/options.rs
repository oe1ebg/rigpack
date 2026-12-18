//! ADR 0047: `--option NAME=VALUE` of `export` and `import`, over the toyclone fixtures.

use serde_json::{json, Value};

use crate::common::{cli, root, s, Dir};

fn channels(doc: &Value) -> &Vec<Value> {
    doc["channels"].as_array().unwrap()
}

#[test]
fn export_and_import_take_the_region_on_every_path() {
    let work = Dir::new("options");
    let image = s(&root("toyclone").join("files/banner_a.tcb"));
    let want = std::fs::read(&image).unwrap();
    let export = |options: &[&str]| -> Value {
        let mut args = vec!["export", image.as_str(), "--lossless"];
        args.extend_from_slice(options);
        let o = cli(&args);
        assert_eq!(o.code, 0, "{}", o.err);
        o.json_lines_pretty()
    };
    let plain = export(&[]);
    let mut b = export(&["--option", "region=b"]);
    assert_eq!(export(&["--option", "region=a"]), plain);
    assert!(channels(&plain).iter().all(|c| c.get("tx_hz").is_none()));
    let doc = work.path("b.json");
    std::fs::write(&doc, b.to_string()).unwrap();
    let mut shifted = 0;
    for c in b["channels"].as_array_mut().unwrap() {
        if let Some(tx) = c.as_object_mut().unwrap().remove("tx_hz") {
            assert_eq!(tx, json!(c["rx_hz"].as_u64().unwrap() + 600_000));
            shifted += 1;
        }
    }
    assert!(shifted > 0);
    assert_eq!(b, plain, "the documents differ only by tx_hz");

    let out = work.path("out.tcb");
    let base = [
        "import",
        doc.as_str(),
        "-o",
        out.as_str(),
        "--secrets-from",
        image.as_str(),
    ];
    let ways: [&[&str]; 2] = [&[], &["--template", image.as_str()]];
    for way in ways {
        let mut args = base.to_vec();
        args.extend_from_slice(way);
        let o = cli(&args);
        assert_ne!(o.code, 0);
        assert!(
            o.err.contains("tx_hz") && o.err.contains("region a"),
            "{}",
            o.err
        );
        assert!(!work.has("out.tcb"));
        args.extend_from_slice(&["--option", "region=b", "--force"]);
        let o = cli(&args);
        assert_eq!(o.code, 0, "{}", o.err);
        assert_eq!(work.get("out.tcb"), want);
        std::fs::remove_file(&out).unwrap();
    }

    for (option, named) in [
        ("colour=red", "colour"),
        ("region=c", "a, b"),
        ("region", "region"),
    ] {
        for args in [
            vec![
                "export",
                image.as_str(),
                "-o",
                out.as_str(),
                "--option",
                option,
            ],
            vec![
                "import",
                doc.as_str(),
                "-o",
                out.as_str(),
                "--pack",
                "toyclone",
                "--model",
                "TC1A",
                "--to",
                "tc_image",
                "--option",
                option,
            ],
        ] {
            let o = cli(&args);
            assert_ne!(o.code, 0, "{args:?}");
            assert!(o.err.contains(named), "{}", o.err);
            assert!(!work.has("out.tcb"));
        }
    }
    for command in ["export", "import"] {
        assert!(cli(&[command, "--help"]).out.contains("--option"));
    }
}
