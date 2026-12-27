//! The rules loader: the gate sections, the image policy (schema 0.2.0) and the vendor control table with the USB IN
//! header (schema 0.3.3, ADR 0015) of `protocol.json`, checked and compiled.
//! It is the check of gate rules: it refuses an invalid rule set with an error that names the entry id. The reference
//! twin's loader in `tools/protocol_gate.py` refuses the same rule sets; `tools/spec_check.py` does not check gate rules.
//!
//! The `request_framing` member of an allow entry (schema 0.3.22, capability P38, ADR 0033 approval (a)) names a
//! `fixed_padded` framing of the same dictionary. Reading it here is the only place framing data enters the gate.
//!
//! The `credential_allowlist` (schema 0.3.33, P60, ADR 0040 WP-A2) is checked by the unlock loader
//! ([`crate::unlock`]), which this loader calls: every refusal there names the credential entry id. This loader then
//! compiles each entry's structured match like any other match and keeps the paths of its unlock entry. A credential
//! entry decides only in a gate that the kit built with the per-run secret marker ([`super::Gate::new_with_secret`]).

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use serde_json::Value;

use super::layout::Layout;
use super::matcher::{portable_regex, Matcher, Pred, Scalar};
use super::vendor::{VendorDirection, VendorEntry};
use super::GatePath;
use crate::error::{ProtoError, Result};
use crate::fixed_padded::FixedPadded;
use crate::plan::{FramingDef, SCHEMA};

/// An allow or deny entry, compiled.
#[derive(Debug, Clone)]
pub(crate) struct Entry {
    pub id: String,
    pub matcher: Matcher,
    pub opt_in: Option<String>,
    pub refinement: Option<String>,
    pub targets: Option<Vec<String>>,
    pub except: Vec<String>,
    /// The request framing (schema 0.3.22): the entry decides only frames that pass its strict check, on their valid
    /// bytes. Always `None` on a deny entry.
    pub framing: Option<FixedPadded>,
}

/// A `credential_allowlist` entry, compiled (schema 0.3.33): its id, the gate paths of its unlock entry and its
/// structured matcher (which checks the framing and the checksum of its layout first).
#[derive(Debug, Clone)]
pub(crate) struct CredEntry {
    pub id: String,
    pub paths: Vec<GatePath>,
    pub matcher: Matcher,
    /// The unlock entry, when this entry admits the unlock frame (ADR 0040 WP-A3): it gives the byte ranges of the
    /// secret in an admitted frame. `None` for a re-lock entry.
    pub unlock: Option<crate::unlock::UnlockEntry>,
}

/// A part of the image policy: a static range or a resolver name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PartDef {
    Static(usize, usize),
    Resolver(String),
}

/// The image policy, checked against the image size of the block plan.
#[derive(Debug, Clone)]
pub(crate) struct PolicyDef {
    pub writable: Vec<(String, usize, usize)>,
    pub preserved: Vec<(String, PartDef)>,
}

/// The compiled rules of a protocol dictionary.
#[derive(Debug, Clone)]
pub(crate) struct Rules {
    pub layouts: BTreeMap<String, Layout>,
    pub read: Vec<Entry>,
    pub write: Vec<Entry>,
    pub deny: Vec<Entry>,
    /// The `credential_allowlist` entries (schema 0.3.33), in dictionary order: they decide only in a marked gate.
    pub credentials: Vec<CredEntry>,
    /// The distinct request framings the allow entries name, in dictionary order: deny entries also see the valid
    /// bytes of a frame that passes the strict check of one of them.
    pub padded: Vec<FixedPadded>,
    pub opt_ins: BTreeMap<String, Vec<GatePath>>,
    pub policy: Option<PolicyDef>,
    /// The `vendor_control.requests` entries, in dictionary order.
    pub vendor: Vec<VendorEntry>,
    /// The `vendor_control.deny` entries.
    pub vendor_deny: Vec<VendorEntry>,
}

#[derive(Deserialize)]
struct RawEntry {
    id: String,
    #[serde(rename = "match")]
    matcher: serde_json::Map<String, Value>,
    opt_in: Option<String>,
    refinement: Option<String>,
    targets: Option<Vec<String>>,
    #[serde(rename = "except")]
    except_ids: Option<Vec<String>>,
    request_framing: Option<String>,
}

#[derive(Deserialize)]
struct RawOptIn {
    id: String,
    paths: Vec<GatePath>,
}

