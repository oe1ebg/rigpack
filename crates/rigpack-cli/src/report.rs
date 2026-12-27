//! The `report` subcommand (SPEC R13.12): one support report file that a user can send to the developer of a pack.
//! It follows `spec/schema/support_report.schema.json` and is made from a radio file, or from one read-only session
//! with a radio.
//!
//! * The report holds the pack, the identity and the model status, the public device-info entries, the check
//!   findings without their texts, the content of the undecoded ranges that the pack has not seen, the frames that no
//!   step explains and the exchange log. It holds no frame bytes, no secret, no private device-info value, no message
//!   text and no decoded value of the codeplug: every part is built from codes, offsets, sizes and lengths.
//! * A radio session runs on the read path only, through the public driver, with the port rule of `read`. When it
//!   fails, the report is still written: it holds the failure and the list of the parts that are `null` because of
//!   it, and the exchange log and the unexplained frames keep what happened until then.
//! * The pure parts ([`parse_capture_lines`], [`exchange`], [`unexplained`], [`unseen_values`], [`failure_json`]) take
//!   plain values, so a unit test needs no radio.

use std::path::Path;

use rigpack_codec::check::accounting::{record_stride, spec_regions, Mount, RULE_UNKNOWN};
use rigpack_codec::{Detected, Finding, Pack};
use rigpack_io::device_info::DeviceInfoError;
use rigpack_io::{DriverError, DriverOptions};
use rigpack_proto::Identity;
use rigpack_spec::{ModelStatus, Spec};
use serde_json::{json, Map, Value};

use crate::backup_dir;
use crate::radio::{
    exit_of, exit_of_code, openers, overwrite_ok, pick, resolve_port, Link, RadioIo, Watch,
};
use crate::util::{line, read};
use crate::{Call, RadioEntry, FAILED, NOT_IMPLEMENTED, OK, REFUSED};

type Result<T> = std::result::Result<T, u8>;

/// The version of the report schema this module writes.
const SCHEMA_VERSION: &str = "1.0.0";

/// `report`.
pub(crate) fn report(call: &mut Call, io: &mut RadioIo, name: &str, radios: &[RadioEntry]) -> u8 {
    match report_run(call, io, name, radios) {
        Ok(code) | Err(code) => code,
    }
}

fn report_run(call: &mut Call, io: &mut RadioIo, name: &str, radios: &[RadioEntry]) -> Result<u8> {
    let v = call.values;
    let out_path = v.one("out").unwrap_or_default().to_owned();
    let (file, radio) = (v.one("file"), v.one("radio"));
    if file.is_some() == radio.is_some() {
        line(
            call.err,
            "report: give one radio file, or --radio for a radio, not both and not neither",
        );
        return Err(NOT_IMPLEMENTED);
    }
    overwrite_ok(call, &out_path, v.flag("force"), "--force")?;
    let (document, source, code) = match file {
        Some(file) => (file_report(call, file)?, "file", OK),
        None => {
            let (d, code) = radio_report(call, io, name, radios)?;
            (d, "radio", code)
        }
    };
    let mut text = serde_json::to_string_pretty(&document).unwrap_or_default();
    text.push('\n');
    if let Err(e) = std::fs::write(Path::new(&out_path), text) {
        line(call.err, &format!("{out_path}: {e}"));
        return Ok(FAILED);
    }
    let summary = json!({"source": source, "output": out_path});
    if call.json {
        line(call.out, &summary.to_string());
    } else {
        line(
            call.out,
            &format!("support report of a {source} written to {out_path}"),
        );
    }
    Ok(code)
}

// --- the shared head and the parts that come from an image -------------------------------------------------------

fn kit_version(kit: &rigpack_codec::Kit) -> String {
    rigpack_codec::lookup::spec_version(kit)
        .ok()
        .and_then(|v| v["kit_version"].as_str().map(str::to_owned))
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned())
}

