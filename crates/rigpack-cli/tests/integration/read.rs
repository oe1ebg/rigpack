//! detect, check, info, dump and diff over the fixtures.

use serde_json::Value;

use rigpack_conformance::{assert_result, expected_rows, fixtures, sidecar};

use crate::common::{cli, files, root, s, Out, PACKS};

type Row = (String, String, String, Option<usize>, String);

fn rows_of(report: &Value) -> Vec<Row> {
    report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            (
                f["code"].as_str().unwrap().to_owned(),
                f["severity"].as_str().unwrap().to_owned(),
                f["rule"].as_str().unwrap().to_owned(),
                f["offset"].as_u64().map(|n| n as usize),
                f["region"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[test]
fn detect_prints_the_kit_result_of_every_fixture() {
    for (pack, exts) in PACKS {
        let list = files(pack, exts);
        let paths: Vec<String> = list.iter().map(|(_, p)| s(p)).collect();
        let mut args = vec!["detect", "--json"];
        args.extend(paths.iter().map(String::as_str));
        let o = cli(&args);
        assert_eq!(o.code, 0, "{pack}: {}", o.err);
        let lines = o.json_lines();
        assert_eq!(lines.len(), list.len());
        for (line, (name, path)) in lines.iter().zip(&list) {
            assert_result("detect.schema.json", None, line, &format!("{name}: detect"));
            let want = sidecar(path, "detect.json");
            for (k, v) in want.as_object().unwrap() {
                assert_eq!(&line[k], v, "{name}: detect key {k}");
            }
        }
    }
}

#[test]
fn detect_and_check_keep_the_argument_order_and_print_null_for_a_missing_file() {
    let fixture = s(&files("toyclone", &["tcimg"])[0].1);
    for cmd in ["detect", "check"] {
        let o = cli(&[cmd, "--json", &fixture, "/no/such/file.bin", &fixture]);
        assert_eq!(o.code, 1, "{cmd}");
        let lines = o.json_lines();
        assert_eq!(lines.len(), 3);
        assert!(lines[1].is_null() && lines[0] == lines[2], "{cmd}");
        assert!(o.err.contains("/no/such/file.bin"), "{}", o.err);
    }
}

#[test]
fn check_matches_the_findings_of_every_fixture_and_mutant() {
    let mut warning_only = 0;
    for (pack, exts) in PACKS {
        let mut all = files(pack, exts);
        all.extend(fixtures(&root(pack).join("check"), exts));
        for (name, path) in all {
            let want = expected_rows(&sidecar(&path, "findings.json"));
            let o = cli(&["check", "--json", &s(&path)]);
            let lines = o.json_lines();
            assert_eq!(lines.len(), 1, "{name}");
            assert_result("check_report.schema.json", None, &lines[0], &name);
            assert_eq!(rows_of(&lines[0]), want, "{pack}/{name}");
            let has_error = want.iter().any(|r| r.1 == "error");
            assert_eq!(o.code, u8::from(has_error), "{pack}/{name}");
            let strict = cli(&["check", "--strict", &s(&path)]);
            assert_eq!(strict.code, u8::from(!want.is_empty()), "{pack}/{name}");
            if !want.is_empty() && !has_error {
                warning_only += 1;
                assert_eq!(cli(&["check", &s(&path)]).code, 0);
            }
        }
    }
    assert!(warning_only > 0);
}

fn region_keys(path: &str) -> Vec<String> {
    // the dump of an unknown region lists the region keys on stderr
    let o = cli(&["dump", path, "no_such_region"]);
    assert_eq!(o.code, 1);
    let list = o.err.split("are: ").nth(1).expect("the keys are listed");
    list.trim().split(", ").map(str::to_owned).collect()
}

#[test]
fn info_and_dump_validate_for_every_fixture_and_region() {
    for (pack, exts) in PACKS {
        for (name, path) in files(pack, exts) {
            let p = s(&path);
            let o = cli(&["info", "--json", &p]);
            assert_eq!(o.code, 0, "{name}: {}", o.err);
            assert_result("info.schema.json", None, &o.json_lines()[0], &name);
            assert_eq!(cli(&["info", &p]).code, 0);
            let keys = region_keys(&p);
            assert!(!keys.is_empty());
            for key in keys {
                let o = cli(&["dump", "--json", &p, &key]);
                assert_eq!(o.code, 0, "{name} {key}: {}", o.err);
                assert_result(
                    "dump.schema.json",
                    Some("region_dump"),
                    &o.json_lines()[0],
                    &key,
                );
                assert_eq!(cli(&["dump", &p, &key]).code, 0, "{name} {key}");
                let d = cli(&["dump", "--decoded", "--json", &p, &key]);
                match d.code {
                    0 => assert_result(
                        "dump.schema.json",
                        Some("region_decoded"),
                        &d.json_lines()[0],
                        &format!("{name} {key} decoded"),
                    ),
                    // a region without decoded fields is refused with the reason
                    code => assert_eq!((code, d.out.is_empty()), (1, true), "{name} {key}"),
                }
                let t: Out = cli(&["dump", "--decoded", &p, &key]);
                assert_eq!(t.code, d.code, "{name} {key}");
            }
        }
    }
}

#[test]
fn diff_validates_for_every_fixture_and_for_differing_pairs() {
    for (pack, exts) in PACKS {
        let list = files(pack, exts);
        for (name, path) in &list {
            let p = s(path);
            let o = cli(&["diff", "--json", &p, &p]);
            assert_eq!(o.code, 0, "{name}");
            let v = &o.json_lines()[0];
            assert_result("diff.schema.json", None, v, name);
            assert_eq!(v["differs"], false);
            assert_eq!(cli(&["diff", &p, &p]).out, "no differences\n");
        }
        let mut differing = 0;
        for pair in list.windows(2) {
            let (a, b) = (s(&pair[0].1), s(&pair[1].1));
            let o = cli(&["diff", "--json", &a, &b]);
            // files of different formats are an error, not a difference
            if o.out.is_empty() {
                assert_eq!(o.code, 1);
                continue;
            }
            let v = &o.json_lines()[0];
            assert_result("diff.schema.json", None, v, "diff");
            if v["differs"] == true {
                assert_eq!(o.code, 1);
                assert_ne!(cli(&["diff", &a, &b]).out, "no differences\n");
                differing += 1;
            }
        }
        assert!(differing > 0, "{pack}");
    }
}

#[test]
fn an_unknown_region_lists_the_real_keys() {
    let p = s(&files("toyclone", &["tcimg"])[0].1);
    let keys = region_keys(&p);
    assert!(keys.iter().any(|k| k.contains('.')), "{keys:?}");
}

// ---- the side reads and the prepared read ------------------------------------------------------------------------

mod side_reads {
    use rigpack_io::Transcript;
    use rigpack_pack_toypacket::driver::identity as tp_identity;
    use rigpack_proto::GatePath;
    use rigpack_spec::schema::validate_def;
    use serde_json::Value;

    use crate::common::{conformance, programming_port, transcripts, Dir, Out, Rig};

    const TP_RADIO: &str = "toypacket/proto/radio_normal.tpimg";

    fn machine_schema(def: &str, v: &Value) {
        validate_def("machine_results.schema.json", def, v, def).unwrap_or_else(|e| panic!("{e}"));
    }

    fn session(rel: &str) -> Transcript {
        let text = std::fs::read(conformance(rel)).unwrap();
        Transcript::from_json(&serde_json::from_slice(&text).unwrap()).unwrap()
    }

    fn model() -> String {
        tp_identity(&std::fs::read(conformance(TP_RADIO)).unwrap())
            .unwrap()
            .model
    }

    fn one(o: &Out) -> Value {
        let lines = o.json_lines();
        assert_eq!(lines.len(), 1, "{}", o.out);
        lines.into_iter().next().unwrap()
    }

    fn diag_rig(scenario: &str) -> Rig {
        Rig::new(
            vec![],
            vec![session(&format!(
                "toypacket/diagnostic/{scenario}/01-diagnostic.json"
            ))],
        )
    }

    fn record_rig(scenario: &str) -> Rig {
        Rig::new(
            vec![],
            vec![session(&format!(
                "toypacket/record/{scenario}/01-record.json"
            ))],
        )
    }

    #[test]
    fn read_diagnostic_saves_the_blob_and_prints_a_valid_result() {
        let rig = diag_rig("region_1");
        let d = Dir::new("diag-ok");
        let m = model();
        let o = rig.run(&[
            "read-diagnostic",
            "--json",
            "--radio",
            "toypacket",
            "--model",
            &m,
            "--region",
            "1",
            "--backup-dir",
            &d.path("bk"),
        ]);
        assert_eq!(o.code, 0, "{}", o.err);
        let j = one(&o);
        machine_schema("diagnostic", &j);
        assert_eq!(
            (j["kind"].as_str(), j["region"].as_u64()),
            (Some("diagnostic"), Some(1))
        );
        let want = std::fs::read(conformance("toypacket/diagnostic/region_1.bin")).unwrap();
        assert_eq!(j["bytes"], want.len());
        let file = j["file"].as_str().unwrap();
        assert_eq!(std::fs::read(file).unwrap(), want);
        assert!(std::path::Path::new(j["sidecar"].as_str().unwrap()).exists());
        assert!(rig.sent().iter().all(|(p, _)| *p == GatePath::Read));
        assert!(rig.asked.borrow().is_empty());
        assert_eq!(rig.packet.borrow().attempts(), 1);
    }

    #[test]
    fn read_diagnostic_text_names_the_region_and_the_blob() {
        let rig = diag_rig("region_2");
        let d = Dir::new("diag-text");
        let m = model();
        let o = rig.run(&[
            "read-diagnostic",
            "--radio",
            "toypacket",
            "--model",
            &m,
            "--region",
            "2",
            "--backup-dir",
            &d.path("bk"),
        ]);
        assert_eq!(o.code, 0, "{}", o.err);
        assert!(
            o.out.contains("region 2") && o.out.contains("40 bytes"),
            "{}",
            o.out
        );
    }

    #[test]
    fn read_diagnostic_of_an_undeclared_region_fails_before_anything_opens() {
        let rig = diag_rig("undeclared_region");
        let d = Dir::new("diag-undeclared");
        let m = model();
        let o = rig.run(&[
            "read-diagnostic",
            "--json",
            "--radio",
            "toypacket",
            "--model",
            &m,
            "--region",
            "9",
            "--backup-dir",
            &d.path("bk"),
        ]);
        assert_eq!(o.code, 1, "{}", o.err);
        assert_eq!(one(&o)["code"], "read-not-declared");
        assert_eq!(rig.opens(), 0);
    }

    #[test]
    fn read_diagnostic_without_a_usable_backup_folder_is_refused_before_any_open() {
        let rig = diag_rig("region_1");
        let d = Dir::new("diag-badbk");
        std::fs::write(d.0.join("file"), b"x").unwrap();
        let m = model();
        let o = rig.run(&[
            "read-diagnostic",
            "--radio",
            "toypacket",
            "--model",
            &m,
            "--region",
            "1",
            "--backup-dir",
            &d.path("file"),
        ]);
        assert_eq!(o.code, 4, "{}", o.err);
        assert_eq!(rig.opens(), 0);
    }

    #[test]
    fn read_record_prints_the_bytes_and_saves_nothing() {
        for (scenario, id, sub, hex) in [
            ("record_1_0", "1", None, "36ce060048006f006d00650001021e00"),
            (
                "record_2_1",
                "2",
                Some("1"),
                "4600650072006e007a006f006e00650001030108",
            ),
        ] {
            let rig = record_rig(scenario);
            let m = model();
            let mut args = vec![
                "read-record",
                "--json",
                "--radio",
                "toypacket",
                "--model",
                &m,
                "--id",
                id,
            ];
            if let Some(s) = sub {
                args.extend(["--sub", s]);
            }
            let o = rig.run(&args);
            assert_eq!(o.code, 0, "{scenario}: {}", o.err);
            let j = one(&o);
            machine_schema("record", &j);
            assert_eq!(j["hex"], hex, "{scenario}");
            assert_eq!(j["id"], id.parse::<u64>().unwrap());
            assert_eq!(j["sub"], sub.map_or(0, |s| s.parse::<u64>().unwrap()));
            assert!(rig.sent().iter().all(|(p, _)| *p == GatePath::Read));
            assert!(
                !rig.default_backups().exists(),
                "{scenario}: no backup folder"
            );
            let t = rig.run(&[
                "read-record",
                "--radio",
                "toypacket",
                "--model",
                &m,
                "--id",
                id,
            ]);
            assert_ne!(t.code, 2, "{scenario}: {}", t.err);
        }
    }

    #[test]
    fn read_record_text_has_the_hex() {
        let rig = record_rig("record_1_0");
        let m = model();
        let o = rig.run(&[
            "read-record",
            "--radio",
            "toypacket",
            "--model",
            &m,
            "--id",
            "1",
        ]);
        assert_eq!(o.code, 0, "{}", o.err);
        assert!(
            o.out.contains("36ce060048006f006d00650001021e00"),
            "{}",
            o.out
        );
    }

    #[test]
    fn read_record_of_an_undeclared_id_fails_before_anything_opens() {
        let rig = record_rig("undeclared_id");
        let m = model();
        let o = rig.run(&[
            "read-record",
            "--json",
            "--radio",
            "toypacket",
            "--model",
            &m,
            "--id",
            "9",
        ]);
        assert_eq!(o.code, 1, "{}", o.err);
        assert_eq!(one(&o)["code"], "read-not-declared");
        assert_eq!(rig.opens(), 0);
    }

    #[test]
    fn a_bad_region_id_or_sub_is_a_usage_error_before_anything_is_opened() {
        let rig = Rig::none();
        let m = model();
        let d = Dir::new("side-bad");
        for bad in ["abc", "-1", "1.5", "4294967296", ""] {
            let o = rig.run(&[
                "read-diagnostic",
                "--radio",
                "toypacket",
                "--model",
                &m,
                "--region",
                bad,
                "--backup-dir",
                &d.path("bk"),
            ]);
            assert_eq!(o.code, 2, "region {bad:?}: {}", o.err);
            let o = rig.run(&[
                "read-record",
                "--radio",
                "toypacket",
                "--model",
                &m,
                "--id",
                bad,
            ]);
            assert_eq!(o.code, 2, "id {bad:?}: {}", o.err);
            let o = rig.run(&[
                "read-record",
                "--radio",
                "toypacket",
                "--model",
                &m,
                "--id",
                "1",
                "--sub",
                bad,
            ]);
            assert_eq!(o.code, 2, "sub {bad:?}: {}", o.err);
        }
        assert_eq!(rig.opens(), 0);
        assert!(!d.has("bk"));
    }

    #[test]
    fn the_side_reads_pick_the_one_programming_port_and_refuse_with_none() {
        // toyclone declares neither side read: the run reaches the driver, which refuses before opening a line
        let mut rig = Rig::new(transcripts("toyclone", "identify"), vec![]);
        rig.ports = vec![programming_port("/dev/pick")];
        let d = Dir::new("side-port");
        let o = rig.run(&[
            "read-record",
            "--json",
            "--radio",
            "toyclone",
            "--model",
            "TC1A",
            "--id",
            "1",
        ]);
        assert_eq!(rig.asked.borrow().as_slice(), ["/dev/pick"]);
        assert!(o.err.contains("/dev/pick"), "{}", o.err);
        assert_eq!(one(&o)["code"], "read-not-declared");
        let o = rig.run(&[
            "read-diagnostic",
            "--radio",
            "toyclone",
            "--model",
            "TC1A",
            "--region",
            "1",
            "--backup-dir",
            &d.path("bk"),
        ]);
        assert_eq!(o.code, 1, "{}", o.err);
        // none: refused with exit 2 and nothing is opened
        let none = Rig::none();
        let o = none.run(&[
            "read-record",
            "--radio",
            "toyclone",
            "--model",
            "TC1A",
            "--id",
            "1",
        ]);
        assert_eq!(o.code, 2, "{}", o.err);
        assert!(o.err.contains("--port"), "{}", o.err);
        assert_eq!(none.opens(), 0);
    }

    #[test]
    fn a_prepared_read_takes_the_size_from_the_prepare_answer() {
        let rig = Rig::new(vec![session("toyclone/prepared/success.json")], vec![]);
        let d = Dir::new("read-prepared");
        let o = rig.run(&[
            "read",
            "--json",
            "--port",
            "/dev/fake",
            "--radio",
            "toyclone",
            "--model",
            "TC1A",
            "--mode",
            "prepared",
            "-o",
            &d.path("img"),
            "--backup-dir",
            &d.path("bk"),
        ]);
        assert_eq!(o.code, 0, "{}", o.err);
        machine_schema("read", &one(&o));
        assert_eq!(
            d.get("img"),
            std::fs::read(conformance("toyclone/files/image_a_basic.tcimg")).unwrap()
        );
        assert!(rig.sent().iter().all(|(p, _)| *p == GatePath::Read));
    }

    fn announced_args<'a>(model: &'a str, d: &'a Dir) -> Vec<String> {
        [
            "read",
            "--json",
            "--port",
            "/dev/fake",
            "--radio",
            "toyclone",
            "--model",
            model,
            "--mode",
            "prepared-announced",
            "-o",
            &d.path("img"),
            "--backup-dir",
            &d.path("bk"),
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    }

    #[test]
    fn a_prepared_announced_read_succeeds() {
        let rig = Rig::new(vec![session("toyclone/prepared/success.json")], vec![]);
        let d = Dir::new("read-announced");
        let args = announced_args("TC1A", &d);
        let o = rig.run(&args.iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!(o.code, 0, "{}", o.err);
        assert_eq!(
            d.get("img"),
            std::fs::read(conformance("toyclone/files/image_a_basic.tcimg")).unwrap()
        );
        assert!(rig.sent().iter().all(|(p, _)| *p == GatePath::Read));
    }

    #[test]
    fn a_prepared_announced_read_of_another_model_exits_with_4() {
        let rig = Rig::new(vec![session("toyclone/prepared/success.json")], vec![]);
        let d = Dir::new("read-announced-model");
        let args = announced_args("TC1B", &d);
        let o = rig.run(&args.iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!(o.code, 4, "{}", o.err);
    }

    #[test]
    fn an_unknown_read_mode_lists_the_five_names() {
        let rig = Rig::new(vec![], vec![]);
        let d = Dir::new("read-mode-other");
        let mut args = announced_args("TC1A", &d);
        let i = args.iter().position(|a| a == "prepared-announced").unwrap();
        args[i] = "other".to_string();
        let o = rig.run(&args.iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!(o.code, 2, "{}", o.err);
        assert!(o.err.contains("prepared-announced"), "{}", o.err);
    }

    // ---- the read-only file session (schema 0.3.23, P42) ----

    fn files_rig(scenario: &str) -> Rig {
        Rig::new(
            vec![],
            vec![session(&format!(
                "toypacket/files/{scenario}/01-files.json"
            ))],
        )
    }

    #[test]
    fn files_list_prints_the_entries_and_a_valid_result() {
        let rig = files_rig("list");
        let m = model();
        let o = rig.run(&[
            "files",
            "list",
            "--json",
            "--radio",
            "toypacket",
            "--model",
            &m,
        ]);
        assert_eq!(o.code, 0, "{}", o.err);
        let j = one(&o);
        machine_schema("files", &j);
        let names: Vec<&str> = j["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["alpha.dat", "beta.dat", "gamma.dat"]);
        assert_eq!(j["entries"][0]["size"], 100);
        assert!(rig.sent().iter().all(|(p, _)| *p == GatePath::Read));
        let rig = files_rig("list");
        let t = rig.run(&["files", "list", "--radio", "toypacket", "--model", &m]);
        assert_eq!(t.code, 0, "{}", t.err);
        assert!(t.out.contains("0\talpha.dat\t100"), "{}", t.out);
    }

    #[test]
    fn files_export_stores_the_entry_and_reports_it() {
        let rig = files_rig("export_0");
        let d = Dir::new("files-export");
        let m = model();
        let out = d.path("out");
        std::fs::create_dir_all(&out).unwrap();
        let args = [
            "files",
            "export",
            "--json",
            "--radio",
            "toypacket",
            "--model",
            &m,
            "--entry",
            "0",
            "--out-dir",
            &out,
        ];
        let o = rig.run(&args);
        assert_eq!(o.code, 0, "{}", o.err);
        let j = one(&o);
        machine_schema("file_export", &j);
        let want = std::fs::read(conformance("toypacket/files/entry_0.bin")).unwrap();
        assert_eq!(std::fs::read(j["path"].as_str().unwrap()).unwrap(), want);
        assert_eq!(j["already_present"], false);
        assert_eq!(j["name"], "alpha.dat");
        // the text form, over an identical file
        let rig = files_rig("export_0");
        let t = rig.run(&[
            "files",
            "export",
            "--radio",
            "toypacket",
            "--model",
            &m,
            "--entry",
            "0",
            "--out-dir",
            &out,
        ]);
        assert_eq!(t.code, 0, "{}", t.err);
        assert!(t.out.contains("already present"), "{}", t.out);
    }

    #[test]
    fn files_delete_and_write_are_refused_before_any_port_is_opened() {
        let m = model();
        for action in ["delete", "write"] {
            let rig = files_rig("refused_delete");
            let o = rig.run(&[
                "files",
                action,
                "--json",
                "--radio",
                "toypacket",
                "--model",
                &m,
            ]);
            assert_eq!(o.code, 4, "{action}: {}", o.err);
            assert_eq!(one(&o)["code"], "file-change-refused");
            assert_eq!(rig.opens(), 0);
            assert!(rig.sent().is_empty());
            let t = rig.run(&["files", action, "--radio", "toypacket", "--model", &m]);
            assert!(
                t.err.contains("file-change-refused") && t.err.contains("read-only"),
                "{}",
                t.err
            );
        }
    }

    #[test]
    fn files_usage_errors_open_nothing() {
        let m = model();
        let rig = files_rig("list");
        for args in [
            vec![
                "files",
                "export",
                "--radio",
                "toypacket",
                "--model",
                &m,
                "--out-dir",
                "x",
            ],
            vec![
                "files",
                "export",
                "--radio",
                "toypacket",
                "--model",
                &m,
                "--entry",
                "0",
            ],
            vec![
                "files",
                "export",
                "--radio",
                "toypacket",
                "--model",
                &m,
                "--entry",
                "x",
                "--out-dir",
                "x",
            ],
            vec!["files", "rename", "--radio", "toypacket", "--model", &m],
            vec!["files", "list", "--radio", "toypacket", "--model", "nope"],
        ] {
            let o = rig.run(&args);
            assert_eq!(o.code, 2, "{args:?}: {}", o.err);
        }
        assert_eq!(rig.opens(), 0);
    }

    #[test]
    fn the_files_help_says_the_session_is_read_only() {
        let o = crate::common::cli(&["files", "--help"]);
        assert!(o.out.contains("read-only"), "{}", o.out);
    }
}