#[derive(Deserialize)]
struct RawPart {
    id: String,
    start: Option<usize>,
    length: Option<usize>,
    resolver: Option<String>,
}

#[derive(Deserialize)]
struct RawPolicy {
    writable: Vec<RawPart>,
    #[serde(default)]
    preserved: Vec<RawPart>,
}

#[derive(Deserialize)]
struct RawPlan {
    image_size: usize,
}

/// A `u16` matcher of a vendor entry: an exact number or an inclusive range.
#[derive(Deserialize)]
#[serde(untagged)]
enum RawU16 {
    Exact(u16),
    Range { lo: u16, hi: u16 },
}

#[derive(Deserialize)]
struct RawLength {
    min: usize,
    max: usize,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum RawDirection {
    In,
    Out,
}

#[derive(Deserialize)]
struct RawVendor {
    id: String,
    direction: RawDirection,
    request: u8,
    value: RawU16,
    index: RawU16,
    length: RawLength,
    paths: Option<Vec<GatePath>>,
    opt_in: Option<String>,
}

#[derive(Deserialize)]
struct RawVendorTable {
    requests: Vec<RawVendor>,
    #[serde(default)]
    deny: Vec<RawVendor>,
}

#[derive(Deserialize)]
struct RawUsb {
    in_buffer_size: usize,
    #[serde(default)]
    in_header_bytes: usize,
}

#[derive(Deserialize)]
struct Raw {
    #[serde(default)]
    frame_layouts: Vec<Layout>,
    #[serde(default)]
    framings: Vec<Value>,
    #[serde(default)]
    read_allowlist: Vec<RawEntry>,
    #[serde(default)]
    write_set: Vec<RawEntry>,
    #[serde(default)]
    deny: Vec<RawEntry>,
    #[serde(default)]
    opt_ins: Vec<RawOptIn>,
    image_policy: Option<RawPolicy>,
    block_plan: Option<RawPlan>,
    vendor_control: Option<RawVendorTable>,
    usb: Option<RawUsb>,
}

fn kind_keys(kind: &str) -> Option<&'static [&'static str]> {
    match kind {
        "literal" => Some(&["bytes", "kind"]),
        "regex" => Some(&["kind", "pattern"]),
        "structured" => Some(&["kind", "layout", "where"]),
        _ => None,
    }
}

fn pair(v: &Value) -> Option<(u64, u64)> {
    match v.as_array().map(Vec::as_slice) {
        Some([a, b]) => match (a.as_u64(), b.as_u64()) {
            (Some(a), Some(b)) if a <= b => Some((a, b)),
            _ => None,
        },
        _ => None,
    }
}

fn scalar(v: &Value) -> Option<Scalar> {
    match v {
        Value::String(s) => Some(Scalar::Text(s.clone())),
        Value::Number(n) => n
            .as_i64()
            .map(i128::from)
            .or(n.as_u64().map(i128::from))
            .map(Scalar::Int),
        _ => None,
    }
}

fn hex(s: &str) -> Option<Vec<u8>> {
    let ok = !s.is_empty()
        && s.len().is_multiple_of(2)
        && s.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'));
    ok.then(|| {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or_default())
            .collect()
    })
}

struct Loader {
    problems: Vec<(String, String)>,
    layouts: BTreeMap<String, Layout>,
    /// The dictionary declares schema 1.2.0 or later, which admits the checksum kinds `ones16` and `inv_sum8_plus`.
    new_kinds: bool,
}

impl Loader {
    fn bad(&mut self, who: &str, message: String) {
        self.problems.push((who.to_string(), message));
    }