/// The members every report has, with the radio-only parts empty. The caller fills the rest.
fn head(kit: &rigpack_codec::Kit, pack: &dyn Pack, source: &str) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("schema_version".into(), json!(SCHEMA_VERSION));
    m.insert("kit_version".into(), json!(kit_version(kit)));
    m.insert(
        "pack".into(),
        json!({"id": pack.id(), "spec_version": pack.spec().info.spec_version}),
    );
    m.insert("source".into(), json!(source));
    m.insert("failure".into(), Value::Null);
    m.insert("identity".into(), Value::Null);
    m.insert("model_status".into(), Value::Null);
    m.insert("device_info".into(), Value::Null);
    m.insert("findings".into(), Value::Null);
    m.insert("unseen_values".into(), Value::Null);
    m.insert("unexplained_frames".into(), json!([]));
    m.insert("exchange".into(), json!([]));
    m
}

fn status_text(s: ModelStatus) -> &'static str {
    match s {
        ModelStatus::Verified => "verified",
        ModelStatus::Unverified => "unverified",
        ModelStatus::Unknown => "unknown",
    }
}

fn or_null(text: &str) -> Value {
    if text.is_empty() {
        Value::Null
    } else {
        json!(text)
    }
}

/// A finding without its message: the code, the severity and the place.
pub(crate) fn finding_json(f: &Finding) -> Value {
    let mut v = json!({
        "code": f.code,
        "severity": serde_json::to_value(f.severity).unwrap_or(Value::Null),
        "region": f.region,
        "offset": f.offset,
    });
    if let (Some(path), Some(o)) = (&f.path, v.as_object_mut()) {
        o.insert("path".into(), json!(path));
    }
    v
}

/// The findings and the unseen values of `bytes`, or the reason that the image cannot be checked.
fn analyse(
    kit: &rigpack_codec::Kit,
    bytes: &[u8],
) -> std::result::Result<(Vec<Value>, Vec<Value>), String> {
    let report = kit.check(bytes).map_err(|e| e.to_string())?;
    let findings = report.findings.iter().map(finding_json).collect();
    let unseen = match kit.detect(bytes) {
        Ok((pack, _, d)) => unseen_values(pack.spec(), &d, bytes, &report.findings),
        Err(_) => Vec::new(),
    };
    Ok((findings, unseen))
}

// --- a radio file ------------------------------------------------------------------------------------------------

fn file_report(call: &mut Call, file: &str) -> Result<Value> {
    let Some(bytes) = read(call, file) else {
        return Err(FAILED);
    };
    let (pack, _, d) = match call.kit.detect(&bytes) {
        Ok(x) => x,
        Err(e) => {
            line(call.err, &format!("{file}: {e}"));
            return Err(FAILED);
        }
    };
    let (findings, unseen) = match analyse(call.kit, &bytes) {
        Ok(x) => x,
        Err(e) => {
            line(call.err, &format!("{file}: {e}"));
            return Err(FAILED);
        }
    };
    let mut m = head(call.kit, pack, "file");
    m.insert(
        "identity".into(),
        json!({"model": d.model, "firmware": Value::Null, "size": d.size}),
    );
    m.insert(
        "model_status".into(),
        d.model
            .as_ref()
            .and(d.model_status)
            .map_or(Value::Null, |s| json!(status_text(s))),
    );
    m.insert("findings".into(), Value::Array(findings));
    m.insert("unseen_values".into(), Value::Array(unseen));
    Ok(Value::Object(m))
}

// --- one session with a radio ------------------------------------------------------------------------------------

/// What a failed session is: the driver error, with the code of its parts that could not be obtained.
pub(crate) struct Failed {
    error: DriverError,
    /// Set for an error that is no error of the driver (a device-info entry that does not decode, an image that no
    /// pack recognises): the stable code and the exit code.
    code: Option<(&'static str, u8)>,
}

impl Failed {
    pub(crate) fn driver(error: DriverError) -> Failed {
        Failed { error, code: None }
    }

