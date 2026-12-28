//! YAML form of the radio document (`export --format yaml`): one writer and one reader, both lossless for the
//! document model (`serde_json::Value`, ADR 0014).
//!
//! * **Writer** (`document_to_yaml`): our own, so the layout is stable and good for `git diff`: block style, two-space
//!   indent, one key per line, keys in the order of the document (the JSON export's order), sequences indented under
//!   their key, no document marker, no anchors, aliases, tags or flow collections (except `{}` and `[]` for empty
//!   ones), a trailing newline. A string is written plain only when every YAML reader (1.2 and the common 1.1 ones)
//!   reads it back as the same string; everything else is double quoted with escapes, on one line. Numbers are
//!   decimal; floats are written the way `serde_json` writes them, so nothing drifts.
//! * **Reader** (`document_from_yaml`): the event parser of `saphyr-parser` (pure Rust, YAML 1.2). Plain scalars
//!   resolve by the YAML 1.2 core schema (`yes`/`no` are strings, `0x1F` and `0o17` integers); quoted and block scalars
//!   are always strings. Anchors, aliases, tags, merge keys, complex keys, duplicate keys, several documents, `.inf`
//!   and `.nan` are refused.
//! * **Detection** (`sniff_document`): a text file is a radio document when it is JSON or YAML with a top-level
//!   `radio` key, by content, never by extension.

use saphyr_parser::{Event, Parser, ScalarStyle, ScanError};
use serde_json::{Map, Number, Value};

use rigpack_spec::{Error, Result};

/// Deepest nesting the reader accepts (documents are about eight levels deep).
const MAX_DEPTH: usize = 64;
/// Largest text `sniff_document` parses.
const MAX_DOCUMENT_BYTES: usize = 64 * 1024 * 1024;

// ------------------------------------------------------------------------------------------------------ writer ----

/// The YAML text of a radio document (see the module docs for the layout). Deterministic: the same value gives the
/// same text.
pub fn document_to_yaml(doc: &Value) -> String {
    let mut out = String::new();
    match doc {
        Value::Object(m) if !m.is_empty() => write_map(m, 0, false, &mut out),
        Value::Array(a) if !a.is_empty() => write_seq(a, 0, false, &mut out),
        v => {
            out.push_str(&inline(v));
            out.push('\n');
        }
    }
    out
}

fn pad(out: &mut String, indent: usize) {
    for _ in 0..indent {
        out.push(' ');
    }
}

/// A value that fits on the line of its key or dash: a scalar or an empty collection.
fn inline(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => scalar(s),
        Value::Array(_) => "[]".into(),
        Value::Object(_) => "{}".into(),
    }
}

fn is_block(v: &Value) -> bool {
    match v {
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !m.is_empty(),
        _ => false,
    }
}

/// `first_inline`: the first line follows a `- ` the caller already wrote, so it gets no indent.
fn write_map(m: &Map<String, Value>, indent: usize, first_inline: bool, out: &mut String) {
    for (i, (k, v)) in m.iter().enumerate() {
        if !(first_inline && i == 0) {
            pad(out, indent);
        }
        out.push_str(&scalar(k));
        out.push(':');
        write_value(v, indent, out);
    }
}

fn write_seq(a: &[Value], indent: usize, first_inline: bool, out: &mut String) {
    for (i, v) in a.iter().enumerate() {
        if !(first_inline && i == 0) {
            pad(out, indent);
        }
        out.push('-');
        match v {
            Value::Object(m) if !m.is_empty() => {
                out.push(' ');
                write_map(m, indent + 2, true, out);
            }
            Value::Array(s) if !s.is_empty() => {
                out.push(' ');
                write_seq(s, indent + 2, true, out);
            }
            _ => {
                out.push(' ');
                out.push_str(&inline(v));
                out.push('\n');
            }
        }
    }
}

/// What follows `key:` at `indent`.
fn write_value(v: &Value, indent: usize, out: &mut String) {
    if is_block(v) {
        out.push('\n');
        match v {
            Value::Object(m) => write_map(m, indent + 2, false, out),
            Value::Array(a) => write_seq(a, indent + 2, false, out),
            _ => {}
        }
    } else {
        out.push(' ');
        out.push_str(&inline(v));
        out.push('\n');
    }
}

