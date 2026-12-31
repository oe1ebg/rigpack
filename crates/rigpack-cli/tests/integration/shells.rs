//! The lookup and edit subcommands over the conformance corpus (SPEC R12, R13, R16, ADR 0030, 0031): every lookup case
//! and every api edit case of both packs through `rigpack_cli::run`, every `--json` value validated against
//! `spec/schema/cli_results.schema.json`.

use std::fs;
use std::path::PathBuf;

use serde_json::{json, Value};

use rigpack_conformance::{assert_result, json_file};

use crate::common::{cli, root, s, Dir, Out, PACKS};

const CLI_SCHEMA: &str = "cli_results.schema.json";
const REQUEST: u8 = 2;

fn cases(pack: &str, folder: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(root(pack).join(folder))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    v.sort();
    v
}

/// The command line of a lookup case, with its definition in the CLI schema; `None` for a function that has no
/// subcommand (`classify_ports`).
fn lookup_argv(call: &Value) -> Option<(Vec<String>, &'static str)> {
    let mut words: Vec<String> = Vec::new();
    let def = match call["fn"].as_str().unwrap() {
        "dict_lookup" => {
            words.push("lookup".into());
            "lookup"
        }
        "dict_search" => {
            words.push("search".into());
            "search"
        }
        "command_describe" => {
            words.push("describe".into());
            "describe"
        }
        "spec_version" => {
            words.push("version".into());
            "version"
        }
        "link_settings" => {
            words.push("link".into());
            "link"
        }
        _ => return None,
    };
    let args: Vec<String> = call["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap().to_owned())
        .collect();
    for (k, v) in call["options"].as_object().into_iter().flatten() {
        words.push(format!("--{k}"));
        words.push(v.to_string().trim_matches('"').to_owned());
    }
    words.push("--".into());
    words.extend(args);
    Some((words, def))
}

fn run(words: &[String]) -> Out {
    let mut full = vec!["--json".to_owned()];
    full.extend(words.iter().cloned());
    let refs: Vec<&str> = full.iter().map(String::as_str).collect();
    cli(&refs)
}

fn value(o: &Out) -> Value {
    serde_json::from_str(o.out.trim()).unwrap_or_else(|e| panic!("{}: {e}: {}", o.out, o.err))
}

#[test]
fn every_lookup_case_prints_the_recorded_result_or_names_the_error_kind() {
    let mut mapped = 0;
    let mut total = 0;
    for (pack, _) in PACKS {
        for folder in ["lookup", "ports"] {
            for path in cases(pack, folder) {
                total += 1;
                let case = json_file(&path);
                let Some((words, def)) = lookup_argv(&case["call"]) else {
                    continue;
                };
                mapped += 1;
                let o = run(&words);
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                let expect = &case["expect"];
                if expect["kind"] == "error" {
                    let kind = expect["error"].as_str().unwrap();
                    assert_ne!(o.code, 0, "{pack} {name}");
                    assert!(
                        o.err.starts_with(&format!("{kind}:")),
                        "{pack} {name}: {}",
                        o.err
                    );
                    if kind == "request" {
                        assert_eq!(o.code, REQUEST, "{pack} {name}");
                    }
                    continue;
                }
                assert_eq!(o.code, 0, "{pack} {name}: {}", o.err);
                let mut got = value(&o);
                assert_result(CLI_SCHEMA, Some(def), &got, &format!("{pack} {name}"));
                if def == "version" {
                    let packs: Vec<Value> = got["packs"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter(|p| p["id"] == pack)
                        .cloned()
                        .collect();
                    got["packs"] = Value::Array(packs);
                }
                assert_eq!(got, expect["result"], "{pack} {name}");
            }
        }
    }
    assert!(mapped >= 30, "{mapped} of {total} cases ran");
}

#[test]
fn the_lookup_subcommands_name_their_errors() {
    let o = run(&["link".into(), "toypacket".into()]);
    assert_ne!(o.code, 0);
    assert!(o.err.starts_with("unsupported:"), "{}", o.err);
    let o = run(&[
        "lookup".into(),
        "--pack".into(),
        "nosuch".into(),
        "x".into(),
    ]);
    assert_eq!(o.code, REQUEST);
    assert!(o.err.starts_with("request:"), "{}", o.err);
    let help = cli(&["--help"]).out;
    for name in [
        "lookup", "search", "describe", "version", "link", "channels", "settings", "ports",
    ] {
        assert!(help.contains(name), "{name}");
    }
    // `ports` keeps showing the class
    assert_eq!(cli(&["ports", "--json"]).code, 0);
}

// ---- the edit subcommands ----------------------------------------------------------------------------------------------

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.to_string())
        .collect()
}