    fn exit(&self) -> u8 {
        self.code.map_or_else(|| exit_of(&self.error), |(_, c)| c)
    }
}

fn radio_report(
    call: &mut Call,
    io: &mut RadioIo,
    name: &str,
    radios: &[RadioEntry],
) -> Result<(Value, u8)> {
    let v = call.values;
    let entry = pick(call, radios, v.one("radio"), None)?;
    let given = match v.one("model") {
        Some(model) => match entry.expected(model) {
            Some(e) => Some(e),
            None => {
                line(
                    call.err,
                    &format!("{}: unknown model code {model:?}", entry.id()),
                );
                return Err(NOT_IMPLEMENTED);
            }
        },
        None => None,
    };
    let hint = given
        .as_ref()
        .and_then(|e| entry.unlock_slot(e, false))
        .map(|(k, _)| k);
    let secret = crate::secret::take(call, io, hint.as_deref())?;
    let port = resolve_port(call, io, entry, NOT_IMPLEMENTED)?;
    let dir = backup_dir::prepare(io, name, v.one("backup-dir")).map_err(|m| {
        line(call.err, &format!("refused: {m}"));
        REFUSED
    })?;
    let watch = Watch::new(io, None, None)
        .keeping()
        .masking(entry.private_mask());
    let mut opened = openers(call, io, entry, port.as_deref(), &watch, false)?;

    let mut identity: Option<(Identity, usize)> = None;
    let mut image: Option<Vec<u8>> = None;
    let mut info: Option<Vec<Value>> = None;
    let mut failed: Option<Failed> = None;
    let mut events = Vec::new();

    // the radio is asked first, unless the caller names the model
    let expected = match given {
        Some(e) => Some(e),
        None => match opened.identify(
            entry,
            &mut *io.clock,
            io.interrupt
                .as_mut()
                .map(|b| &mut **b as &mut dyn rigpack_io::Interrupt),
            &mut events,
        ) {
            Ok(found) => {
                identity = Some((found.clone(), found.size));
                entry.expected(&found.model)
            }
            Err(e) => {
                failed = Some(Failed::driver(e));
                None
            }
        },
    };
    if failed.is_none() {
        match expected {
            None => {
                failed = Some(Failed {
                    error: DriverError::ImageUnknown,
                    code: Some(("model-unknown", exit_of_code("model-unknown"))),
                })
            }
            Some(expected) => {
                let options = DriverOptions {
                    backup_dir: Some(dir),
                    ..DriverOptions::default()
                };
                match opened.read(
                    entry,
                    options,
                    secret,
                    &expected,
                    rigpack_proto::ReadMode::default(),
                    &mut *io.clock,
                    io.interrupt
                        .as_mut()
                        .map(|b| &mut **b as &mut dyn rigpack_io::Interrupt),
                    &mut events,
                ) {
                    Ok(img) => {
                        identity = Some((img.identity.clone(), img.image.len()));
                        image = Some(img.image);
                    }
                    Err(e) => failed = Some(Failed::driver(e)),
                }
                if let (Some(_), true, None) = (&image, entry.declares_device_info(), &failed) {
                    match opened.device_info(entry, &expected, false, &mut *io.clock) {
                        Ok(di) => info = Some(device_info_json(&entry.device_info_names(), &di)),
                        Err(DeviceInfoError::Read(e)) => failed = Some(Failed::driver(e)),
                        Err(e) => {
                            failed = Some(Failed {
                                error: DriverError::ImageUnknown,
                                code: Some(("pack", FAILED)),
                            });
                            line(call.err, &format!("{}: {e}", entry.id()));
                        }
                    }
                }
            }
        }
    }
    let captured = watch.captured();
    watch.finish(call.err);

    let Some(pack) = call.kit.pack(entry.id()) else {
        line(
            call.err,
            &format!("{}: no such pack in the kit", entry.id()),
        );
        return Err(FAILED);
    };
    let mut m = head(call.kit, pack, "radio");
    let lines = parse_capture_lines(&captured);
    let packet = matches!(entry.link(), Ok(Link::Packet(_)));
    m.insert(
        "exchange".into(),
        Value::Array(exchange(&lines, &entry.step_keys())),
    );
    m.insert(
        "unexplained_frames".into(),
        Value::Array(unexplained(&lines, packet)),
    );
    if let Some((id, size)) = &identity {
        m.insert(
            "identity".into(),
            json!({"model": or_null(&id.model), "firmware": or_null(&id.firmware), "size": size}),
        );
        m.insert(
            "model_status".into(),
            or_null(&id.model).as_str().map_or(Value::Null, |c| {
                json!(status_text(pack.spec().model_status(c)))
            }),
        );
    }
    if let Some(bytes) = &image {
        match analyse(call.kit, bytes) {
            Ok((findings, unseen)) => {
                m.insert("findings".into(), Value::Array(findings));
                m.insert("unseen_values".into(), Value::Array(unseen));
            }
            Err(e) => {
                line(call.err, &format!("{}: {e}", entry.id()));
                failed = Some(Failed {
                    error: DriverError::ImageUnknown,
                    code: None,
                });
            }
        }
    }
    if let Some(list) = info {
        m.insert("device_info".into(), Value::Array(list));
    }
    let mut code = OK;
    if let Some(f) = failed {
        code = f.exit();
        let missing = missing_parts(&m, entry.declares_device_info());
        m.insert("failure".into(), failure_json(&f, &missing));
        line(call.err, &format!("{}: the session failed", entry.id()));
    }
    Ok((Value::Object(m), code))
}

/// The parts of the report that are `null` although the session should have made them: the list of `failure.missing`.
/// The device-info list is only expected from a pack that declares one.
pub(crate) fn missing_parts(
    m: &Map<String, Value>,
    declares_device_info: bool,
) -> Vec<&'static str> {
    let mut missing = Vec::new();
    for (key, expected) in [
        ("identity", true),
        ("model_status", true),
        ("device_info", declares_device_info),
        ("findings", true),
        ("unseen_values", true),
    ] {
        if expected && m.get(key).is_none_or(Value::is_null) {
            missing.push(key);
        }
    }
    // a model status that is null because the identity reports no model is no part that the failure took away
    if !missing.contains(&"identity") {
        missing.retain(|k| *k != "model_status");
    }
    missing
}

