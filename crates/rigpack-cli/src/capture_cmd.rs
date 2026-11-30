//! `capture decode FILE [--radio ID] [--target IMAGE]`: list the host frames of a debug capture or a transcript with
//! the verdicts of the pack gate (SPEC R13, R9). The command opens no port and sends nothing.
//!
//! `capture import FILE [--radio ID] (--model CODE | --expect IMAGE)`: analyse a foreign capture offline (a USB
//! monitor capture or a wire log): pairs, unexplained frames, the rebuilt image and the compare with the read plan
//! (SPEC R13, P37). It opens no port and sends nothing.
//!
//! A pcapng input (a rigpack export or a wire log, found by its section header block, never by its extension) is not
//! a foreign capture: `capture import` turns it into a transcript and `capture decode` lists its host frames. A log
//! that ends inside a block reads up to its last complete block and reports the byte offset of the cut (P50).
//!
//! `capture export FILE --out OUT [--force]`: write a transcript, a debug capture or a wire log as pcapng (P50). It
//! opens no port and sends nothing.

use rigpack_io::pcapng::{self, PcapngRead};
use rigpack_io::{parse_capture, Event, IoError, Kind, Transcript};
use rigpack_proto::{GatePath, Identity};
use serde_json::{json, Value};

use crate::radio::overwrite_ok;
use crate::radio::{pick, RadioEntry};
use crate::util::{failed, line, read, write};
use crate::{Call, FAILED, NOT_IMPLEMENTED, OK};