/// The command line of an api edit case on `input`, writing to `out` when given.
fn edit_argv(call: &Value, input: &str, template: Option<&str>, out: Option<&str>) -> Vec<String> {
    let mut w: Vec<String> = Vec::new();
    let mut push = |xs: &[&str]| w.extend(xs.iter().map(|x| (*x).to_owned()));
    match call["fn"].as_str().unwrap() {
        "channels_set" => {
            push(&[
                "channels",
                "set",
                input,
                "--list",
                call["list"].as_str().unwrap(),
            ]);
            push(&[
                "--slot",
                &call["slot"].to_string(),
                "--values",
                &call["values"].to_string(),
            ]);
        }
        "channels_delete" => {
            push(&[
                "channels",
                "delete",
                input,
                "--list",
                call["list"].as_str().unwrap(),
            ]);
            for slot in strings(&call["slots"]) {
                push(&["--slot", &slot]);
            }
        }
        "channels_add" => {
            push(&[
                "channels",
                "add",
                input,
                "--list",
                call["list"].as_str().unwrap(),
                "--values",
                &call["values"].to_string(),
            ]);
            if let Some(at) = call.get("at") {
                push(&["--at", &at.to_string()]);
            }
        }
        "channels_duplicate" => {
            push(&[
                "channels",
                "duplicate",
                input,
                "--list",
                call["list"].as_str().unwrap(),
                "--slot",
                &call["slot"].to_string(),
            ]);
            if let Some(at) = call.get("at") {
                push(&["--at", &at.to_string()]);
            }
        }
        "channels_move" => push(&[
            "channels",
            "move",
            input,
            "--list",
            call["list"].as_str().unwrap(),
            "--slot",
            &call["slot"].to_string(),
            "--to",
            &call["to"].to_string(),
        ]),
        "channels_set_many" => push(&[
            "channels",
            "set-many",
            input,
            "--list",
            call["list"].as_str().unwrap(),
            "--items",
            &call["items"].to_string(),
        ]),
        "settings_set" => {
            push(&[
                "settings",
                "set",
                input,
                "--setting",
                call["setting"].as_str().unwrap(),
            ]);
            push(&["--value", &call["value"].to_string()]);
        }
        other => panic!("{other}"),
    }
    if let Some(t) = template {
        push(&["--template", t]);
    }
    if let Some(o) = out {
        push(&["-o", o]);
    }
    w
}

/// The side effects a result reports: its `effects`, or (set-many) those of its entries in order.
pub(crate) fn effects_of(result: &Value) -> Value {
    match result.get("effects") {
        Some(e) => e.clone(),
        None => Value::Array(
            result["entries"]
                .as_array()
                .into_iter()
                .flatten()
                .flat_map(|e| e["effects"].as_array().cloned().unwrap_or_default())
                .collect(),
        ),
    }
}

fn go(words: &[String]) -> Out {
    let refs: Vec<&str> = words.iter().map(String::as_str).collect();
    cli(&refs)
}