/// The failure of a session in stable codes: no message text.
pub(crate) fn failure_json(f: &Failed, missing: &[&str]) -> Value {
    let machine = machine_failure(&f.error);
    json!({
        "code": f.code.map_or_else(|| f.error.code(), |(c, _)| c),
        "reason": machine.map_or(Value::Null, |m| json!(m.reason.code())),
        "step": machine.map_or(Value::Null, |m| key_or_null(&m.step)),
        "missing": missing,
    })
}

pub(crate) fn key_or_null(step: &str) -> Value {
    let ok = !step.is_empty()
        && step
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '.');
    if ok {
        json!(step)
    } else {
        Value::Null
    }
}

fn machine_failure(e: &DriverError) -> Option<&rigpack_proto::Failure> {
    match e {
        DriverError::MachineFailed { failure, .. } => Some(failure),
        DriverError::Left { error, .. } => machine_failure(error),
        _ => None,
    }
}

/// The device-info entries in declaration order: a public entry with its value, a private one by its name only.
fn device_info_json(names: &[String], info: &rigpack_io::device_info::DeviceInfo) -> Vec<Value> {
    names
        .iter()
        .filter_map(|n| {
            if let Some(e) = info.entries.iter().find(|e| &e.name == n && !e.private) {
                Some(json!({"name": e.name, "type": e.kind, "value": e.value.to_json()}))
            } else if info.left_out.contains(n) || info.entries.iter().any(|e| &e.name == n) {
                Some(json!({"name": n, "redacted": true}))
            } else {
                None
            }
        })
        .collect()
}

// --- the exchange log and the unexplained frames ------------------------------------------------------------------

/// One line of the debug capture of a session, without its bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Event {
    Send {
        at: u64,
        len: usize,
        path: String,
        entry: String,
    },
    Recv {
        at: u64,
        len: usize,
    },
    Timeout(u64),
    Disconnect(u64),
    Control(u64),
    Observe {
        at: u64,
        len: usize,
    },
}