/// A string (value or key) as YAML: plain when safe, else double quoted.
fn scalar(s: &str) -> String {
    if plain_ok(s) {
        s.to_owned()
    } else {
        quote(s)
    }
}

/// Characters a double-quoted scalar may hold raw.
fn printable(c: char) -> bool {
    !c.is_control() && !matches!(c, '\u{2028}' | '\u{2029}' | '\u{FEFF}')
}

/// True when `s` can be written plain and every reader gets the same string back: not empty, no edge space, no
/// control or line character, no indicator at the start, no `:` or flow indicator or ` #` inside, and not something a
/// 1.2 or 1.1 reader would take for a null, boolean or number (or a date or sexagesimal).
fn plain_ok(s: &str) -> bool {
    let Some(first) = s.chars().next() else {
        return false;
    };
    let last = s.chars().next_back().unwrap_or(first);
    if first.is_whitespace() || last.is_whitespace() {
        return false;
    }
    if "-?:,[]{}#&*!|>'\"%@`<=~".contains(first) {
        return false;
    }
    if s.chars()
        .any(|c| !printable(c) || c == '\t' || ":[]{},".contains(c))
        || s.contains(" #")
    {
        return false;
    }
    if !matches!(resolve_plain(s), Resolved::Str) {
        return false;
    }
    // YAML 1.1 words
    if matches!(
        s.to_ascii_lowercase().as_str(),
        "y" | "n" | "yes" | "no" | "on" | "off" | "null" | "true" | "false"
    ) {
        return false;
    }
    !numberish(s)
}

/// Looks like a number, date or version to some reader: starts (after a sign) with a digit or a dot and holds only
/// characters of numbers and dates; or a `0x`/`0o`/`0b` prefix.
fn numberish(s: &str) -> bool {
    let t = s.strip_prefix(['+', '-']).unwrap_or(s);
    let Some(c) = t.chars().next() else {
        return false;
    };
    if !(c.is_ascii_digit() || c == '.') {
        return false;
    }
    if t.len() > 1
        && t.starts_with('0')
        && matches!(t.as_bytes()[1], b'x' | b'X' | b'o' | b'O' | b'b' | b'B')
    {
        return true;
    }
    t.chars()
        .all(|c| c.is_ascii_digit() || "_.,:+-eETZ".contains(c))
}

/// A double-quoted scalar: `\`, `"` and every control or line character escaped, everything else (unicode included)
/// raw.
fn quote(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            '\0' => o.push_str("\\0"),
            c if printable(c) => o.push(c),
            c if (c as u32) <= 0xff => o.push_str(&format!("\\x{:02x}", c as u32)),
            c => o.push_str(&format!("\\u{:04x}", c as u32)),
        }
    }
    o.push('"');
    o
}

// ------------------------------------------------------------------------------------------------- resolution ----

/// What a plain scalar is under the YAML 1.2 core schema.
#[derive(Debug, PartialEq)]
enum Resolved {
    Null,
    Bool(bool),
    Int(Number),
    Float(f64),
    /// `.inf`, `.nan`: valid YAML, not representable in the document.
    NonFinite,
    /// An integer in digits that fits neither `i64` nor `u64`.
    TooBig,
    Str,
}

fn resolve_plain(s: &str) -> Resolved {
    match s {
        "" | "~" | "null" | "Null" | "NULL" => return Resolved::Null,
        "true" | "True" | "TRUE" => return Resolved::Bool(true),
        "false" | "False" | "FALSE" => return Resolved::Bool(false),
        ".inf" | ".Inf" | ".INF" | "+.inf" | "+.Inf" | "+.INF" | "-.inf" | "-.Inf" | "-.INF"
        | ".nan" | ".NaN" | ".NAN" => return Resolved::NonFinite,
        _ => {}
    }
    let digits = |t: &str, radix: u32| !t.is_empty() && t.chars().all(|c| c.is_digit(radix));
    if let Some(h) = s.strip_prefix("0x").filter(|h| digits(h, 16)) {
        return big(u64::from_str_radix(h, 16));
    }
    if let Some(o) = s.strip_prefix("0o").filter(|o| digits(o, 8)) {
        return big(u64::from_str_radix(o, 8));
    }
    let (neg, t) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    if digits(t, 10) {
        if neg {
            return match s.parse::<i64>() {
                Ok(i) => Resolved::Int(i.into()),
                Err(_) => Resolved::TooBig,
            };
        }
        return big(t.parse::<u64>());
    }
    if core_float(t) {
        return match t.parse::<f64>() {
            Ok(f) if f.is_finite() => Resolved::Float(if neg { -f } else { f }),
            _ => Resolved::NonFinite,
        };
    }
    Resolved::Str
}