#[test]
fn every_api_edit_case_gives_the_recorded_bytes_or_refusal_through_the_cli() {
    let mut n = 0;
    for (pack, _) in PACKS {
        for path in cases(pack, "api_edits") {
            n += 1;
            let case = json_file(&path);
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            let base = root(pack).join(case["base"].as_str().unwrap());
            let d = Dir::new(&format!("edit-{pack}-{name}"));
            let out = d.path("out.json");
            let words = edit_argv(&case["call"], &s(&base), None, Some(&out));
            let o = go(&words);
            if case["outcome"]["kind"] == "error" {
                // a request error is a usage-class error that names its kind and writes nothing
                assert_eq!(o.code, 2, "{pack} {name}: {}", o.err);
                assert!(
                    o.err.contains(case["outcome"]["error"].as_str().unwrap()),
                    "{pack} {name}: {}",
                    o.err
                );
                assert!(!d.has("out.json"), "{pack} {name}");
                continue;
            }
            if case["outcome"]["kind"] == "refused" {
                assert_eq!(o.code, 4, "{pack} {name}: {}", o.err);
                assert!(!d.has("out.json"), "{pack} {name}");
                for f in case["outcome"]["findings"].as_array().unwrap() {
                    assert!(
                        o.err.contains(f["code"].as_str().unwrap()),
                        "{pack} {name}: {}",
                        o.err
                    );
                }
                continue;
            }
            assert_eq!(o.code, 0, "{pack} {name}: {}", o.err);
            if case["call"]["fn"] == "channels_delete" {
                // the text output prints one line per side effect (to stdout, as the document goes to -o)
                let n = case["outcome"]
                    .get("effects")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len);
                let got = o
                    .out
                    .lines()
                    .filter(|l| l.starts_with("side effect: "))
                    .count();
                assert_eq!(got, n, "{pack} {name}: the side effect lines: {}", o.out);
            }
            // the document, built with the secrets of the base file, is the expected file; over the base file as a
            // template too, where the pack's tables are fixed in size
            let expected = fs::read(
                root(pack)
                    .join("api_edits")
                    .join(case["outcome"]["file"].as_str().unwrap()),
            )
            .unwrap();
            let built = d.path("built.bin");
            let b = cli(&["import", &out, "-o", &built, "--secrets-from", &s(&base)]);
            assert_eq!(b.code, 0, "{pack} {name}: {}", b.err);
            assert_eq!(d.get("built.bin"), expected, "{pack} {name}");
            if pack == "toyclone" {
                let merged = d.path("merged.bin");
                let m = cli(&[
                    "import",
                    &out,
                    "-o",
                    &merged,
                    "--template",
                    &s(&base),
                    "--secrets-from",
                    &s(&base),
                ]);
                assert_eq!(m.code, 0, "{pack} {name}: {}", m.err);
                assert_eq!(d.get("merged.bin"), expected, "{pack} {name}");
            }
            // with --json the result carries the document, and it is the one that was written
            let mut with_json = vec!["--json".to_owned()];
            with_json.extend(words);
            let j = value(&go(&with_json));
            let def = match case["call"]["fn"].as_str().unwrap() {
                f @ ("channels_set" | "channels_delete" | "channels_add" | "channels_duplicate"
                | "channels_move" | "channels_set_many") => f,
                _ => "settings_set",
            };
            assert_result(CLI_SCHEMA, Some(def), &j, &format!("{pack} {name}"));
            if case["call"]["fn"] == "channels_delete" {
                // a delete always reports its effects: those of the case, or none
                let want = case["outcome"]
                    .get("effects")
                    .cloned()
                    .unwrap_or_else(|| json!([]));
                assert_eq!(j["effects"], want, "{pack} {name}: the side effects");
            } else if let Some(effects) = case["outcome"].get("effects") {
                assert_eq!(&effects_of(&j), effects, "{pack} {name}: the side effects");
            }
            assert_eq!(
                j["document"],
                serde_json::from_slice::<Value>(&d.get("out.json")).unwrap()
            );
        }
    }
    assert_eq!(n, 85, "every case ran");
}