/// The events of a debug capture, in file order. A line that is not an event is skipped. Only the lengths are kept.
pub(crate) fn parse_capture_lines(text: &str) -> Vec<Event> {
    text.lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            let at: u64 = w.next()?.parse().ok()?;
            let kind = w.next()?;
            let len = |hex: Option<&str>| hex.map_or(0, |h| h.len() / 2);
            Some(match kind {
                "send" => {
                    let l = len(w.next());
                    let mut path = String::new();
                    let mut entry = String::new();
                    for word in w {
                        if let Some(p) = word.strip_prefix("path=") {
                            path = p.to_owned();
                        } else if let Some(e) = word.strip_prefix("entry=") {
                            entry = e.to_owned();
                        }
                    }
                    Event::Send {
                        at,
                        len: l,
                        path,
                        entry,
                    }
                }
                "recv" => Event::Recv {
                    at,
                    len: len(w.next()),
                },
                "timeout" => Event::Timeout(at),
                "disconnect" => Event::Disconnect(at),
                "control" => Event::Control(at),
                "observe" => {
                    w.next();
                    Event::Observe {
                        at,
                        len: len(w.next()),
                    }
                }
                _ => return None,
            })
        })
        .collect()
}

/// The step of the pack's protocol that an allowlist entry belongs to, by the name of the entry (`rd_block` and the
/// step `read_block`), or `None` when no step has that name.
fn step_of(entry: &str, steps: &[String]) -> Option<String> {
    let bare = entry.strip_prefix("rd_").unwrap_or(entry);
    [bare.to_owned(), format!("read_{bare}")]
        .into_iter()
        .find(|c| steps.contains(c))
}

/// The exchange log: one entry per event, in order, without bytes. A receive names the step of the frame that was
/// sent last, when the pack's steps have a name for it.
pub(crate) fn exchange(events: &[Event], steps: &[String]) -> Vec<Value> {
    let mut last: Option<String> = None;
    events
        .iter()
        .map(|e| match e {
            Event::Send {
                at,
                len,
                path,
                entry,
            } => {
                last = step_of(entry, steps);
                json!({"at_ms": at, "direction": "send", "length": len,
                       "gate": {"path": path, "entry": entry}})
            }
            Event::Recv { at, len } => {
                json!({"at_ms": at, "direction": "recv", "length": len, "step": last})
            }
            Event::Timeout(at) => json!({"at_ms": at, "direction": "timeout", "length": 0}),
            Event::Disconnect(at) => json!({"at_ms": at, "direction": "disconnect", "length": 0}),
            Event::Control(at) => json!({"at_ms": at, "direction": "control", "length": 0}),
            Event::Observe { at, len } => {
                json!({"at_ms": at, "direction": "observe", "length": len})
            }
        })
        .collect()
}

/// The frames that no step explains, and the packets of an observed endpoint, in order, without bytes:
///
/// * a packet of an observed endpoint is `observed_endpoint`;
/// * a receive before the first send of the session is `not_planned`: nothing asked for it;
/// * on a packet link, where one receive is one whole packet, a second receive after one send, with no timeout in
///   between, is `extra_answer_bytes`: the answer was complete already.
pub(crate) fn unexplained(events: &[Event], packet: bool) -> Vec<Value> {
    let (mut sent, mut answers) = (false, 0usize);
    let mut out = Vec::new();
    let mut note = |reason: &str, at: u64, len: usize| {
        out.push(json!({"side": "radio", "reason": reason, "at_ms": at, "length": len}));
    };
    for e in events {
        match e {
            Event::Send { .. } => {
                sent = true;
                answers = 0;
            }
            Event::Recv { at, len } => {
                if !sent {
                    note("not_planned", *at, *len);
                } else {
                    answers += 1;
                    if packet && answers > 1 {
                        note("extra_answer_bytes", *at, *len);
                    }
                }
            }
            Event::Timeout(_) | Event::Disconnect(_) | Event::Control(_) => answers = 0,
            Event::Observe { at, len } => note("observed_endpoint", *at, *len),
        }
    }
    out
}

