//! `capture decode FILE [--radio ID] [--target IMAGE]`: list the host frames of a debug capture or a transcript with
//! the verdicts of the pack gate (SPEC R13, R9). The command opens no port and sends nothing.
//!
//! `capture import FILE [--radio ID] (--model CODE | --expect IMAGE)`: analyse a foreign capture offline (a USB
//! monitor capture or a wire log): pairs, unexplained frames, the rebuilt image and the compare with the read plan
//! (SPEC R13, P37). It opens no port and sends nothing.

use rigpack_io::{parse_capture, Event, Kind, Transcript};
use rigpack_proto::{GatePath, Identity};
use serde_json::{json, Value};

use crate::radio::{pick, RadioEntry};
use crate::util::{failed, line, read};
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

/// The host frames of a capture or transcript text: a JSON document is a transcript, anything else a capture.
fn frames(text: &str) -> Result<Vec<Vec<u8>>, String> {
    let t: Transcript = if text.trim_start().starts_with('{') {
        Transcript::from_json_str(text)
    } else {
        parse_capture(text, Kind::Stream)
    }
    .map_err(|e| e.to_string())?;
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
        _ => {
            line(call.err, "capture: the actions are `decode` and `import`");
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
    let text = String::from_utf8_lossy(&read(call, file).ok_or(FAILED)?).into_owned();
    let list = match frames(&text) {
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
    let file = v.one("file").unwrap_or_default();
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
