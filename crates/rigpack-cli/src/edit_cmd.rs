//! `channels list|get|set|delete|add|duplicate|move|set-many` and `settings get|set`: the ten edit functions of the
//! binding API (ADR 0030, 0031, 0043) as subcommands. The glue below ([`load`], [`run_edit`], [`lists`]) is shared with the MCP `doc_*` tools: every one of them
//! calls the same `rigpack_codec::edit_api` function as the bindings, and the rules are not copied here.
//!
//! The input of an edit is a radio file (found by content; its lossless export is the document and the file itself is
//! the template) or a document file (JSON or YAML) with an optional template file that holds the redacted secrets. An
//! edit never changes its input or its template: the edited lossless document goes to `-o OUT` or to stdout, and an
//! `-o` that names the input or the template is refused before anything is written.

use std::path::Path;

use serde_json::{json, Value};

use rigpack_codec::edit_api;
use rigpack_codec::yaml::{document_from_yaml, document_to_yaml};
use rigpack_codec::{Error, ExportMode, ExportOptions, Kit};

use crate::util::{error_exit, line, read, write};
use crate::{Call, FAILED, NOT_IMPLEMENTED, OK, REFUSED};

/// A document with the file that holds its redacted secrets.
pub(crate) struct Loaded {
    pub document: Value,
    pub template: Option<Vec<u8>>,
}

/// The document of an input: a radio file (detected by content, its lossless export, the file is its own template) or a
/// document text (JSON or YAML) with the optional `template` file.
pub(crate) fn load(kit: &Kit, input: &[u8], template: Option<&[u8]>) -> Result<Loaded, Error> {
    match kit.parse(input) {
        Ok(parsed) => {
            let document = parsed.export(ExportOptions {
                mode: ExportMode::Lossless,
            })?;
            Ok(Loaded {
                document,
                template: Some(input.to_vec()),
            })
        }
        Err(file_error) => {
            let document = std::str::from_utf8(input)
                .ok()
                .and_then(|t| document_from_yaml(t).ok())
                .filter(Value::is_object);
            match document {
                Some(document) => Ok(Loaded {
                    document,
                    template: template.map(<[u8]>::to_vec),
                }),
                None => Err(file_error),
            }
        }
    }
}

/// The pack of a document.
pub(crate) fn pack_of(document: &Value) -> Option<&str> {
    document.get("pack").and_then(Value::as_str)
}

/// One edit function with its arguments.
pub(crate) enum EditCall<'a> {
    ChannelsGet {
        list: &'a str,
    },
    ChannelsSet {
        list: &'a str,
        slot: i64,
        values: &'a Value,
    },
    ChannelsDelete {
        list: &'a str,
        slots: &'a [i64],
    },
    ChannelsAdd {
        list: &'a str,
        values: &'a Value,
        at: Option<i64>,
    },
    ChannelsDuplicate {
        list: &'a str,
        slot: i64,
        at: Option<i64>,
    },
    ChannelsMove {
        list: &'a str,
        slot: i64,
        to: i64,
    },
    ChannelsSetMany {
        list: &'a str,
        items: &'a [(i64, Value)],
    },
    SettingsGet {
        setting: Option<&'a str>,
    },
    SettingsSet {
        setting: &'a str,
        value: &'a Value,
    },
}

/// The JSON value of a result of the edit API.
macro_rules! json_of {
    ($v:expr) => {
        serde_json::to_value($v).map_err(Error::from)?
    };
}

/// The lists of a pack, as the binding returns them.
pub(crate) fn lists(kit: &Kit, pack: &str) -> Result<Value, Error> {
    let lists = edit_api::channel_lists(kit, pack)?;
    Ok(json!({"pack": pack, "lists": json_of!(&lists)}))
}

