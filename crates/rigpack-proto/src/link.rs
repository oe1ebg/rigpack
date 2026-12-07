//! The link of a pack to a serial port (SPEC R12, ADR 0031 step 2): the port rules of `protocol.json` (schema 0.3.5,
//! the `ports` array), the flow control of its `transport`, and the two functions of the binding API that read them,
//! [`classify_ports`] and [`link_settings`]. Sans-IO: the caller describes the ports; nothing is opened here.
//!
//! The semantic checks of the new blocks live here ([`load_blocks`], called by `Protocol::from_value`). The portable
//! regex grammar of a `name_pattern` is the one of the gate entries: the pattern is checked by the gate's own loader.

use std::collections::BTreeSet;

use regex::bytes::Regex;
use rigpack_spec::{Error, Spec};
use serde_json::{json, Map, Value};

use crate::error::{ProtoError, Result};
use crate::plan::Protocol;

/// The first protocol schema version with `ports` and `transport.flow_control`.
const SINCE: (u64, u64, u64) = (0, 3, 5);

/// The reason of a port that no rule of any pack matches.
pub const UNCLASSIFIED_REASON: &str = "no pack has a rule for this port";

/// The class a port rule gives a port.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortClass {
    /// A programming port of the pack's radios.
    Programming,
    /// It may be a programming port.
    Candidate,
    /// It is not a programming port.
    Excluded,
}

impl PortClass {
    /// The name in the dictionary and in results.
    pub fn name(self) -> &'static str {
        match self {
            PortClass::Programming => "programming",
            PortClass::Candidate => "candidate",
            PortClass::Excluded => "excluded",
        }
    }

    /// Whether a user is offered a port of this class.
    pub fn offered(self) -> bool {
        !matches!(self, PortClass::Excluded)
    }
}

/// The flow control of a serial line (schema 0.3.5). Absent in the dictionary means none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowControl {
    /// No flow control.
    None,
    /// Software flow control.
    Software,
    /// Hardware flow control.
    Hardware,
}

impl FlowControl {
    /// The name in the dictionary and in results.
    pub fn name(self) -> &'static str {
        match self {
            FlowControl::None => "none",
            FlowControl::Software => "software",
            FlowControl::Hardware => "hardware",
        }
    }
}

/// One port rule: every key present in the match must hold.
#[derive(Debug, Clone)]
pub struct PortRule {
    usb_vendor: Option<String>,
    usb_product: Option<String>,
    name_pattern: Option<(String, Regex)>,
    description_contains: Option<String>,
    /// The class the rule gives a matching port.
    pub class: PortClass,
    /// Why.
    pub reason: String,
}

/// A port as the system describes it, after the shape check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Port {
    name: String,
    usb_vendor: Option<String>,
    usb_product: Option<String>,
    description: Option<String>,
}

impl PortRule {
    fn matches(&self, p: &Port) -> bool {
        let same = |want: &Option<String>, have: &Option<String>| {
            want.as_ref().is_none_or(|w| have.as_ref() == Some(w))
        };
        same(&self.usb_vendor, &p.usb_vendor)
            && same(&self.usb_product, &p.usb_product)
            && self
                .name_pattern
                .as_ref()
                .is_none_or(|(_, re)| re.is_match(p.name.as_bytes()))
            && self.description_contains.as_ref().is_none_or(|w| {
                p.description
                    .as_ref()
                    .is_some_and(|d| d.to_lowercase().contains(w))
            })
    }

    /// The match as a comparable key, to find two rules with the same match.
    fn identity(&self) -> (Option<&str>, Option<&str>, Option<&str>, Option<&str>) {
        (
            self.usb_vendor.as_deref(),
            self.usb_product.as_deref(),
            self.name_pattern.as_ref().map(|(p, _)| p.as_str()),
            self.description_contains.as_deref(),
        )
    }
}

/// What the loader reads of the 0.3.5 blocks.
#[derive(Debug, Clone)]
pub(crate) struct Blocks {
    pub(crate) ports: Vec<PortRule>,
    pub(crate) flow_control: FlowControl,
}

fn spec_err(step: &str, message: String) -> ProtoError {
    ProtoError::Spec {
        step: step.to_string(),
        message,
    }
}

pub(crate) fn version_of(v: &Value) -> Option<(u64, u64, u64)> {
    let mut it = v.get("schema_version")?.as_str()?.split('.');
    let mut n = || it.next()?.parse::<u64>().ok();
    Some((n()?, n()?, n()?))
}