/// The identity the gates are built for when no target is given: nothing is known of the radio.
fn empty_identity() -> Identity {
    Identity {
        model: String::new(),
        firmware: String::new(),
        size: 0,
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn identity_json(i: &Identity) -> Value {
    json!({"model": i.model, "firmware": i.firmware, "size": i.size})
}

fn verdict_json(v: &Result<String, String>) -> Value {
    match v {
        Ok(entry) => json!({"verdict": "admitted", "entry": entry}),
        Err(reason) => json!({"verdict": "refused", "reason": reason}),
    }
}

fn verdict_text(v: &Result<String, String>) -> String {
    match v {
        Ok(entry) => format!("admitted by {entry}"),
        Err(reason) => format!("refused: {reason}"),
    }
}

/// A transcript from a file: a pcapng (found by content), else a JSON document (a transcript), else a debug capture.
fn transcript_of(bytes: &[u8]) -> Result<PcapngRead, IoError> {
    if pcapng::is_pcapng(bytes) {
        return pcapng::import(bytes);
    }
    let text = String::from_utf8_lossy(bytes);
    let t = if text.trim_start().starts_with('{') {
        Transcript::from_json_str(&text)
    } else {
        parse_capture(&text, Kind::Stream)
    }?;
    Ok(PcapngRead {
        transcript: t,
        cut_off: None,
    })
}

/// The host frames of a capture, transcript or pcapng file.
fn frames(bytes: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    let t = transcript_of(bytes).map_err(|e| e.to_string())?.transcript;
    Ok(t.events
        .into_iter()
        .filter_map(|e| match e {
            Event::Send(b) => Some(b),
            _ => None,
        })
        .collect())
}

/// `capture`.
pub(crate) fn capture(call: &mut Call, radios: &[RadioEntry]) -> u8 {
    match capture_run(call, radios) {
        Ok(code) | Err(code) => code,
    }
}

fn capture_run(call: &mut Call, radios: &[RadioEntry]) -> Result<u8, u8> {
    let v = call.values;
    match v.one("action") {
        Some("decode") => {}
        Some("import") => return import_run(call, radios),
        Some("export") => return export_run(call),
        _ => {
            line(
                call.err,
                "capture: the actions are `decode`, `import` and `export`",
            );
            return Err(NOT_IMPLEMENTED);
        }
    }
    let target_image = match v.one("target") {
        Some(p) => Some(read(call, p).ok_or(FAILED)?),
        None => None,
    };
    let entry = pick(call, radios, v.one("radio"), target_image.as_deref())?;
    let target = match &target_image {
        Some(image) => match entry.image_identity(image) {
            Some(i) => Some(i),
            None => {
                line(call.err, "the target is not an image of this radio");
                return Err(FAILED);
            }
        },
        None => None,
    };
    let file = v.one("file").unwrap_or_default();
    let bytes = read(call, file).ok_or(FAILED)?;
    let list = match frames(&bytes) {
        Ok(l) => l,
        Err(e) => return Ok(failed(call, file, &e)),
    };
    let read_id = target.clone().unwrap_or_else(empty_identity);
    let mut rows = Vec::new();
    for (index, frame) in list.iter().enumerate() {
        let read = entry.verdict(GatePath::Read, &read_id, frame);
        let write = target
            .as_ref()
            .map(|t| entry.verdict(GatePath::Write, t, frame));
        if call.json {
            let mut row = json!({"index": index, "hex": hex(frame), "read": verdict_json(&read)});
            if let Some(w) = &write {
                row["write"] = verdict_json(w);
            }
            rows.push(row);
        } else {
            let w = write
                .as_ref()
                .map(|w| format!("; write {}", verdict_text(w)))
                .unwrap_or_default();
            line(
                call.out,
                &format!("#{index} {} read {}{w}", hex(frame), verdict_text(&read)),
            );
        }
    }
    if call.json {
        let doc = json!({
            "radio": entry.id(),
            "target": target.as_ref().map(identity_json),
            "frames": rows,
        });
        line(call.out, &doc.to_string());
    }
    Ok(OK)
}

fn import_run(call: &mut Call, radios: &[RadioEntry]) -> Result<u8, u8> {
    let v = call.values;
    let file = v.one("file").unwrap_or_default();
    if let Ok(bytes) = std::fs::read(file) {
        if pcapng::is_pcapng(&bytes) {
            return pcapng_import_run(call, file, &bytes);
        }
    }
    if v.one("model").is_none() && v.one("expect").is_none() {
        line(
            call.err,
            "capture import needs --model CODE or --expect IMAGE: the identity of the replay",
        );
        return Err(NOT_IMPLEMENTED);
    }
    let expect = match v.one("expect") {
        Some(p) => Some(read(call, p).ok_or(FAILED)?),
        None => None,
    };
    let entry = pick(call, radios, v.one("radio"), expect.as_deref())?;
    let identity = match (&expect, v.one("model")) {
        (Some(image), _) => entry.image_identity(image),
        (None, Some(model)) => entry.expected(model),
        (None, None) => None,
    };
    let Some(identity) = identity else {
        line(
            call.err,
            &format!(
                "{}: the model code or the image is not one of this radio's",
                entry.id()
            ),
        );
        return Err(NOT_IMPLEMENTED);
    };
    let text = String::from_utf8_lossy(&read(call, file).ok_or(FAILED)?).into_owned();
    let report = match entry.import(&text, &identity) {
        Ok(r) => r,
        Err(e) => return Ok(failed(call, file, &e)),
    };
    let doc = report.to_json(entry.id(), &identity, expect.as_deref());
    if call.json {
        line(call.out, &doc.to_string());
        return Ok(OK);
    }
    import_text(call, &report, &doc);
    Ok(OK)
}

fn import_text(call: &mut Call, r: &rigpack_io::capture_import::ImportReport, doc: &Value) {
    let out = &mut *call.out;
    line(
        out,
        &format!(
            "{}: {} host chunks, {} radio chunks, {} zero-length dropped, {} control requests",
            r.format.name(),
            r.host_chunks,
            r.radio_chunks,
            r.dropped_zero_length,
            r.controls.len()
        ),
    );
    for c in &doc["controls"].as_array().cloned().unwrap_or_default() {
        line(out, &format!("control {c}"));
    }
    for p in &r.pairs {
        let answer = match &p.answer {
            Some(a) => format!("{} at {} ms", hex(&a.bytes), a.time),
            None => "no answer".to_string(),
        };
        line(
            out,
            &format!(
                "#{} {} at {} ms -> {answer} (step {})",
                p.index,
                hex(&p.request.bytes),
                p.request.time,
                p.step.as_deref().unwrap_or("none")
            ),
        );
    }
    for m in &r.missing_answers {
        line(
            out,
            &format!("missing answer: request #{} at {} ms", m.index, m.time),
        );
    }
    for u in &r.unexplained {
        line(
            out,
            &format!(
                "unexplained {}: {} at {} ms ({})",
                if u.side == rigpack_io::capture_import::Side::Host {
                    "host"
                } else {
                    "radio"
                },
                hex(&u.frame.bytes),
                u.frame.time,
                u.reason
            ),
        );
    }
    match (&r.image, &r.image_failure) {
        (Some(i), _) => {
            let same = match &doc["image"]["matches_expected"] {
                Value::Bool(true) => ", equal to the expected image",
                Value::Bool(false) => ", differs from the expected image",
                _ => "",
            };
            line(
                out,
                &format!("image: {} bytes, sha256 {}{same}", i.bytes.len(), i.sha256),
            );
        }
        (None, why) => line(
            out,
            &format!("no image: {}", why.as_deref().unwrap_or("no_image")),
        ),
    }
    for row in &r.rows {
        line(out, &format!("plan #{}: {}", row.index, row.verdict.name()));
    }
    let s = &r.summary;
    line(
        out,
        &format!(
            "compare: {} planned, {} captured, {} equal, first difference {}, plan {}",
            s.planned,
            s.captured,
            s.equal,
            s.first_non_equal
                .map_or("none".to_string(), |i| format!("#{i}")),
            if s.plan_complete {
                "complete"
            } else {
                "not complete"
            }
        ),
    );
}

fn cut_text(r: &PcapngRead) -> String {
    match r.cut_off {
        Some(at) => format!(", cut off at byte {at} (the log ends inside a block)"),
        None => String::new(),
    }
}

fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Stream => "stream",
        Kind::Packet => "packet",
    }
}