/// Run an edit function on a loaded document: its result facts (a JSON object; `document` is the edited document, null
/// when the rules refused the edit).
pub(crate) fn run_edit(kit: &Kit, loaded: &Loaded, call: &EditCall) -> Result<Value, Error> {
    let parsed = edit_api::parsed_document(kit, &loaded.document, loaded.template.as_deref())?;
    Ok(match call {
        EditCall::ChannelsGet { list } => json_of!(&edit_api::channels_get(kit, &parsed, list)?),
        EditCall::SettingsGet { setting } => {
            json_of!(&edit_api::settings_get(kit, &parsed, *setting)?)
        }
        EditCall::ChannelsSet { list, slot, values } => {
            json_of!(&edit_api::channels_set(kit, &parsed, list, *slot, values)?)
        }
        EditCall::ChannelsDelete { list, slots } => {
            json_of!(&edit_api::channels_delete(kit, &parsed, list, slots)?)
        }
        EditCall::SettingsSet { setting, value } => {
            json_of!(&edit_api::settings_set(kit, &parsed, setting, value)?)
        }
        EditCall::ChannelsAdd { list, values, at } => {
            json_of!(&edit_api::channels_add(kit, &parsed, list, values, *at)?)
        }
        EditCall::ChannelsDuplicate { list, slot, at } => {
            json_of!(&edit_api::channels_duplicate(
                kit, &parsed, list, *slot, *at
            )?)
        }
        EditCall::ChannelsMove { list, slot, to } => {
            json_of!(&edit_api::channels_move(kit, &parsed, list, *slot, *to)?)
        }
        EditCall::ChannelsSetMany { list, items } => {
            json_of!(&edit_api::channels_set_many(kit, &parsed, list, items)?)
        }
    })
}

/// The items of a `channels_set_many` call: a JSON list of `{slot, values}`; anything else is a request error.
pub(crate) fn parse_items(v: &Value) -> Result<Vec<(i64, Value)>, Error> {
    edit_api::parse_items(v)
}

/// The text of a document: pretty JSON, or YAML (as `export` writes it).
fn render(doc: &Value, yaml: bool) -> String {
    if yaml {
        document_to_yaml(doc)
    } else {
        let mut s = serde_json::to_string_pretty(doc).unwrap_or_default();
        s.push('\n');
        s
    }
}

// ---- the subcommands -------------------------------------------------------------------------------------------------

/// The path as the file system resolves it, also for a file that does not exist yet.
fn resolved(path: &str) -> Option<std::path::PathBuf> {
    let p = Path::new(path);
    if let Ok(c) = std::fs::canonicalize(p) {
        return Some(c);
    }
    let name = p.file_name()?;
    let parent = match p.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    };
    Some(std::fs::canonicalize(parent).ok()?.join(name))
}

/// Do both paths name one file, also through a link? shortcut: a hard link is seen on Unix only, std has no stable file
/// id for Windows.
pub(crate) fn same_file(a: &str, b: &str) -> bool {
    #[cfg(unix)]
    if let (Ok(x), Ok(y)) = (std::fs::metadata(a), std::fs::metadata(b)) {
        use std::os::unix::fs::MetadataExt;
        return (x.dev(), x.ino()) == (y.dev(), y.ino());
    }
    a == b || matches!((resolved(a), resolved(b)), (Some(x), Some(y)) if x == y)
}

fn json_arg(call: &mut Call, name: &str) -> Result<Option<Value>, u8> {
    match call.values.one(name) {
        None => Ok(None),
        Some(text) => match serde_json::from_str(text) {
            Ok(v) => Ok(Some(v)),
            Err(e) => {
                line(call.err, &format!("--{name}: not JSON: {e}"));
                Err(NOT_IMPLEMENTED)
            }
        },
    }
}

fn slots(call: &mut Call) -> Result<Vec<i64>, u8> {
    let mut out = Vec::new();
    for s in call.values.many("slot") {
        match s.parse() {
            Ok(n) => out.push(n),
            Err(_) => {
                line(call.err, &format!("--slot {s:?} is not a whole number"));
                return Err(NOT_IMPLEMENTED);
            }
        }
    }
    Ok(out)
}

/// A whole-number option that only some actions take: `Ok(None)` when it is not given, a usage error that names the
/// option when it is malformed or the action does not use it.
fn number(call: &mut Call, name: &str, actions: &[&str], action: &str) -> Result<Option<i64>, u8> {
    let Some(text) = call.values.one(name).map(str::to_owned) else {
        return Ok(None);
    };
    if !actions.contains(&action) {
        line(
            call.err,
            &format!("--{name} is not an option of channels {action}"),
        );
        return Err(NOT_IMPLEMENTED);
    }
    match text.parse() {
        Ok(n) => Ok(Some(n)),
        Err(_) => {
            line(
                call.err,
                &format!("--{name} {text:?} is not a whole number"),
            );
            Err(NOT_IMPLEMENTED)
        }
    }
}

fn need<'a>(call: &mut Call, v: Option<&'a str>, what: &str, action: &str) -> Result<&'a str, u8> {
    v.ok_or_else(|| {
        line(call.err, &format!("{action} needs --{what}"));
        NOT_IMPLEMENTED
    })
}