/// Check a `name_pattern` with the gate's loader (the one regex grammar of the kit): a copy of the protocol whose
/// only gate entry is a regex entry with that pattern must load.
fn check_grammar(v: &Value, pattern: &str) -> std::result::Result<(), String> {
    let mut doc = v.clone();
    if let Some(top) = doc.as_object_mut() {
        for k in [
            "write_set",
            "deny",
            "opt_ins",
            "vendor_control",
            "image_policy",
            "ports",
        ] {
            top.remove(k);
        }
        top.insert(
            "read_allowlist".to_string(),
            json!([{
                "id": "port_name_pattern",
                "match": {"kind": "regex", "pattern": pattern},
                "evidence": "?",
                "source": ["capture"]
            }]),
        );
    }
    match crate::gate::rules::Rules::load(&doc) {
        Ok(_) => Ok(()),
        Err(ProtoError::Rules { message, .. }) => Err(message),
        Err(e) => Err(e.to_string()),
    }
}

fn lower_hex4(s: &str) -> bool {
    s.len() == 4 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The semantic checks of `ports` and `transport.flow_control`, and their values.
pub(crate) fn load_blocks(v: &Value) -> Result<Blocks> {
    let flow = v.pointer("/transport/flow_control");
    let rules = v.get("ports");
    if flow.is_some() || rules.is_some() {
        let old = version_of(v).is_some_and(|x| x < SINCE);
        if old {
            let (step, what) = if rules.is_some() {
                ("ports", "ports")
            } else {
                ("transport", "transport.flow_control")
            };
            return Err(spec_err(
                step,
                format!("{what} needs a schema_version of 0.3.5 or above"),
            ));
        }
    }
    let flow_control = match flow.and_then(Value::as_str) {
        Some("software") => FlowControl::Software,
        Some("hardware") => FlowControl::Hardware,
        _ => FlowControl::None,
    };
    let mut ports: Vec<PortRule> = Vec::new();
    for (i, r) in rules
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        let who = format!("ports[{i}]");
        let m = &r["match"];
        let text = |k: &str| m.get(k).and_then(Value::as_str);
        let vendor = text("usb_vendor").map(str::to_lowercase);
        let product = text("usb_product").map(str::to_lowercase);
        if product.is_some() && vendor.is_none() {
            return Err(spec_err(
                &who,
                "a usb_product needs a usb_vendor in the same match".to_string(),
            ));
        }
        let name_pattern = match text("name_pattern") {
            None => None,
            Some(p) => {
                check_grammar(v, p).map_err(|problem| {
                    spec_err(
                        &who,
                        format!("the name_pattern is outside the portable regex subset: {problem}"),
                    )
                })?;
                let re = Regex::new(&format!("(?s-u)\\A(?:{p})\\z"))
                    .map_err(|e| spec_err(&who, e.to_string()))?;
                Some((p.to_string(), re))
            }
        };
        let description_contains = match text("description_contains") {
            None => None,
            Some(d) if d.trim().is_empty() => {
                return Err(spec_err(&who, "description_contains is blank".to_string()))
            }
            Some(d) => Some(d.trim().to_lowercase()),
        };
        let class = match r["class"].as_str() {
            Some("programming") => PortClass::Programming,
            Some("candidate") => PortClass::Candidate,
            _ => PortClass::Excluded,
        };
        let rule = PortRule {
            usb_vendor: vendor,
            usb_product: product,
            name_pattern,
            description_contains,
            class,
            reason: r["reason"].as_str().unwrap_or_default().to_string(),
        };
        if ports.iter().any(|o| o.identity() == rule.identity()) {
            return Err(spec_err(
                &who,
                "another rule of the pack has the same match".to_string(),
            ));
        }
        ports.push(rule);
    }
    Ok(Blocks {
        ports,
        flow_control,
    })
}

/// One pack of the kit as the link functions need it: its id and its spec.
#[derive(Clone, Copy)]
pub struct LinkPack<'a> {
    /// The pack id.
    pub id: &'a str,
    /// The pack's spec.
    pub spec: &'a Spec,
}

fn protocol(p: &LinkPack<'_>) -> rigpack_spec::Result<Protocol> {
    Protocol::from_spec(p.spec).map_err(|e| Error::Spec(format!("{}: {e}", p.id)))
}

fn request(message: String) -> Error {
    Error::Request(message)
}

/// The usb id of a port description: absent, or a string of 4 hex digits (compared case-insensitively).
fn usb_id(o: &Map<String, Value>, key: &str, at: usize) -> rigpack_spec::Result<Option<String>> {
    match o.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if lower_hex4(s) => Ok(Some(s.to_lowercase())),
        Some(_) => Err(request(format!(
            "ports[{at}]: {key} must be a string of 4 hex digits"
        ))),
    }
}

