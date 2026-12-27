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
//! * The content of an undecoded range is raw bytes of the file, so a range that overlaps a secret, or may overlap
//!   one, is withheld, and the command asks the user to check the report before sending it.
//! * The pure parts ([`parse_capture_lines`], [`exchange`], [`unexplained`], [`unseen_values`], [`failure_json`]) take
//!   plain values, so a unit test needs no radio.

use std::path::Path;

use rigpack_codec::check::accounting::{account, record_stride, spec_regions, Mount, RULE_UNKNOWN};
use rigpack_codec::dump::View;
use rigpack_codec::{Codec, Ctx, Detected, Finding, Pack};
use rigpack_io::device_info::DeviceInfoError;
use rigpack_io::{DriverError, DriverOptions};
use rigpack_proto::Identity;
use rigpack_spec::{ModelStatus, Region, Spec};
use serde_json::{json, Map, Value};

use crate::backup_dir;
use crate::edit_cmd::same_file;
use crate::radio::{
    exit_of, exit_of_code, openers, overwrite_ok, pick, resolve_port, Link, RadioIo, Watch,
};
use crate::util::{line, read};
use crate::{Call, RadioEntry, FAILED, NOT_IMPLEMENTED, OK, REFUSED};

type Result<T> = std::result::Result<T, u8>;

/// The version of the report schema this module writes.
const SCHEMA_VERSION: &str = "1.0.0";

/// What the user reads after a report was written.
const CHECK_FIRST: &str = "note: the report holds raw bytes of ranges that the pack does not know, which can be personal data; check it before you send it";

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
    if file.is_some_and(|f| same_file(&out_path, f)) {
        line(
            call.err,
            &format!("-o {out_path}: the output is the input; a report never overwrites the file it reports on"),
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
    line(call.err, CHECK_FIRST);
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
    let Ok((pack, format, d)) = kit.detect(bytes) else {
        return Ok((findings, Vec::new()));
    };
    let parsed = format.parse(d.clone(), bytes).ok();
    let mut views = parsed.as_ref().and_then(|p| format.views(p).ok());
    // a format whose regions are known only at run time names them itself
    if let Ok(regions) = format.regions(pack.spec(), bytes) {
        for v in views.iter_mut().flatten() {
            if v.regions.is_none() && v.format == d.format && !v.derived && v.base == 0 {
                v.regions = Some(regions.clone());
            }
        }
    }
    let unseen = unseen_values(pack.codec(), &d, bytes, views);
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

/// A span of bytes: the first one and the one after the last.
type Span = (usize, usize);

/// The whole of something: what a secret holds when its place inside cannot be told.
const WHOLE: Span = (0, usize::MAX);

fn overlaps(spans: &[Span], (start, end): Span) -> bool {
    spans.iter().any(|(lo, hi)| *lo < end && start < *hi)
}

/// `inner`, whose offsets count from the start of `outer`, cut to `outer`.
fn within(outer: Span, inner: Span) -> Span {
    let at = |n: usize| outer.0.saturating_add(n).min(outer.1);
    (at(inner.0), at(inner.1))
}

/// The bytes of a record that hold a secret, those of its lists, sub-records and union cases included. `None` when
/// their place is not fixed: a record of a variable size, a list whose length is stored, a nesting without an end.
fn record_secrets(spec: &Spec, record: &str, depth: usize) -> Option<Vec<Span>> {
    if depth > 16 {
        return None;
    }
    let mut out = Vec::new();
    let mut fixed = !spec.record(record)?.variable;
    for f in spec.fields_of(record) {
        if f.secret {
            fixed &= f.size > 0;
            out.push((f.offset, f.offset + f.size));
            continue;
        }
        let cases = f.union.iter().flat_map(|u| &u.cases).map(|c| &c.record);
        for nested in f.element.iter().chain(cases) {
            let inner = record_secrets(spec, nested, depth + 1)?;
            fixed &= inner.is_empty() || f.count_from.is_none();
            let count = f.count.unwrap_or(1).max(1);
            for i in 0..count {
                let at = f.offset + i * (f.size / count);
                out.extend(inner.iter().map(|(lo, hi)| (at + lo, at + hi)));
            }
        }
    }
    (fixed || out.is_empty()).then_some(out)
}

/// The bytes of a region that hold a secret by its own declaration, from its start.
fn region_secrets(spec: &Spec, r: &Region) -> Vec<Span> {
    if r.secret {
        return vec![WHOLE];
    }
    let Some(record) = r.record.as_deref() else {
        return Vec::new();
    };
    let (Some(spans), Some(stride)) = (record_secrets(spec, record, 0), record_stride(spec, r))
    else {
        return vec![WHOLE];
    };
    if r.count.is_none() && r.size != stride && !spans.is_empty() {
        return vec![WHOLE];
    }
    (0..r.count.unwrap_or(1))
        .flat_map(|i| {
            spans
                .iter()
                .map(move |(lo, hi)| (i * stride + lo, i * stride + hi))
        })
        .collect()
}

/// The other regions that hold the same data as `r`: its original, its copies and theirs.
fn same_data<'a>(spec: &'a Spec, r: &Region) -> Vec<&'a Region> {
    let mut found: Vec<&Region> = Vec::new();
    let mut todo = vec![r];
    while let Some(a) = todo.pop() {
        for b in &spec.regions {
            let linked = a.copy_of.as_ref() == Some(&b.key) || b.copy_of.as_ref() == Some(&a.key);
            if linked && b.key != r.key && !found.iter().any(|f| f.key == b.key) {
                found.push(b);
                todo.push(b);
            }
        }
    }
    found
}