    fn layouts(&mut self, layouts: Vec<Layout>) {
        for lay in layouts {
            let key = lay.key().to_string();
            if self.layouts.contains_key(&key) {
                self.bad(&key, "the layout is defined twice".into());
            }
            self.layouts.insert(key, lay);
        }
        let known: BTreeSet<String> = self.layouts.keys().cloned().collect();
        let mut problems = Vec::new();
        for lay in self.layouts.values_mut() {
            let Layout::Binary {
                key,
                fields,
                length,
                checksum,
                payload,
            } = lay
            else {
                continue;
            };
            let names: BTreeSet<&String> = fields.iter().map(|f| &f.name).collect();
            if names.len() != fields.len() {
                problems.push((key.clone(), "a field name is used twice".to_string()));
            }
            if let Some(l) = length {
                match fields.iter().position(|f| f.name == l.field) {
                    Some(i) => l.index = i,
                    None => problems.push((
                        key.clone(),
                        format!("the length field {} is not a field of the layout", l.field),
                    )),
                }
            }
            // an unknown kind was refused before the schema; a new kind needs schema 1.2.0
            if let Some(c) = checksum
                .as_ref()
                .filter(|c| !self.new_kinds && NEW_KINDS.contains(&c.kind.as_str()))
            {
                problems.push((
                    key.clone(),
                    format!(
                        "the checksum kind {} needs a schema_version of 1.2.0 or above",
                        c.kind
                    ),
                ));
            }
            if let Some(inner) = payload.as_ref().and_then(|p| p.layout.as_ref()) {
                if !known.contains(inner) {
                    problems.push((
                        key.clone(),
                        format!("the payload names the undeclared layout {inner}"),
                    ));
                }
            }
        }
        for key in self.layouts.keys() {
            let mut chain = vec![key];
            let mut cur = &self.layouts[key];
            while let Some(next) = cur
                .payload_def()
                .and_then(|p| p.layout.as_ref())
                .filter(|l| known.contains(*l))
            {
                if chain.contains(&next) {
                    problems.push((key.clone(), "the payload layouts form a cycle".into()));
                    break;
                }
                chain.push(next);
                cur = &self.layouts[next];
            }
        }
        self.problems.extend(problems);
    }

    fn entry(&mut self, e: &RawEntry) -> Option<Matcher> {
        let who = e.id.as_str();
        let m = &e.matcher;
        let kind = m.get("kind").and_then(Value::as_str).unwrap_or_default();
        let Some(keys) = kind_keys(kind) else {
            self.bad(who, format!("unknown match kind {kind}"));
            return None;
        };
        let have: BTreeSet<&str> = m.keys().map(String::as_str).collect();
        if have != keys.iter().copied().collect() {
            self.bad(
                who,
                format!("a {kind} match has exactly the keys {}", keys.join(", ")),
            );
            return None;
        }
        match kind {
            "literal" => {
                let b = m["bytes"].as_str().and_then(hex);
                if b.is_none() {
                    self.bad(
                        who,
                        "literal bytes must be lower-case hex of at least one byte".into(),
                    );
                }
                b.map(Matcher::Literal)
            }
            "regex" => {
                let r = match m["pattern"].as_str() {
                    Some(p) => portable_regex(p),
                    None => Err("the pattern is not a text".to_string()),
                };
                match r {
                    Ok(r) => Some(Matcher::Regex(r)),
                    Err(problem) => {
                        self.bad(
                            who,
                            format!("the regex is outside the portable subset: {problem}"),
                        );
                        None
                    }
                }
            }
            _ => {
                let name = m["layout"].as_str().unwrap_or_default().to_string();
                if !self.layouts.contains_key(&name) {
                    self.bad(who, format!("names the undeclared layout {name}"));
                    return None;
                }
                let preds = self.where_list(who, &name, &m["where"])?;
                Some(Matcher::Structured(name, preds))
            }
        }
    }

    fn where_list(&mut self, who: &str, layout: &str, v: &Value) -> Option<Vec<Pred>> {
        let Some(list) = v.as_array() else {
            self.bad(who, "where must be a list of predicates".into());
            return None;
        };
        let mut out = Vec::new();
        let mut ok = true;
        for p in list {
            match self.predicate(who, layout, p) {
                Some(p) => out.push(p),
                None => ok = false,
            }
        }
        ok.then_some(out)
    }

    fn field(&mut self, who: &str, layout: &str, name: &Value) -> Option<String> {
        let name = name.as_str().unwrap_or_default();
        if self.layouts[layout].has_field(name) {
            Some(name.to_string())
        } else {
            self.bad(who, format!("the layout {layout} has no field {name}"));
            None
        }
    }