pub(crate) fn parse_ports(ports: &Value) -> rigpack_spec::Result<Vec<Port>> {
    let list = ports
        .as_array()
        .ok_or_else(|| request("ports must be a list".to_string()))?;
    list.iter()
        .enumerate()
        .map(|(at, p)| {
            let o = p
                .as_object()
                .ok_or_else(|| request(format!("ports[{at}] must be an object")))?;
            let name = match o.get("name") {
                Some(Value::String(s)) if !s.is_empty() => s.clone(),
                _ => {
                    return Err(request(format!(
                        "ports[{at}]: name must be a non-empty string"
                    )))
                }
            };
            let description = match o.get("description") {
                None | Some(Value::Null) => None,
                Some(Value::String(s)) => Some(s.clone()),
                Some(_) => {
                    return Err(request(format!(
                        "ports[{at}]: description must be a string"
                    )))
                }
            };
            Ok(Port {
                name,
                usb_vendor: usb_id(o, "usb_vendor", at)?,
                usb_product: usb_id(o, "usb_product", at)?,
                description,
            })
        })
        .collect()
}

/// `classify_ports`: the class of each port under the port rules of the packs, in the order of the input.
///
/// Within a pack the first matching rule decides; packs are visited in the order given. The class and the reason
/// come from the first pack with a matching rule; `packs` lists every pack with a matching rule. A port that no
/// rule matches is `unclassified`. Each entry is `{name, class, offered, reason, packs}` and nothing else. A bad
/// input is a `request` error.
pub fn classify_ports(packs: &[LinkPack<'_>], ports: &Value) -> rigpack_spec::Result<Value> {
    let ports = parse_ports(ports)?;
    let protocols: Vec<(&str, Protocol)> = packs
        .iter()
        .map(|p| protocol(p).map(|x| (p.id, x)))
        .collect::<rigpack_spec::Result<_>>()?;
    Ok(classify_loaded(&protocols, &ports))
}

/// The classification over protocols that are already loaded.
pub(crate) fn classify_loaded(protocols: &[(&str, Protocol)], ports: &[Port]) -> Value {
    let out = ports
        .iter()
        .map(|port| {
            let hits: Vec<(&str, &PortRule)> = protocols
                .iter()
                .filter_map(|(id, p)| p.ports.iter().find(|r| r.matches(port)).map(|r| (*id, r)))
                .collect();
            let (class, offered, reason) = match hits.first() {
                Some((_, r)) => (r.class.name(), r.class.offered(), r.reason.as_str()),
                None => ("unclassified", false, UNCLASSIFIED_REASON),
            };
            json!({
                "name": port.name,
                "class": class,
                "offered": offered,
                "reason": reason,
                "packs": hits.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
            })
        })
        .collect();
    Value::Array(out)
}

/// `link_settings`: the serial settings of the pack `id`, as its `protocol.json` declares them. An unknown id is a
/// `request` error; a pack without a serial transport is `unsupported`, and the message of one that declares `ble`
/// also names the Bluetooth link.
pub fn link_settings(packs: &[LinkPack<'_>], id: &str) -> rigpack_spec::Result<Value> {
    let p = packs
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| request(format!("unknown pack {id:?}")))?;
    settings_of(p.id, &protocol(p)?)
}

/// The link settings of a loaded protocol.
pub(crate) fn settings_of(id: &str, proto: &Protocol) -> rigpack_spec::Result<Value> {
    let Some(t) = proto.transport.as_ref() else {
        return Err(Error::Unsupported(match proto.ble() {
            Some(_) => "the pack has no serial transport; it declares a Bluetooth link",
            None => "the pack has no serial transport",
        }));
    };
    let mut bauds: Vec<u32> = match &proto.rate_search {
        Some(s) => s.rates.clone(),
        None => vec![t.rate],
    };
    if let Some(c) = &proto.rate_change {
        if !bauds.contains(&c.rate) {
            bauds.push(c.rate);
        }
    }
    let mut seen = BTreeSet::new();
    bauds.retain(|b| seen.insert(*b));
    let parity = match t.parity {
        crate::action::Parity::None => "none",
        crate::action::Parity::Even => "even",
        crate::action::Parity::Odd => "odd",
    };
    Ok(json!({
        "pack": id,
        "default_baud": t.rate,
        "allowed_bauds": bauds,
        "data_bits": t.data_bits,
        "parity": parity,
        "stop_bits": t.stop_bits,
        "flow_control": proto.flow_control.name(),
        "details": {"inter_frame_ms": t.inter_frame_ms},
    }))
}