#[test]
fn no_edit_changes_its_input_or_its_template() {
    for (pack, _) in PACKS {
        let mut kinds = Vec::new();
        for path in cases(pack, "api_edits") {
            let case = json_file(&path);
            if case["outcome"]["kind"] != "bytes" {
                continue;
            }
            let kind = case["call"]["fn"].as_str().unwrap().to_owned();
            if kinds.contains(&kind) {
                continue;
            }
            kinds.push(kind.clone());
            let d = Dir::new(&format!("same-{pack}-{kind}"));
            let base = root(pack).join(case["base"].as_str().unwrap());
            let input = d.path("input.bin");
            fs::copy(&base, &input).unwrap();
            let (bytes, mtime) = (
                d.get("input.bin"),
                fs::metadata(&input).unwrap().modified().unwrap(),
            );
            // to a new file and to stdout
            for out in [Some(d.path("new.json")), None] {
                let o = go(&edit_argv(&case["call"], &input, None, out.as_deref()));
                assert_eq!(o.code, 0, "{pack} {kind}: {}", o.err);
                assert_eq!(d.get("input.bin"), bytes, "{pack} {kind}");
                assert_eq!(
                    fs::metadata(&input).unwrap().modified().unwrap(),
                    mtime,
                    "{pack} {kind}"
                );
            }
            // an output that is the input is refused before anything is written
            let o = go(&edit_argv(&case["call"], &input, None, Some(&input)));
            assert_ne!(o.code, 0, "{pack} {kind}");
            assert_eq!(d.get("input.bin"), bytes, "{pack} {kind}");
            // and so is an output that is the template of a document input
            let doc = d.path("doc.json");
            let export = cli(&["export", &input, "--lossless", "-o", &doc]);
            assert_eq!(export.code, 0, "{}", export.err);
            let o = go(&edit_argv(&case["call"], &doc, Some(&input), Some(&input)));
            assert_ne!(o.code, 0, "{pack} {kind}");
            assert_eq!(d.get("input.bin"), bytes, "{pack} {kind}");
            // a document input with its template gives the document of the radio file input
            let from_file = go(&edit_argv(&case["call"], &input, None, None));
            let from_doc = go(&edit_argv(&case["call"], &doc, Some(&input), None));
            assert_eq!(from_file.out, from_doc.out, "{pack} {kind}");
        }
        assert_eq!(kinds.len(), 7, "{pack}: every kind of edit");
    }
}

#[test]
fn the_get_actions_of_both_packs_follow_their_schemas() {
    for (pack, _) in PACKS {
        let first = cases(pack, "api_edits").remove(0);
        let case = json_file(&first);
        let base = s(&root(pack).join(case["base"].as_str().unwrap()));
        let lists = value(&cli(&["--json", "channels", "list", "--pack", pack]));
        assert_result(CLI_SCHEMA, Some("channel_lists"), &lists, pack);
        assert_eq!(value(&cli(&["--json", "channels", "list", &base])), lists);
        for l in lists["lists"].as_array().unwrap() {
            let list = l["list"].as_str().unwrap();
            // the groups of toypacket live in the named file, not in its images
            let named = s(&root(pack).join("files/named_a.tpn"));
            // the marks, spots and crews live in the tagged images
            let tagged = s(&root(pack).join("files/image_d_tagged.tpimg"));
            // the teams live in their own image
            let teams = s(&root(pack).join("files/image_d_teams.tpimg"));
            // the dual rows live in their own file
            let dual = s(&root(pack).join("files/dual_a.tpd"));
            // the numbered places live in their own file
            let numbered = s(&root(pack).join("files/numbered_a.tpq"));
            let file = match list {
                "tp.numbered" => &numbered,
                "tp.dual_rows" => &dual,
                "tp.groups" => &named,
                "tp.marks" | "tp.spots" | "tp.crews" => &tagged,
                "tp.teams" => &teams,
                _ => &base,
            };
            let got = value(&cli(&["--json", "channels", "get", file, "--list", list]));
            assert_result(CLI_SCHEMA, Some("channels_get"), &got, pack);
            assert_eq!(
                got["count"],
                json!(got["entries"].as_array().unwrap().len())
            );
        }
        let all = value(&cli(&["--json", "settings", "get", &base]));
        assert_result(CLI_SCHEMA, Some("settings_get"), &all, pack);
        let key = all["settings"][0]["key"].as_str().unwrap();
        let one = value(&cli(&[
            "--json",
            "settings",
            "get",
            &base,
            "--setting",
            key,
        ]));
        assert_eq!(one["settings"], json!([all["settings"][0]]));
    }
}