    fn predicate(&mut self, who: &str, layout: &str, p: &Value) -> Option<Pred> {
        let Some(obj) = p.as_object() else {
            self.bad(who, "a predicate must be an object".into());
            return None;
        };
        if let Some(fname) = obj.get("field") {
            let kinds: Vec<&String> = obj.keys().filter(|k| *k != "field").collect();
            let kind = match kinds.as_slice() {
                [k] if ["equals", "one_of", "range"].contains(&k.as_str()) => k.as_str(),
                _ => {
                    let names: Vec<&str> = kinds.iter().map(|k| k.as_str()).collect();
                    self.bad(who, format!("unknown predicate {}", names.join(", ")));
                    return None;
                }
            };
            let f = self.field(who, layout, fname);
            let v = &obj[kind];
            let pred = match kind {
                "equals" => scalar(v).map(|s| Pred::Equals(String::new(), s)),
                "one_of" => v
                    .as_array()
                    .filter(|a| !a.is_empty())
                    .and_then(|a| a.iter().map(scalar).collect::<Option<Vec<_>>>())
                    .map(|s| Pred::OneOf(String::new(), s)),
                _ => pair(v).map(|(lo, hi)| Pred::Range(String::new(), lo, hi)),
            };
            if pred.is_none() {
                self.bad(who, format!("a bad {kind} value"));
            }
            return match (f, pred) {
                (Some(f), Some(Pred::Equals(_, s))) => Some(Pred::Equals(f, s)),
                (Some(f), Some(Pred::OneOf(_, s))) => Some(Pred::OneOf(f, s)),
                (Some(f), Some(Pred::Range(_, lo, hi))) => Some(Pred::Range(f, lo, hi)),
                _ => None,
            };
        }
        let (kind, v) = match obj.iter().next() {
            Some((k, v))
                if obj.len() == 1
                    && ["address_range", "frame_length", "payload_length", "payload"]
                        .contains(&k.as_str()) =>
            {
                (k.as_str(), v)
            }
            _ => {
                let names: Vec<&str> = obj.keys().map(String::as_str).collect();
                self.bad(who, format!("unknown predicate {}", names.join(", ")));
                return None;
            }
        };
        match kind {
            "address_range" => self.address_range(who, layout, v),
            "frame_length" => {
                let r = pair(v).map(|(lo, hi)| Pred::FrameLength(lo, hi));
                if r.is_none() {
                    self.bad(who, "a bad frame_length value".into());
                }
                r
            }
            _ => {
                let Some(pl) = self.layouts[layout].payload_def() else {
                    self.bad(
                        who,
                        format!("{kind} on the layout {layout}, which has no payload"),
                    );
                    return None;
                };
                let inner = pl.layout.clone().filter(|l| self.layouts.contains_key(l));
                if kind == "payload_length" {
                    let r = pair(v).map(|(lo, hi)| Pred::PayloadLength(lo, hi));
                    if r.is_none() {
                        self.bad(who, "a bad payload_length value".into());
                    }
                    return r;
                }
                let Some(inner) = inner else {
                    self.bad(
                        who,
                        format!("payload on the layout {layout}, whose payload has no layout"),
                    );
                    return None;
                };
                let preds = self.where_list(who, &inner, v)?;
                Some(Pred::Payload(inner, preds))
            }
        }
    }

    fn address_range(&mut self, who: &str, layout: &str, v: &Value) -> Option<Pred> {
        let obj = v.as_object().filter(|o| {
            ["address", "length", "lo", "hi"]
                .iter()
                .all(|k| o.contains_key(*k))
                && o.keys()
                    .all(|k| ["address", "length", "lo", "hi", "bound"].contains(&k.as_str()))
        });
        let Some(obj) = obj else {
            self.bad(
                who,
                "address_range needs address, length, lo, hi and an optional bound".into(),
            );
            return None;
        };
        let address = self.field(who, layout, &obj["address"]);
        let length = self.field(who, layout, &obj["length"]);
        let range = pair(&Value::Array(vec![obj["lo"].clone(), obj["hi"].clone()]));
        let bound = obj.get("bound").map(Value::as_str);
        let (Some((lo, hi)), Some(bound)) = (range, bound.unwrap_or(Some(""))) else {
            self.bad(who, "a bad address_range value".into());
            return None;
        };
        Some(Pred::Address {
            address: address?,
            length: length?,
            lo,
            hi,
            bound: obj.get("bound").map(|_| bound.to_string()),
        })
    }