fn findings(call: &mut Call, facts: &Value) {
    for f in facts["findings"].as_array().into_iter().flatten() {
        let at = f
            .get("offset")
            .and_then(Value::as_u64)
            .map(|o| format!(" at {o}"))
            .unwrap_or_default();
        line(
            call.err,
            &format!(
                "  {} {} [{}]{at}: {}",
                f["severity"].as_str().unwrap_or_default(),
                f["code"].as_str().unwrap_or_default(),
                f["region"].as_str().unwrap_or_default(),
                f["message"].as_str().unwrap_or_default()
            ),
        );
    }
}

fn print_json(call: &mut Call, v: &Value) {
    line(call.out, &serde_json::to_string(v).unwrap_or_default());
}

/// The input and template of an edit subcommand, loaded.
fn input(call: &mut Call) -> Result<(Loaded, String, Option<String>), u8> {
    let Some(path) = call.values.one("input").map(str::to_owned) else {
        line(call.err, "the action needs INPUT");
        return Err(NOT_IMPLEMENTED);
    };
    let template_path = call.values.one("template").map(str::to_owned);
    let Some(bytes) = read(call, &path) else {
        return Err(FAILED);
    };
    let template = match &template_path {
        Some(t) => Some(read(call, t).ok_or(FAILED)?),
        None => None,
    };
    match load(call.kit, &bytes, template.as_deref()) {
        Ok(l) => Ok((l, path, template_path)),
        Err(e) => {
            line(call.err, &format!("{path}: {}", crate::util::kind_of(&e)));
            Err(error_exit(call, &e))
        }
    }
}

/// The result of a get action: JSON, or one line per item.
fn show_get(call: &mut Call, facts: &Value, text: fn(&Value) -> Vec<String>) {
    if call.json {
        print_json(call, facts);
    } else {
        for l in text(facts) {
            line(call.out, &l);
        }
    }
}

fn lists_text(v: &Value) -> Vec<String> {
    v["lists"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|l| {
            format!(
                "{} (path {}, address {})",
                l["list"].as_str().unwrap_or_default(),
                l["path"].as_str().unwrap_or_default(),
                l["address"].as_str().unwrap_or_default()
            )
        })
        .collect()
}

fn entries_text(v: &Value) -> Vec<String> {
    let mut out = vec![format!("{} entries in {}", v["count"], v["list"])];
    for l in v["locked"].as_array().into_iter().flatten() {
        out.push(format!(
            "slot {}: {} is locked by {}",
            l["slot"],
            l["key"].as_str().unwrap_or_default(),
            l["blocked_by"].as_str().unwrap_or_default()
        ));
    }
    out.extend(
        v["entries"]
            .as_array()
            .into_iter()
            .flatten()
            .map(Value::to_string),
    );
    out
}

fn settings_text(v: &Value) -> Vec<String> {
    v["settings"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|s| {
            let locked = match (s["editable"].as_bool(), s["blocked_by"].as_str()) {
                (Some(false), Some(by)) => format!(" [locked by {by}]"),
                _ => String::new(),
            };
            format!(
                "{} = {} ({}){locked}",
                s["key"].as_str().unwrap_or_default(),
                s["value"],
                s["type"].as_str().unwrap_or_default()
            )
        })
        .collect()
}