#[test]
fn the_list_and_get_actions_give_the_limits_of_toypacket() {
    let lists = value(&cli(&["--json", "channels", "list", "--pack", "toypacket"]));
    assert_eq!(lists["lists"][0]["limits"], json!({"minimum": 1}));
    assert_eq!(lists["lists"][1]["limits"], json!({"capacity": 6}));
    let get = |name: &str, list: &str| {
        let file = s(&root("toypacket").join("files").join(name));
        value(&cli(&["--json", "channels", "get", &file, "--list", list]))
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

// ---- what the MCP tests compare with ---------------------------------------------------------------------------------

/// One MCP tool call that must give what a subcommand prints.
pub(crate) struct ToolCase {
    pub name: String,
    pub tool: &'static str,
    pub args: Value,
    /// The `--json` value of the subcommand; `None` when the case is an error.
    pub expected: Option<Value>,
    /// The definition of the tool's result in the MCP schema.
    pub def: &'static str,
}

/// The lookup cases of both packs as tool calls, with the value of the matching subcommand.
pub(crate) fn lookup_tool_cases() -> Vec<ToolCase> {
    let mut out = Vec::new();
    for (pack, _) in PACKS {
        for path in cases(pack, "lookup") {
            let case = json_file(&path);
            let call = &case["call"];
            let Some((words, _)) = lookup_argv(call) else {
                continue;
            };
            let a = call["args"].as_array().unwrap();
            let opts = call["options"].as_object().cloned().unwrap_or_default();
            let mut args = serde_json::Map::new();
            for (k, v) in opts {
                args.insert(k, v);
            }
            let (tool, def) = match call["fn"].as_str().unwrap() {
                "dict_lookup" => {
                    args.insert("key".into(), a[0].clone());
                    ("lookup_key", "lookup_key")
                }
                "dict_search" => {
                    args.insert("query".into(), a[0].clone());
                    ("lookup_search", "lookup_search")
                }
                "command_describe" => {
                    args.insert("pack".into(), a[0].clone());
                    args.insert("frame".into(), a[1].clone());
                    ("lookup_command", "lookup_command")
                }
                "spec_version" => ("lookup_version", "lookup_version"),
                _ => {
                    args.insert("pack".into(), a[0].clone());
                    ("lookup_link", "lookup_link")
                }
            };
            let o = run(&words);
            let expected = (o.code == 0).then(|| value(&o));
            out.push(ToolCase {
                name: format!("{pack}/{}", path.file_stem().unwrap().to_string_lossy()),
                tool,
                args: Value::Object(args),
                expected,
                def,
            });
        }
    }
    out
}

/// One api edit case as a doc tool call on the base file, with the base path and the `--json` result of the CLI.
pub(crate) struct DocCase {
    pub name: String,
    pub pack: &'static str,
    pub tool: &'static str,
    pub args: Value,
    pub base: String,
    pub cli: Value,
    pub expected_bytes: Option<Vec<u8>>,
    /// The side effects the case expects (the corpus `effects`), and the codes of its refusal findings.
    pub effects: Option<Value>,
    pub codes: Vec<String>,
    /// The error kind that the case ends with (a request error: the tool fails and the CLI has no JSON result).
    pub error: Option<String>,
}

pub(crate) fn doc_cases() -> Vec<DocCase> {
    let mut out = Vec::new();
    for (pack, _) in PACKS {
        for path in cases(pack, "api_edits") {
            let case = json_file(&path);
            let call = &case["call"];
            let base = s(&root(pack).join(case["base"].as_str().unwrap()));
            let mut args = serde_json::Map::new();
            args.insert("path".into(), json!(base));
            let tool = match call["fn"].as_str().unwrap() {
                "channels_set" => {
                    for k in ["list", "slot", "values"] {
                        args.insert(k.into(), call[k].clone());
                    }
                    "doc_channels_set"
                }
                "channels_delete" => {
                    for k in ["list", "slots"] {
                        args.insert(k.into(), call[k].clone());
                    }
                    "doc_channels_delete"
                }
                "channels_add" => {
                    for k in ["list", "values", "at"] {
                        if let Some(v) = call.get(k) {
                            args.insert(k.into(), v.clone());
                        }
                    }
                    "doc_channels_add"
                }
                "channels_duplicate" => {
                    for k in ["list", "slot", "at"] {
                        if let Some(v) = call.get(k) {
                            args.insert(k.into(), v.clone());
                        }
                    }
                    "doc_channels_duplicate"
                }
                "channels_move" => {
                    for k in ["list", "slot", "to"] {
                        args.insert(k.into(), call[k].clone());
                    }
                    "doc_channels_move"
                }
                "channels_set_many" => {
                    for k in ["list", "items"] {
                        args.insert(k.into(), call[k].clone());
                    }
                    "doc_channels_set_many"
                }
                _ => {
                    for k in ["setting", "value"] {
                        args.insert(k.into(), call[k].clone());
                    }
                    "doc_settings_set"
                }
            };
            let words = edit_argv(call, &base, None, None);
            let mut with_json = vec!["--json".to_owned()];
            with_json.extend(words);
            let o = go(&with_json);
            let error = (case["outcome"]["kind"] == "error")
                .then(|| case["outcome"]["error"].as_str().unwrap().to_owned());
            let expected_bytes = (case["outcome"]["kind"] == "bytes").then(|| {
                fs::read(
                    root(pack)
                        .join("api_edits")
                        .join(case["outcome"]["file"].as_str().unwrap()),
                )
                .unwrap()
            });
            out.push(DocCase {
                name: format!("{pack}/{}", path.file_stem().unwrap().to_string_lossy()),
                pack,
                tool,
                args: Value::Object(args),
                base,
                cli: if error.is_some() {
                    Value::Null
                } else {
                    value(&o)
                },
                expected_bytes,
                effects: case["outcome"].get("effects").cloned(),
                codes: case["outcome"]["findings"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|f| f["code"].as_str().unwrap().to_owned())
                    .collect(),
                error,
            });
        }
    }
    out
}

/// The `references` that the get actions and the doc tools give: the tagged crew list, the plain member list, the
/// priority of a list (a single reference), the team columns whose targets declare no name, and the scan list setting. `get(pack, file, list or setting)` returns the column or the setting.
pub(crate) fn expected_references() -> [(
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    Value,
); 6] {
    let ne = |field: &str, value: &str| json!([{"field": field, "op": "ne", "value": value, "values": null}]);
    [
        (
            "toypacket",
            "image_d_tagged.tpimg",
            "tp.crews",
            "crew",
            json!([
            {"list": "tp.marks", "base": 0, "none": [], "target_key": "target", "tag": {"key": "kind", "value": 0}},
            {"list": "tp.spots", "base": 0, "none": [], "target_key": "target", "tag": {"key": "kind", "value": 1},
             "eligible": ne("name", "Sp1")}]),
        ),
        (
            "toypacket",
            "image_d_lists.tpimg",
            "tp.lists",
            "members",
            json!([
            {"list": "tp.channels", "base": 1, "none": [0], "name_key": "name", "substitute_key": "freq_khz",
             "eligible": ne("name", "Air")}]),
        ),
        (
            "toypacket",
            "image_d_lists.tpimg",
            "tp.lists",
            "priority",
            json!([
            {"list": "tp.channels", "base": 1, "none": [0], "name_key": "name", "substitute_key": "freq_khz",
             "eligible": ne("mode", "AM")}]),
        ),
        (
            "toypacket",
            "image_d_teams.tpimg",
            "tp.teams",
            "members",
            json!([{"list": "tp.marks", "base": 0, "none": []}]),
        ),
        (
            "toypacket",
            "image_d_teams.tpimg",
            "tp.teams",
            "lead",
            json!([{"list": "tp.marks", "base": 0, "none": [255]}]),
        ),
        (
            "toyclone",
            "image_a_basic.tcimg",
            "",
            "scan_list",
            json!([
            {"list": "tc.channels", "base": 0, "none": []}]),
        ),
    ]
}

pub(crate) fn named<'a>(got: &'a Value, shape: &str, key: &str) -> &'a Value {
    got[shape]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["key"] == key)
        .unwrap()
}

#[test]
fn the_get_actions_give_the_references_of_a_column_and_a_setting() {
    for (pack, name, list, key, want) in expected_references() {
        let file = s(&root(pack).join("files").join(name));
        let (words, result, shape) = if list.is_empty() {
            (
                vec!["--json", "settings", "--setting", key, "get", &file],
                "settings_get",
                "settings",
            )
        } else {
            (
                vec!["--json", "channels", "get", &file, "--list", list],
                "channels_get",
                "columns",
            )
        };
        let got = value(&cli(&words));
        assert_result(CLI_SCHEMA, Some(result), &got, key);
        assert_eq!(named(&got, shape, key)["references"], want, "{key}");
    }
}