    /// The request framing of an allow entry, checked: the schema version, a declared key, a `fixed_padded` framing.
    fn request_framing(
        &mut self,
        e: &RawEntry,
        versioned: bool,
        framings: &BTreeMap<String, &Value>,
    ) -> Option<FixedPadded> {
        let key = e.request_framing.as_ref()?;
        if !versioned {
            self.bad(
                &e.id,
                "request_framing needs a schema_version of 0.3.22 or above".into(),
            );
            return None;
        }
        let Some(def) = framings.get(key) else {
            self.bad(
                &e.id,
                format!("request_framing names the undeclared framing {key}"),
            );
            return None;
        };
        let framing = serde_json::from_value::<FramingDef>((*def).clone())
            .ok()
            .and_then(|d| FixedPadded::from_def(&d).ok());
        if framing.is_none() {
            self.bad(
                &e.id,
                format!("request_framing names {key}, which is not a fixed_padded framing"),
            );
        }
        framing
    }

    /// A `vendor_control` entry, checked: its ranges, its length bounds, its paths and its opt-in.
    fn vendor(&mut self, e: &RawVendor, opt_ins: &BTreeMap<String, Vec<GatePath>>) -> VendorEntry {
        let who = e.id.as_str();
        let mut range = |name: &str, m: &RawU16| match *m {
            RawU16::Exact(v) => (v, v),
            RawU16::Range { lo, hi } => {
                if lo > hi {
                    self.bad(who, format!("the {name} range has lo {lo} above hi {hi}"));
                }
                (lo, hi)
            }
        };
        let value = range("value", &e.value);
        let index = range("index", &e.index);
        if e.length.min > e.length.max {
            self.bad(
                who,
                format!(
                    "the length bounds have min {} above max {}",
                    e.length.min, e.length.max
                ),
            );
        }
        let paths = e.paths.clone().unwrap_or_default();
        if e.paths.as_ref().is_some_and(Vec::is_empty) {
            self.bad(who, "paths must name at least one path".into());
        }
        for (i, p) in paths.iter().enumerate() {
            if paths[..i].contains(p) {
                self.bad(who, format!("paths names {p} twice"));
            }
        }
        if let Some(o) = e.opt_in.as_ref().filter(|o| !opt_ins.contains_key(*o)) {
            self.bad(who, format!("names the undeclared opt-in {o}"));
        }
        VendorEntry {
            id: e.id.clone(),
            direction: match e.direction {
                RawDirection::In => VendorDirection::In,
                RawDirection::Out => VendorDirection::Out,
            },
            request: e.request,
            value,
            index,
            length: (e.length.min, e.length.max),
            paths,
            opt_in: e.opt_in.clone(),
        }
    }

    /// The per-packet IN header of the `usb` settings must leave room for payload in the IN buffer.
    fn usb(&mut self, usb: Option<&RawUsb>) {
        if let Some(u) = usb.filter(|u| u.in_header_bytes >= u.in_buffer_size) {
            self.bad(
                "usb",
                format!(
                    "in_header_bytes {} must be below in_buffer_size {}",
                    u.in_header_bytes, u.in_buffer_size
                ),
            );
        }
    }

    fn policy(&mut self, policy: Option<RawPolicy>, plan: Option<RawPlan>) -> Option<PolicyDef> {
        let policy = policy?;
        let Some(plan) = plan else {
            self.bad("image_policy", "needs a block_plan (the image size)".into());
            return None;
        };
        let size = plan.image_size;
        let mut ids = BTreeSet::new();
        let mut spans = Vec::new();
        let mut def = PolicyDef {
            writable: Vec::new(),
            preserved: Vec::new(),
        };
        for (kind, parts) in [
            ("writable", &policy.writable),
            ("preserved", &policy.preserved),
        ] {
            for part in parts {
                if !ids.insert(part.id.as_str()) {
                    self.bad(&part.id, "the policy part id is used twice".into());
                }
                let p = match (part.start, part.length, &part.resolver) {
                    (Some(start), Some(length), _) => {
                        let end = start + length;
                        if end > size {
                            self.bad(
                                &part.id,
                                format!("the range {start}..{end} leaves the {size}-byte image"),
                            );
                        }
                        spans.push((start, end, kind, part.id.clone()));
                        PartDef::Static(start, end)
                    }
                    (_, _, r) => PartDef::Resolver(r.clone().unwrap_or_default()),
                };
                match (kind, p) {
                    ("writable", PartDef::Static(s, e)) => {
                        def.writable.push((part.id.clone(), s, e))
                    }
                    (_, p) => def.preserved.push((part.id.clone(), p)),
                }
            }
        }
        spans.sort();
        for (i, (_, e1, k1, id1)) in spans.iter().enumerate() {
            for (s2, _, k2, id2) in &spans[i + 1..] {
                if s2 < e1 && (*k1 == "writable" || *k2 == "writable") {
                    self.bad(id2, format!("the {k2} range overlaps the {k1} range {id1}"));
                }
            }
        }
        Some(def)
    }
}