/// The place of a region in the bytes of its view. A region of size 0 runs to the end.
fn place(r: &Region) -> Span {
    match r.size {
        0 => (r.offset, usize::MAX),
        n => (r.offset, r.offset + n),
    }
}

fn regions(spec: &Spec, v: &View) -> Vec<Region> {
    v.regions.clone().unwrap_or_else(|| {
        let m = Mount {
            format: &v.format,
            layout: &v.layout,
            base: 0,
        };
        spec_regions(spec, &m)
    })
}

/// The bytes of a view that hold a secret: those of its regions, and those of the regions that repeat them.
fn view_secrets(spec: &Spec, v: &View) -> Vec<Span> {
    let mut out = Vec::new();
    for r in regions(spec, v) {
        let mut spans = region_secrets(spec, &r);
        let others = same_data(spec, &r);
        let alike = others
            .iter()
            .chain([&&r])
            .all(|o| o.copy_transform.is_none() && o.size == r.size);
        for o in others {
            let theirs = region_secrets(spec, o);
            if alike || theirs.is_empty() {
                spans.extend(theirs);
            } else {
                spans.push(WHOLE);
            }
        }
        out.extend(spans.into_iter().map(|s| within(place(&r), s)));
    }
    out
}

/// The secret spans of every view of a file, each in the offsets of its view. The bytes of an embedded image are bytes
/// of the container too, so a secret of one is a secret of the other; for a derived view (a decompressed body) that
/// holds for the region it replaces as a whole.
fn secret_spans(spec: &Spec, views: &[View]) -> Vec<Vec<Span>> {
    let own: Vec<Vec<Span>> = views.iter().map(|v| view_secrets(spec, v)).collect();
    let in_file = |v: &View, (lo, hi): Span| (v.base + lo, hi.saturating_add(v.base));
    let mut file: Vec<Span> = Vec::new();
    for (v, spans) in views.iter().zip(&own).filter(|(v, _)| !v.derived) {
        file.extend(spans.iter().map(|s| in_file(v, *s)));
    }
    // the bytes of the file that a derived view was made from: all of them when it does not say
    let source = |v: &View| {
        let of = |p: &View| {
            let r = regions(spec, p).into_iter();
            let mut r = r.filter(|r| v.replaces.as_ref() == Some(&r.key));
            r.next().map(|r| in_file(p, place(&r)))
        };
        views.iter().filter(|p| !p.derived).find_map(of)
    };
    let declared = file.clone();
    for (v, spans) in views.iter().zip(&own).filter(|(v, _)| v.derived) {
        if !spans.is_empty() {
            file.push(source(v).unwrap_or(WHOLE));
        }
    }
    let all = |(v, mut spans): (&View, Vec<Span>)| {
        if !v.derived {
            let local = |(lo, hi): &Span| (lo.saturating_sub(v.base), hi.saturating_sub(v.base));
            return file.iter().map(local).collect();
        }
        if overlaps(&declared, source(v).unwrap_or(WHOLE)) {
            spans.push(WHOLE);
        }
        spans
    };
    views.iter().zip(own).map(all).collect()
}