fn big(r: std::result::Result<u64, std::num::ParseIntError>) -> Resolved {
    match r {
        Ok(u) => Resolved::Int(u.into()),
        Err(_) => Resolved::TooBig,
    }
}

/// `(\.[0-9]+|[0-9]+(\.[0-9]*)?)([eE][-+]?[0-9]+)?` (the sign is stripped by the caller).
fn core_float(t: &str) -> bool {
    let b = t.as_bytes();
    let mut i = 0;
    let int_start = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let int_digits = i - int_start;
    if i < b.len() && b[i] == b'.' {
        i += 1;
        let f = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if int_digits == 0 && i == f {
            return false;
        }
    } else if int_digits == 0 {
        return false;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let e = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == e {
            return false;
        }
    }
    i == b.len()
}

// ------------------------------------------------------------------------------------------------------ reader ----

fn bad(msg: impl std::fmt::Display) -> Error {
    Error::Document(format!("yaml: {msg}"))
}

fn scan(e: ScanError) -> Error {
    bad(format!(
        "{} (line {}, column {})",
        e.info(),
        e.marker().line(),
        e.marker().col() + 1
    ))
}

struct Reader<'a> {
    parser: Parser<'a, saphyr_parser::StrInput<'a>>,
}

impl<'a> Reader<'a> {
    fn next(&mut self) -> Result<(Event<'a>, usize)> {
        match self.parser.next_event() {
            Some(Ok((ev, span))) => Ok((ev, span.start.line())),
            Some(Err(e)) => Err(scan(e)),
            None => Err(bad("unexpected end of the text")),
        }
    }

    /// The node an event starts.
    fn node(&mut self, ev: Event<'a>, line: usize, depth: usize) -> Result<Value> {
        if depth > MAX_DEPTH {
            return Err(bad(format!(
                "nesting deeper than {MAX_DEPTH} (line {line})"
            )));
        }
        match ev {
            Event::Alias(_) => Err(bad(format!(
                "aliases are not accepted in a radio document (line {line})"
            ))),
            Event::Scalar(text, style, anchor, tag) => {
                if anchor != 0 || tag.is_some() {
                    return Err(bad(format!(
                        "anchors and tags are not accepted in a radio document (line {line})"
                    )));
                }
                scalar_value(&text, style, line)
            }
            Event::SequenceStart(anchor, tag) => {
                no_decoration(anchor, tag.is_some(), line)?;
                let mut items = Vec::new();
                loop {
                    let (ev, l) = self.next()?;
                    if matches!(ev, Event::SequenceEnd) {
                        return Ok(Value::Array(items));
                    }
                    items.push(self.node(ev, l, depth + 1)?);
                }
            }
            Event::MappingStart(anchor, tag) => {
                no_decoration(anchor, tag.is_some(), line)?;
                let mut map = Map::new();
                loop {
                    let (ev, l) = self.next()?;
                    if matches!(ev, Event::MappingEnd) {
                        return Ok(Value::Object(map));
                    }
                    let key = match ev {
                        Event::Scalar(text, _, anchor, tag) => {
                            no_decoration(anchor, tag.is_some(), l)?;
                            text.into_owned()
                        }
                        _ => return Err(bad(format!("a key must be a scalar (line {l})"))),
                    };
                    let (ev, vl) = self.next()?;
                    let value = self.node(ev, vl, depth + 1)?;
                    if map.contains_key(&key) {
                        return Err(bad(format!("duplicate key (line {l})")));
                    }
                    map.insert(key, value);
                }
            }
            other => Err(bad(format!(
                "unexpected {} (line {line})",
                event_kind(&other)
            ))),
        }
    }
}