/// The checksum kinds that schema 1.2.0 added to a binary frame layout.
const NEW_KINDS: [&str; 2] = ["ones16", "inv_sum8_plus"];

/// An unknown checksum kind of a frame layout, refused before the schema so that the error names the layout. A layout
/// without a checksum, or whose key or kind is not a string, is left to the schema.
pub(crate) fn checksum_kinds(v: &Value) -> Result<()> {
    let layouts = v["frame_layouts"].as_array().map_or(&[][..], Vec::as_slice);
    for lay in layouts {
        let (Some(key), Some(kind)) = (lay["key"].as_str(), lay["checksum"]["kind"].as_str())
        else {
            continue;
        };
        if kind != "sum8" && !NEW_KINDS.contains(&kind) {
            return Err(ProtoError::Rules {
                id: key.to_string(),
                message: format!("the checksum kind {kind} is not a known kind"),
            });
        }
    }
    Ok(())
}

fn spec_err(message: String) -> ProtoError {
    ProtoError::Spec {
        step: "protocol.json".to_string(),
        message,
    }
}

impl Rules {
    /// The rules of a protocol dictionary: validated against the kit schema, then checked. The first problem is the
    /// error; it names the entry id.
    pub(crate) fn load(v: &Value) -> Result<Rules> {
        checksum_kinds(v)?;
        rigpack_spec::schema::validate(SCHEMA, v, "protocol.json")
            .map_err(|e| spec_err(e.to_string()))?;
        let raw: Raw = serde_json::from_value(v.clone()).map_err(|e| spec_err(e.to_string()))?;
        let unlock = crate::unlock::load(v)?;
        let mut l = Loader {
            problems: Vec::new(),
            layouts: BTreeMap::new(),
            new_kinds: crate::link::version_of(v).is_some_and(|x| x >= (1, 2, 0)),
        };
        l.layouts(raw.frame_layouts);
        let versioned = !crate::link::version_of(v).is_some_and(|x| x < (0, 3, 22));
        let framings: BTreeMap<String, &Value> = raw
            .framings
            .iter()
            .map(|f| (f["key"].as_str().unwrap_or_default().to_string(), f))
            .collect();
        let opt_in_ids: Vec<String> = raw.opt_ins.iter().map(|o| o.id.clone()).collect();
        let opt_ins: BTreeMap<String, Vec<GatePath>> =
            raw.opt_ins.into_iter().map(|o| (o.id, o.paths)).collect();
        let mut seen = BTreeSet::new();
        let lists = [&raw.read_allowlist, &raw.write_set, &raw.deny];
        let (no_requests, no_deny) = (Vec::new(), Vec::new());
        let (vendor_requests, vendor_deny) = raw
            .vendor_control
            .as_ref()
            .map_or((&no_requests, &no_deny), |t| (&t.requests, &t.deny));
        let ids = lists
            .iter()
            .flat_map(|l| l.iter().map(|e| e.id.clone()))
            .chain(opt_in_ids)
            .chain(
                vendor_requests
                    .iter()
                    .chain(vendor_deny)
                    .map(|e| e.id.clone()),
            )
            .chain(unlock.credentials().iter().map(|c| c.id.clone()));
        for id in ids {
            if !seen.insert(id.clone()) {
                l.bad(
                    &id,
                    "the id is used twice (ids are unique across the gate lists)".into(),
                );
            }
        }
        let allow: BTreeSet<&String> = raw
            .read_allowlist
            .iter()
            .chain(&raw.write_set)
            .map(|e| &e.id)
            .chain(unlock.credentials().iter().map(|c| &c.id))
            .collect();
        let mut compiled: [Vec<Entry>; 3] = Default::default();
        let mut padded: Vec<FixedPadded> = Vec::new();
        for (n, list) in lists.iter().enumerate() {
            for e in list.iter() {
                let mut framing = None;
                if n < 2 {
                    framing = l.request_framing(e, versioned, &framings);
                    if let Some(f) = framing.as_ref().filter(|f| !padded.contains(f)) {
                        padded.push(f.clone());
                    }
                    if e.except_ids.is_some() {
                        l.bad(&e.id, "except is only for deny entries".into());
                    }
                    if let Some(o) = e.opt_in.as_ref().filter(|o| !opt_ins.contains_key(*o)) {
                        l.bad(&e.id, format!("names the undeclared opt-in {o}"));
                    }
                } else {
                    let carried = [
                        ("refinement", e.refinement.is_some()),
                        ("opt_in", e.opt_in.is_some()),
                        ("targets", e.targets.is_some()),
                        ("request_framing", e.request_framing.is_some()),
                    ];
                    for (k, _) in carried.iter().filter(|(_, has)| *has) {
                        l.bad(&e.id, format!("a deny entry cannot carry {k}"));
                    }
                    for x in e.except_ids.iter().flatten().filter(|x| !allow.contains(x)) {
                        l.bad(
                            &e.id,
                            format!("except names {x}, which is not an allow entry"),
                        );
                    }
                }
                if let Some(matcher) = l.entry(e) {
                    compiled[n].push(Entry {
                        id: e.id.clone(),
                        matcher,
                        opt_in: e.opt_in.clone(),
                        refinement: e.refinement.clone(),
                        targets: e.targets.clone(),
                        except: e.except_ids.clone().unwrap_or_default(),
                        framing,
                    });
                }
            }
        }
        let credentials: Vec<CredEntry> = unlock
            .credentials()
            .iter()
            .filter_map(|c| {
                let raw = RawEntry {
                    id: c.id.clone(),
                    matcher: c.match_spec().as_object().cloned().unwrap_or_default(),
                    opt_in: None,
                    refinement: None,
                    targets: None,
                    except_ids: None,
                    request_framing: None,
                };
                let paths = c
                    .paths()
                    .iter()
                    .map(|p| match p {
                        crate::unlock::UnlockPath::Read => GatePath::Read,
                        crate::unlock::UnlockPath::Write => GatePath::Write,
                    })
                    .collect();
                let secret = match c.frame {
                    crate::unlock::CredentialFrame::Unlock => unlock.entry(&c.unlock).cloned(),
                    crate::unlock::CredentialFrame::Relock => None,
                };
                l.entry(&raw).map(|matcher| CredEntry {
                    id: c.id.clone(),
                    paths,
                    matcher,
                    unlock: secret,
                })
            })
            .collect();
        let vendor: Vec<VendorEntry> = vendor_requests
            .iter()
            .map(|e| l.vendor(e, &opt_ins))
            .collect();
        let vendor_deny: Vec<VendorEntry> =
            vendor_deny.iter().map(|e| l.vendor(e, &opt_ins)).collect();
        l.usb(raw.usb.as_ref());
        let policy = l.policy(raw.image_policy, raw.block_plan);
        if let Some((id, message)) = l.problems.into_iter().next() {
            return Err(ProtoError::Rules { id, message });
        }
        let [read, write, deny] = compiled;
        Ok(Rules {
            layouts: l.layouts,
            read,
            write,
            deny,
            credentials,
            padded,
            opt_ins,
            policy,
            vendor,
            vendor_deny,
        })
    }