/// One line per side effect that an applied edit made (to stderr when the document goes to stdout).
fn effects(call: &mut Call, facts: &Value, to_stdout: bool) {
    let nested = facts["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|x| x["effects"].as_array().into_iter().flatten());
    for e in facts["effects"]
        .as_array()
        .into_iter()
        .flatten()
        .chain(nested)
    {
        let text = format!(
            "side effect: {} {}: {} -> {} (caused by {})",
            e["action"].as_str().unwrap_or_default(),
            e["target"].as_str().unwrap_or_default(),
            e["old"],
            e["new"],
            e["cause"].as_str().unwrap_or_default()
        );
        if to_stdout {
            line(call.out, &text);
        } else {
            line(call.err, &text);
        }
    }
}

/// The result of a set or delete action: the refusal (no file written), or the edited document to `-o` or stdout.
fn finish_edit(call: &mut Call, facts: Value, input: &str, template: Option<&str>) -> u8 {
    if facts["applied"] != json!(true) {
        line(call.err, "the edit was refused:");
        findings(call, &facts);
        if call.json {
            print_json(call, &facts);
        }
        return REFUSED;
    }
    let yaml = match call.values.one("format").unwrap_or("json") {
        "json" => false,
        "yaml" => true,
        other => {
            line(
                call.err,
                &format!("--format {other:?}: expected json or yaml"),
            );
            return NOT_IMPLEMENTED;
        }
    };
    let out_path = call.values.one("out").map(str::to_owned);
    if let Some(path) = &out_path {
        if same_file(path, input) || template.is_some_and(|t| same_file(path, t)) {
            line(
                call.err,
                &format!("-o {path}: the output is the input or the template; an edit never changes its input"),
            );
            return NOT_IMPLEMENTED;
        }
        let text = render(&facts["document"], yaml);
        if !write(call, path, text.as_bytes()) {
            return FAILED;
        }
    }
    if call.json {
        print_json(call, &facts);
    } else if let Some(path) = &out_path {
        line(call.out, &format!("wrote {path}"));
        effects(call, &facts, true);
    } else {
        let _ = std::io::Write::write_all(call.out, render(&facts["document"], yaml).as_bytes());
        effects(call, &facts, false);
    }
    OK
}

/// `channels list|get|set|delete`.
pub(crate) fn channels(call: &mut Call) -> u8 {
    let action = call.values.one("action").unwrap_or_default().to_owned();
    let list = call.values.one("list").map(str::to_owned);
    match action.as_str() {
        "list" => {
            for name in ["at", "to", "items", "values", "slot"] {
                if call.values.one(name).is_some() || !call.values.many(name).is_empty() {
                    line(
                        call.err,
                        &format!("--{name} is not an option of channels list"),
                    );
                    return NOT_IMPLEMENTED;
                }
            }
            let pack = call.values.one("pack").map(str::to_owned);
            let has_input = call.values.one("input").is_some();
            let pack = match (pack, has_input) {
                (Some(p), false) => p,
                (None, true) => match input(call) {
                    Ok((l, _, _)) => match pack_of(&l.document) {
                        Some(p) => p.to_owned(),
                        None => {
                            line(call.err, "the document names no pack");
                            return FAILED;
                        }
                    },
                    Err(code) => return code,
                },
                _ => {
                    line(
                        call.err,
                        "channels list needs exactly one of --pack and INPUT",
                    );
                    return NOT_IMPLEMENTED;
                }
            };
            match lists(call.kit, &pack) {
                Ok(v) => {
                    show_get(call, &v, lists_text);
                    OK
                }
                Err(e) => error_exit(call, &e),
            }
        }
        "get" | "set" | "delete" | "add" | "duplicate" | "move" | "set-many" => {
            let (loaded, path, template) = match input(call) {
                Ok(x) => x,
                Err(code) => return code,
            };
            let list = match need(call, list.as_deref(), "list", &format!("channels {action}")) {
                Ok(l) => l.to_owned(),
                Err(code) => return code,
            };
            let slot_list = match slots(call) {
                Ok(s) => s,
                Err(code) => return code,
            };
            let values = match json_arg(call, "values") {
                Ok(v) => v,
                Err(code) => return code,
            };
            let values = values.unwrap_or(Value::Null);
            let at = match number(call, "at", &["add", "duplicate"], &action) {
                Ok(n) => n,
                Err(code) => return code,
            };
            let to = match number(call, "to", &["move"], &action) {
                Ok(n) => n,
                Err(code) => return code,
            };
            let items = match json_arg(call, "items") {
                Ok(Some(_)) if action != "set-many" => {
                    line(
                        call.err,
                        &format!("--items is not an option of channels {action}"),
                    );
                    return NOT_IMPLEMENTED;
                }
                Ok(v) => v,
                Err(code) => return code,
            };
            if !matches!(action.as_str(), "set" | "add") && call.values.one("values").is_some() {
                line(
                    call.err,
                    &format!("--values is not an option of channels {action}"),
                );
                return NOT_IMPLEMENTED;
            }
            let parsed_items = match (&items, action.as_str()) {
                (Some(v), "set-many") => match parse_items(v) {
                    Ok(i) => i,
                    Err(_) => {
                        line(
                            call.err,
                            "--items: expected a JSON list of {slot, values} objects",
                        );
                        return NOT_IMPLEMENTED;
                    }
                },
                (None, "set-many") => {
                    line(call.err, "channels set-many needs --items, a JSON list");
                    return NOT_IMPLEMENTED;
                }
                _ => Vec::new(),
            };
            let one_slot = |call: &mut Call| -> Result<i64, u8> {
                match slot_list[..] {
                    [slot] => Ok(slot),
                    _ => {
                        line(
                            call.err,
                            &format!("channels {action} needs exactly one --slot"),
                        );
                        Err(NOT_IMPLEMENTED)
                    }
                }
            };
            let edit = match action.as_str() {
                "get" => EditCall::ChannelsGet { list: &list },
                "add" => {
                    if !values.is_object() {
                        line(call.err, "channels add needs --values, a JSON object");
                        return NOT_IMPLEMENTED;
                    }
                    if !slot_list.is_empty() {
                        line(call.err, "--slot is not an option of channels add");
                        return NOT_IMPLEMENTED;
                    }
                    EditCall::ChannelsAdd {
                        list: &list,
                        values: &values,
                        at,
                    }
                }
                "duplicate" => match one_slot(call) {
                    Ok(slot) => EditCall::ChannelsDuplicate {
                        list: &list,
                        slot,
                        at,
                    },
                    Err(code) => return code,
                },
                "move" => {
                    let slot = match one_slot(call) {
                        Ok(s) => s,
                        Err(code) => return code,
                    };
                    let Some(to) = to else {
                        line(call.err, "channels move needs --to");
                        return NOT_IMPLEMENTED;
                    };
                    EditCall::ChannelsMove {
                        list: &list,
                        slot,
                        to,
                    }
                }
                "set-many" => {
                    if !slot_list.is_empty() {
                        line(call.err, "--slot is not an option of channels set-many");
                        return NOT_IMPLEMENTED;
                    }
                    EditCall::ChannelsSetMany {
                        list: &list,
                        items: &parsed_items,
                    }
                }
                "set" => {
                    let [slot] = slot_list[..] else {
                        line(call.err, "channels set needs exactly one --slot");
                        return NOT_IMPLEMENTED;
                    };
                    if !values.is_object() {
                        line(call.err, "channels set needs --values, a JSON object");
                        return NOT_IMPLEMENTED;
                    }
                    EditCall::ChannelsSet {
                        list: &list,
                        slot,
                        values: &values,
                    }
                }
                _ => {
                    if slot_list.is_empty() {
                        line(call.err, "channels delete needs at least one --slot");
                        return NOT_IMPLEMENTED;
                    }
                    EditCall::ChannelsDelete {
                        list: &list,
                        slots: &slot_list,
                    }
                }
            };
            match run_edit(call.kit, &loaded, &edit) {
                Ok(e) if action == "get" => {
                    show_get(call, &e, entries_text);
                    OK
                }
                Ok(e) => finish_edit(call, e, &path, template.as_deref()),
                Err(e) => error_exit(call, &e),
            }
        }
        other => {
            line(
                call.err,
                &format!("unknown action {other:?}: expected list, get, set, delete, add, duplicate, move or set-many"),
            );
            NOT_IMPLEMENTED
        }
    }
}

/// `settings get|set`.
pub(crate) fn settings(call: &mut Call) -> u8 {
    let action = call.values.one("action").unwrap_or_default().to_owned();
    if action != "get" && action != "set" {
        line(
            call.err,
            &format!("unknown action {action:?}: expected get or set"),
        );
        return NOT_IMPLEMENTED;
    }
    let (loaded, path, template) = match input(call) {
        Ok(x) => x,
        Err(code) => return code,
    };
    let setting = call.values.one("setting").map(str::to_owned);
    if action == "get" {
        let edit = EditCall::SettingsGet {
            setting: setting.as_deref(),
        };
        return match run_edit(call.kit, &loaded, &edit) {
            Ok(e) => {
                show_get(call, &e, settings_text);
                OK
            }
            Err(e) => error_exit(call, &e),
        };
    }
    let setting = match need(call, setting.as_deref(), "setting", "settings set") {
        Ok(s) => s.to_owned(),
        Err(code) => return code,
    };
    let value = match json_arg(call, "value") {
        Ok(Some(v)) => v,
        Ok(None) => {
            line(call.err, "settings set needs --value, JSON");
            return NOT_IMPLEMENTED;
        }
        Err(code) => return code,
    };
    let edit = EditCall::SettingsSet {
        setting: &setting,
        value: &value,
    };
    match run_edit(call.kit, &loaded, &edit) {
        Ok(e) => finish_edit(call, e, &path, template.as_deref()),
        Err(e) => error_exit(call, &e),
    }
}