/// The kind of a parser event, never its text.
fn event_kind(ev: &Event<'_>) -> &'static str {
    match ev {
        Event::Nothing => "nothing",
        Event::StreamStart => "stream start",
        Event::StreamEnd => "stream end",
        Event::DocumentStart(_) => "document start",
        Event::DocumentEnd => "document end",
        Event::Alias(_) => "alias",
        Event::Scalar(..) => "scalar",
        Event::SequenceStart(..) => "sequence start",
        Event::SequenceEnd => "sequence end",
        Event::MappingStart(..) => "mapping start",
        Event::MappingEnd => "mapping end",
    }
}

fn no_decoration(anchor: usize, tagged: bool, line: usize) -> Result<()> {
    if anchor != 0 || tagged {
        return Err(bad(format!(
            "anchors and tags are not accepted in a radio document (line {line})"
        )));
    }
    Ok(())
}

fn scalar_value(text: &str, style: ScalarStyle, line: usize) -> Result<Value> {
    if style != ScalarStyle::Plain {
        return Ok(Value::String(text.to_owned()));
    }
    Ok(match resolve_plain(text) {
        Resolved::Null => Value::Null,
        Resolved::Bool(b) => Value::Bool(b),
        Resolved::Int(n) => Value::Number(n),
        Resolved::Float(f) => Number::from_f64(f)
            .map(Value::Number)
            .ok_or_else(|| bad(format!("a number is not finite (line {line})")))?,
        Resolved::NonFinite => return Err(bad(format!("a number is not finite (line {line})"))),
        Resolved::TooBig => return Err(bad(format!("an integer is out of range (line {line})"))),
        Resolved::Str => Value::String(text.to_owned()),
    })
}

/// Parse YAML text into a document value. Exactly one document; see the module docs for what is refused.
pub fn document_from_yaml(text: &str) -> Result<Value> {
    let mut r = Reader {
        parser: Parser::new_from_str(text),
    };
    let (ev, _) = r.next()?;
    if !matches!(ev, Event::StreamStart) {
        return Err(bad("the text does not start a stream"));
    }
    let (ev, _) = r.next()?;
    if matches!(ev, Event::StreamEnd) {
        return Err(bad("the text holds no document"));
    }
    if !matches!(ev, Event::DocumentStart(_)) {
        return Err(bad("the text does not start a document"));
    }
    let (ev, line) = r.next()?;
    let value = r.node(ev, line, 0)?;
    let (ev, line) = r.next()?;
    if !matches!(ev, Event::DocumentEnd) {
        return Err(bad(format!("unexpected {} (line {line})", event_kind(&ev))));
    }
    let (ev, line) = r.next()?;
    match ev {
        Event::StreamEnd => Ok(value),
        Event::DocumentStart(_) => Err(bad(format!(
            "more than one document (second starts at line {line})"
        ))),
        other => Err(bad(format!(
            "unexpected {} (line {line})",
            event_kind(&other)
        ))),
    }
}

// ------------------------------------------------------------------------------------------------- detection ----

/// Text that can be a YAML or JSON document: valid UTF-8 without control characters other than tab and line ends.
fn text_of(bytes: &[u8]) -> Option<&str> {
    if bytes.len() > MAX_DOCUMENT_BYTES {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    text.chars()
        .all(|c| !c.is_control() || matches!(c, '\t' | '\n' | '\r'))
        .then_some(text)
}

/// Does a line of the text start the top-level `radio` key (the signature of a document)?
fn has_radio_key(text: &str) -> bool {
    text.lines()
        .any(|l| l.strip_prefix("radio:").is_some() || l.strip_prefix("\"radio\":").is_some())
}

/// Recognise a radio document by content: JSON (the first non-blank byte is `{`) or YAML with a top-level `radio`
/// key. `None`: the bytes are not a document (binary, other text); `Some(Err)`: they are one but broken; `Some(Ok)`:
/// the document. Never looks at a file name.
pub fn sniff_document(bytes: &[u8]) -> Option<Result<Value>> {
    if bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{') {
        return Some(
            serde_json::from_slice(bytes)
                .map_err(|e| Error::Document(format!("not a JSON document: {e}"))),
        );
    }
    let text = text_of(bytes)?;
    if !has_radio_key(text) {
        return None;
    }
    match document_from_yaml(text) {
        Ok(v @ Value::Object(_)) if v.get("radio").is_some_and(Value::is_string) => Some(Ok(v)),
        Ok(_) => None,
        Err(e) => Some(Err(e)),
    }
}

/// A radio document from bytes: [`sniff_document`], or an error saying what the bytes are not.
pub fn read_document(bytes: &[u8]) -> Result<Value> {
    sniff_document(bytes).unwrap_or_else(|| {
        Err(Error::Document(
            "not a radio document (neither JSON nor YAML with a top-level `radio` key)".into(),
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn round(v: &Value) -> String {
        let y = document_to_yaml(v);
        let back = document_from_yaml(&y).unwrap_or_else(|e| panic!("{e}\n{y}"));
        assert_eq!(&back, v, "round trip of\n{y}");
        y
    }

    #[test]
    fn layout_is_block_style_with_indented_sequences() {
        let v = json!({"radio": "Demo B", "channels": [{"slot": 0, "name": "A B", "tags": []}, {"slot": 1, "name": ""}],
                       "empty": {}, "matrix": [[1, 2], [3]], "flag": true, "none": null});
        let y = round(&v);
        assert_eq!(
            y,
            "channels:\n  - name: A B\n    slot: 0\n    tags: []\n  - name: \"\"\n    slot: 1\nempty: {}\nflag: true\nmatrix:\n  - - 1\n    - 2\n  - - 3\nnone: null\nradio: Demo B\n"
        );
    }

    #[test]
    fn scalars_that_could_be_misread_are_quoted() {
        for s in [
            "0x12",
            "0o17",
            "0b101",
            "on",
            "off",
            "yes",
            "No",
            "y",
            "N",
            "1e3",
            "08",
            "007",
            "-1",
            "+1",
            "1.5",
            ".5",
            "1_000",
            "12:30",
            "2024-01-05",
            "true",
            "False",
            "null",
            "~",
            "",
            " lead",
            "trail ",
            "a: b",
            "a #b",
            "#x",
            "-",
            "- x",
            "? q",
            "&a",
            "*a",
            "!t",
            "|",
            ">",
            "'q'",
            "\"q\"",
            "%d",
            "@a",
            "`b",
            "<<",
            "=",
            "a,b",
            "[x]",
            "{x}",
            ".inf",
            "-.INF",
            ".nan",
            "12345e67",
            "00e1",
        ] {
            let v = json!({"k": s});
            let y = round(&v);
            assert!(y.contains('"'), "{s:?} should be quoted: {y}");
        }
    }

    #[test]
    fn plain_where_safe() {
        for s in [
            "FM-N",
            "9k",
            "100k",
            "144m_max_power",
            "00ff00",
            "e266a2833d",
            "Hello World",
            "a-b",
            "x.y",
            "MAXBCD",
            "Grüße",
            "日本",
            "it's",
            "say \"hi\"",
        ] {
            let y = round(&json!({"k": s}));
            assert_eq!(y, format!("k: {s}\n"), "{s:?}");
        }
    }

    #[test]
    fn special_characters_escape_and_round_trip() {
        for s in [
            "two\nlines\n",
            "tab\there",
            "cr\rlf",
            "nul\0byte",
            "bell\u{7}",
            "del\u{7f}",
            "nel\u{85}",
            "ls\u{2028}ps\u{2029}",
            "bom\u{feff}x",
            "back\\slash",
            "quote\"inside",
            "emoji \u{1F4FB}",
            "\n",
            " ",
            "\u{a0}nbsp",
        ] {
            let y = round(&json!({"k": s}));
            assert_eq!(y.lines().count(), 1, "one line: {y:?}");
        }
        assert_eq!(document_to_yaml(&json!({"k": "a\nb"})), "k: \"a\\nb\"\n");
    }

    #[test]
    fn keys_are_quoted_like_values() {
        let v =
            json!({"1": "a", "01-01-01": "b", "true": 1, "a b": 2, "": 3, "k:v": 4, "ok_key": 5});
        let y = round(&v);
        assert!(y.contains("\"1\": a"));
        assert!(y.contains("\"true\": 1"));
        assert!(y.contains("\"\": 3"));
        assert!(y.contains("\"k:v\": 4"));
        assert!(y.contains("ok_key: 5"));
    }

    #[test]
    fn numbers_stay_what_they_are() {
        let v = json!({"i": 18, "neg": -5, "big": 18446744073709551615u64, "min": i64::MIN, "zero": 0, "f": 1.5,
                       "f1": 1.0, "e": 1e21, "small": 1.5e-7, "negf": -0.25});
        let y = round(&v);
        assert!(y.contains("i: 18\n") && y.contains("f1: 1.0\n"));
        // an integer stays integer, a float stays float
        let back = document_from_yaml(&y).unwrap();
        assert!(back["i"].is_u64() && back["f1"].is_f64() && back["e"].is_f64());
    }

    #[test]
    fn empty_and_scalar_roots() {
        assert_eq!(document_to_yaml(&json!({})), "{}\n");
        assert_eq!(document_to_yaml(&json!([])), "[]\n");
        assert_eq!(document_to_yaml(&json!("x")), "x\n");
        for v in [
            json!({}),
            json!([]),
            json!("x"),
            json!(3),
            json!(null),
            json!([1, {"a": [ ]}]),
            json!([[[1]]]),
        ] {
            round(&v);
        }
    }

    #[test]
    fn deterministic() {
        let v = json!({"b": [1, {"z": 1, "a": "x y"}], "a": {"k": "0x1"}});
        assert_eq!(document_to_yaml(&v), document_to_yaml(&v.clone()));
    }

    #[test]
    fn reader_follows_yaml_12_core_schema() {
        let v = document_from_yaml(
            "a: yes\nb: no\nc: on\nd: 0x1F\ne: 0o17\nf: 08\ng: 1e3\nh: ~\ni:\nj: True\nk: '1'\nl: \"2\"\nm: -0\nn: +7\no: .5\n",
        )
        .unwrap();
        assert_eq!(v["a"], "yes");
        assert_eq!(v["b"], "no");
        assert_eq!(v["c"], "on");
        assert_eq!(v["d"], 31);
        assert_eq!(v["e"], 15);
        assert_eq!(v["f"], 8);
        assert_eq!(v["g"], json!(1000.0));
        assert!(v["h"].is_null() && v["i"].is_null());
        assert_eq!(v["j"], true);
        assert_eq!(v["k"], "1");
        assert_eq!(v["l"], "2");
        assert_eq!(v["m"], 0);
        assert_eq!(v["n"], 7);
        assert_eq!(v["o"], json!(0.5));
    }

    #[test]
    fn reader_accepts_hand_written_forms() {
        let v = document_from_yaml(
            "# comment\n---\nradio: Demo A   # trailing\nlist: [1, 2, 3]\nmap: {a: 1, b: x}\ntext: |\n  line1\n  line2\nfold: >-\n  a\n  b\nsingle: 'it''s'\nseq:\n- a\n- b: 1\n  c: 2\n...\n",
        )
        .unwrap();
        assert_eq!(v["radio"], "Demo A");
        assert_eq!(v["list"], json!([1, 2, 3]));
        assert_eq!(v["map"], json!({"a": 1, "b": "x"}));
        assert_eq!(v["text"], "line1\nline2\n");
        assert_eq!(v["fold"], "a b");
        assert_eq!(v["single"], "it's");
        assert_eq!(v["seq"], json!(["a", {"b": 1, "c": 2}]));
    }

    #[test]
    fn reader_refuses_what_a_document_never_holds() {
        for (text, what) in [
            ("a: &x 1\nb: *x\n", "anchor"),
            ("a: &x 1\n", "anchor without alias"),
            ("a: !!str 1\n", "tag"),
            ("a: !custom {x: 1}\n", "tag on a mapping"),
            ("a: &m {x: 1}\n", "anchor on a mapping"),
            ("a: &s [1]\n", "anchor on a sequence"),
            ("a: 1\na: 2\n", "duplicate key"),
            ("? [a, b]\n: 1\n", "complex key"),
            ("a: 1\n---\nb: 2\n", "two documents"),
            ("a: .inf\n", "inf"),
            ("a: .nan\n", "nan"),
            ("a: 99999999999999999999\n", "too big"),
            ("a: -99999999999999999999\n", "too small"),
            ("a: 0xFFFFFFFFFFFFFFFFF\n", "hex too big"),
            ("a: [1, 2\n", "broken flow"),
            ("a: 1e999\n", "float overflow"),
            ("", "empty"),
            ("# only a comment\n", "no document"),
        ] {
            assert!(document_from_yaml(text).is_err(), "{what} must be refused");
        }
        let deep = format!("{}1{}", "[".repeat(100), "]".repeat(100));
        assert!(document_from_yaml(&deep)
            .unwrap_err()
            .to_string()
            .contains("nesting"));
    }

    #[test]
    fn errors_say_where() {
        let e = document_from_yaml("a: 1\nb: &x 2\n")
            .unwrap_err()
            .to_string();
        assert!(
            e.starts_with("document: yaml: ") && e.contains("line 2"),
            "{e}"
        );
        let e = document_from_yaml("a: [1\n").unwrap_err().to_string();
        assert!(e.contains("line"), "{e}");
    }

    #[test]
    fn key_scalars_keep_their_text() {
        let v = document_from_yaml("1: a\ntrue: b\nnull: c\n\"x\": d\n").unwrap();
        assert_eq!(v, json!({"1": "a", "true": "b", "null": "c", "x": "d"}));
    }

    #[test]
    fn sniffing_recognises_content_not_names() {
        let doc = json!({"radio": "Demo B", "source": {"format": "demo_image"}});
        let yaml = document_to_yaml(&doc);
        assert_eq!(sniff_document(yaml.as_bytes()).unwrap().unwrap(), doc);
        let json_text = serde_json::to_string_pretty(&doc).unwrap();
        assert_eq!(sniff_document(json_text.as_bytes()).unwrap().unwrap(), doc);
        assert_eq!(
            read_document(format!("\u{FEFF}{yaml}").as_bytes()).unwrap(),
            doc
        );
        // not documents
        assert!(sniff_document(&[0u8; 5000]).is_none());
        assert!(sniff_document(b"AH087N\0\0\0").is_none());
        assert!(sniff_document(&[0xff, 0xfe, b'r']).is_none());
        assert!(sniff_document(b"just: text\n").is_none());
        assert!(sniff_document(b"- radio: x\n").is_none());
        assert!(sniff_document(b"radio: \n").is_none());
        assert!(sniff_document(b"radio: 5\n").is_none());
        assert!(sniff_document(b"radio\n").is_none());
        // radio key but not a mapping at the top, or broken
        assert!(sniff_document(b"x: 1\nradio: Demo A\nradio: 2\n")
            .unwrap()
            .is_err());
        assert!(sniff_document(b"radio: &a Demo A\n").unwrap().is_err());
        assert!(sniff_document(b"{ not json").unwrap().is_err());
        let e = read_document(b"hello").unwrap_err().to_string();
        assert!(e.contains("not a radio document"), "{e}");
        assert!(read_document(&[b'a'; 10]).is_err());
    }

    #[test]
    fn oversized_text_is_not_sniffed() {
        let big = vec![b' '; MAX_DOCUMENT_BYTES + 1];
        assert!(text_of(&big).is_none());
    }

    #[test]
    fn a_non_finite_number_is_refused_with_its_line_and_never_quoted() {
        // a float literal and a plain scalar that read as a non-finite number, each on a later line
        for text in [
            "radio: Demo\nlevel: .inf\n",
            "radio: Demo\nlevel: -.INF\n",
            "radio: Demo\nlevel: .nan\n",
            "radio: Demo\nlist: [1, 1e999]\n",
        ] {
            let e = document_from_yaml(text).unwrap_err().to_string();
            assert!(e.contains("not finite") && e.contains("(line 2)"), "{e}");
            assert!(!e.contains("inf") && !e.contains("1e999"), "{e}");
        }
    }

    #[test]
    fn a_second_document_or_content_after_the_end_marker_is_refused_without_the_content() {
        for (text, line) in [
            ("radio: Demo\n---\nPLANTEDKEY: 1\n", "line 2"),
            ("radio: Demo\n...\n---\nPLANTEDKEY: 1\n", "line 3"),
            ("radio: Demo\n... PLANTEDKEY\n", "line 2"),
        ] {
            let e = document_from_yaml(text).unwrap_err().to_string();
            assert!(e.contains(line), "{e}");
            assert!(!e.contains("PLANTEDKEY"), "{e}");
        }
    }
}