    /// Check the names the dictionary uses against what the pack type provides: every refinement and resolver an
    /// entry names is provided, and every provided one is named.
    pub(crate) fn bind(&self, refinements: &[&str], resolvers: &[&str]) -> Result<()> {
        let entries = self.read.iter().chain(&self.write);
        let named: BTreeSet<&str> = entries.filter_map(|e| e.refinement.as_deref()).collect();
        let used: BTreeSet<&str> = self
            .policy
            .iter()
            .flat_map(|p| &p.preserved)
            .filter_map(|(_, p)| match p {
                PartDef::Resolver(r) => Some(r.as_str()),
                PartDef::Static(..) => None,
            })
            .collect();
        let bad = |id: &str, message: String| {
            Err(ProtoError::Rules {
                id: id.to_string(),
                message,
            })
        };
        for (what, named, provided) in [
            ("refinement", &named, refinements),
            ("resolver", &used, resolvers),
        ] {
            if let Some(n) = named.iter().find(|n| !provided.contains(n)) {
                return bad(n, format!("the pack type provides no {what} {n}"));
            }
            if let Some(p) = provided.iter().find(|p| !named.contains(*p)) {
                return bad(
                    p,
                    format!("the pack type provides the {what} {p}, which no entry names"),
                );
            }
        }
        Ok(())
    }
}