// --- the undecoded ranges whose content the pack has not seen -----------------------------------------------------

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The byte spans of the image that a secret holds: a secret region, and the secret fields of the records of a region.
fn secret_spans(spec: &Spec, d: &Detected) -> Vec<(usize, usize)> {
    let m = Mount {
        format: &d.format,
        layout: &d.layout,
        base: 0,
    };
    let mut spans = Vec::new();
    for r in spec_regions(spec, &m) {
        if r.secret {
            spans.push((r.offset, r.offset + r.size));
        }
        let (Some(rec), Some(stride)) = (r.record.as_deref(), record_stride(spec, &r)) else {
            continue;
        };
        for f in spec.record_fields(rec).into_iter().filter(|f| f.secret) {
            for i in 0..r.count.unwrap_or(1) {
                let at = r.offset + i * stride + f.offset;
                spans.push((at, at + f.size));
            }
        }
    }
    spans
}

/// The places where a range of `undecoded.json` has bytes in the image: `(offset, size, mask of the first byte)`.
fn places(spec: &Spec, d: &Detected, u: &rigpack_spec::UndecodedRange) -> Vec<(usize, usize, u8)> {
    if let (Some(off), Some(size)) = (u.offset, u.size) {
        return vec![(off, size, 0xFF)];
    }
    let Some(f) = u.field.as_deref().and_then(|k| spec.field(k)) else {
        return Vec::new();
    };
    let mask = rigpack_spec::mask_of(f)
        .ok()
        .flatten()
        .map_or(0xFF, |m| (m & 0xFF) as u8);
    let m = Mount {
        format: &d.format,
        layout: &d.layout,
        base: 0,
    };
    let mut out = Vec::new();
    for r in spec_regions(spec, &m)
        .iter()
        .filter(|r| r.record.as_deref() == Some(&f.record))
    {
        let Some(stride) = record_stride(spec, r) else {
            continue;
        };
        for i in 0..r.count.unwrap_or(1) {
            out.push((r.offset + i * stride + f.offset, f.size, mask));
        }
    }
    out
}

/// The undecoded ranges of kind `unknown` that the check reported as not seen (rule `unknown_range_nonzero`), each with
/// its key, its place and its whole content in hex, or `withheld` when it overlaps a secret. A range that no finding
/// names is not listed, so a range whose content is in `values_seen` never is.
pub(crate) fn unseen_values(
    spec: &Spec,
    d: &Detected,
    bytes: &[u8],
    findings: &[Finding],
) -> Vec<Value> {
    unseen_with(spec, d, bytes, findings, &secret_spans(spec, d))
}

/// [`unseen_values`] with the secret byte spans `secret` (`start`, `end`) given.
pub(crate) fn unseen_with(
    spec: &Spec,
    d: &Detected,
    bytes: &[u8],
    findings: &[Finding],
    secret: &[(usize, usize)],
) -> Vec<Value> {
    let mut seen: Vec<(String, usize)> = Vec::new();
    let mut out = Vec::new();
    for f in findings.iter().filter(|f| f.rule == RULE_UNKNOWN) {
        let Some(at) = f.offset else { continue };
        for u in spec
            .undecoded
            .iter()
            .filter(|u| u.kind == "unknown" && u.format == d.format)
            .filter(|u| u.layouts.contains(&d.layout))
        {
            for (start, size, mask) in places(spec, d, u) {
                if !(start..start + size).contains(&at) || seen.contains(&(u.key.clone(), start)) {
                    continue;
                }
                let Some(content) = bytes.get(start..start + size) else {
                    continue;
                };
                seen.push((u.key.clone(), start));
                let mut entry =
                    json!({"key": u.key, "region": f.region, "offset": start, "size": size});
                if let (Some(field), Some(o)) = (&u.field, entry.as_object_mut()) {
                    o.insert("field".into(), json!(field));
                }
                let held = secret
                    .iter()
                    .any(|(lo, hi)| *lo < start + size && start < *hi);
                if let Some(o) = entry.as_object_mut() {
                    if held {
                        o.insert("withheld".into(), json!(true));
                    } else {
                        let mut c = content.to_vec();
                        c[0] &= mask;
                        o.insert("content".into(), json!(hex(&c)));
                    }
                }
                out.push(entry);
            }
        }
    }
    out
}