/// `capture import` of a pcapng or wire log: the transcript it holds (P50).
fn pcapng_import_run(call: &mut Call, file: &str, bytes: &[u8]) -> Result<u8, u8> {
    let v = call.values;
    let out = v.one("out");
    if let Some(o) = out {
        overwrite_ok(call, o, v.flag("force"), "--force")?;
    }
    let r = match pcapng::import(bytes) {
        Ok(r) => r,
        Err(e) => return Ok(failed(call, file, &e)),
    };
    let json = r.transcript.to_json();
    let mut doc = json!({
        "format": "pcapng",
        "kind": kind_name(r.transcript.kind),
        "events": r.transcript.events.len(),
        "cut_off": r.cut_off.is_some(),
        "cut_offset": r.cut_off,
        "output": out,
    });
    if let Some(o) = out {
        let text = serde_json::to_string_pretty(&json).unwrap_or_default();
        if !write(call, o, format!("{text}\n").as_bytes()) {
            return Err(FAILED);
        }
    } else if call.json {
        doc["transcript"] = json.clone();
    }
    let summary = format!(
        "pcapng: {} {} event(s){}",
        r.transcript.events.len(),
        kind_name(r.transcript.kind),
        cut_text(&r)
    );
    if call.json {
        line(call.out, &doc.to_string());
    } else if out.is_some() {
        line(
            call.out,
            &format!("{summary}, written to {}", out.unwrap_or_default()),
        );
    } else {
        line(
            call.out,
            &serde_json::to_string_pretty(&json).unwrap_or_default(),
        );
        line(call.err, &summary);
    }
    Ok(OK)
}

/// `capture export FILE --out OUT [--force]`: the pcapng of a transcript, a capture or a wire log (P50).
fn export_run(call: &mut Call) -> Result<u8, u8> {
    let v = call.values;
    let Some(out) = v.one("out") else {
        line(
            call.err,
            "capture export needs --out OUT: the pcapng file to write",
        );
        return Err(NOT_IMPLEMENTED);
    };
    overwrite_ok(call, out, v.flag("force"), "--force")?;
    let file = v.one("file").unwrap_or_default();
    let bytes = read(call, file).ok_or(FAILED)?;
    let r = match transcript_of(&bytes) {
        Ok(r) => r,
        Err(e) => return Ok(failed(call, file, &e)),
    };
    if !write(call, out, &pcapng::export(&r.transcript)) {
        return Err(FAILED);
    }
    let (n, kind) = (r.transcript.events.len(), kind_name(r.transcript.kind));
    if call.json {
        let doc = json!({
            "kind": kind, "events": n, "output": out,
            "cut_off": r.cut_off.is_some(), "cut_offset": r.cut_off,
        });
        line(call.out, &doc.to_string());
    } else {
        line(
            call.out,
            &format!("{n} {kind} event(s) written to {out}{}", cut_text(&r)),
        );
    }
    Ok(OK)
}

/// Why a capture file could not be converted: the words, and the byte offset of the faulty block of a malformed pcapng.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureFileError {
    /// What is wrong.
    pub message: String,
    /// The start offset of the faulty pcapng block, when the file is a malformed pcapng.
    pub offset: Option<usize>,
}

impl From<IoError> for CaptureFileError {
    fn from(e: IoError) -> Self {
        CaptureFileError {
            offset: match &e {
                IoError::Pcapng { offset, .. } => Some(*offset),
                _ => None,
            },
            message: e.to_string(),
        }
    }
}

/// The pcapng of a transcript (JSON), a debug capture (text) or a pcapng wire log, as bytes (what `capture export`
/// writes). Used by the Python binding.
pub fn export_bytes(data: &[u8]) -> Result<Vec<u8>, CaptureFileError> {
    Ok(pcapng::export(&transcript_of(data)?.transcript))
}

/// The transcript (a JSON value) of a pcapng or wire log, and the byte offset of the cut when the log ends inside a
/// block (what `capture import` reports). Used by the Python binding.
pub fn import_bytes(data: &[u8]) -> Result<(Value, Option<usize>), CaptureFileError> {
    let r = pcapng::import(data)?;
    Ok((r.transcript.to_json(), r.cut_off))
}