/// The places where a range of `undecoded.json` has bytes in a view: `(offset, size, mask of the first byte)`.
fn places(
    spec: &Spec,
    regions: &[Region],
    u: &rigpack_spec::UndecodedRange,
) -> Vec<(usize, usize, u8)> {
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
    let mut out = Vec::new();
    for r in regions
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

/// The undecoded ranges of kind `unknown` in every view of a file (the file itself and an image inside it) whose
/// content the pack has not seen, as the generic accounting of `check` finds them (rule `unknown_range_nonzero`), each
/// with its key, its place and its whole content in hex. A range that overlaps a secret is `withheld`; without
/// `views` (`None`: the file does not parse) no overlap can be told, so every range of the file is.
pub(crate) fn unseen_values(
    codec: Codec,
    d: &Detected,
    bytes: &[u8],
    views: Option<Vec<View>>,
) -> Vec<Value> {
    let spec = codec.spec;
    let parsed = views.is_some();
    let views = views.unwrap_or_else(|| {
        vec![View {
            format: d.format.clone(),
            layout: d.layout.clone(),
            bytes: bytes.into(),
            base: 0,
            replaces: None,
            note: None,
            derived: false,
            regions: None,
        }]
    });
    let secrets = secret_spans(spec, &views);
    let mut out = Vec::new();
    for (v, secret) in views.iter().zip(&secrets) {
        let regions = regions(spec, v);
        let m = Mount {
            format: &v.format,
            layout: &v.layout,
            base: 0,
        };
        let ctx = Ctx {
            spec,
            codec,
            bytes: &v.bytes,
            detected: Some(d),
            document: None,
            format: None,
        };
        let mut seen: Vec<(&str, usize)> = Vec::new();
        for f in account(&ctx, &m, &regions) {
            let (RULE_UNKNOWN, Some(at)) = (f.rule.as_str(), f.offset) else {
                continue;
            };
            for u in spec
                .undecoded
                .iter()
                .filter(|u| u.kind == "unknown" && u.format == v.format)
                .filter(|u| u.layouts.contains(&v.layout))
            {
                for (start, size, mask) in places(spec, &regions, u) {
                    if !(start..start + size).contains(&at) || seen.contains(&(&u.key, start)) {
                        continue;
                    }
                    let Some(mut content) = v.bytes.get(start..start + size).map(<[u8]>::to_vec)
                    else {
                        continue;
                    };
                    content[0] &= mask;
                    let content = hex(&content);
                    if u.values_seen.contains(&content) {
                        continue;
                    }
                    seen.push((&u.key, start));
                    let mut entry = json!({"key": u.key, "region": f.region,
                                           "offset": v.base + start, "size": size});
                    if let Some(field) = &u.field {
                        entry["field"] = json!(field);
                    }
                    if !parsed || overlaps(secret, (start, start + size)) {
                        entry["withheld"] = json!(true);
                    } else {
                        entry["content"] = json!(content);
                    }
                    out.push(entry);
                }
            }
        }
    }
    out
}
