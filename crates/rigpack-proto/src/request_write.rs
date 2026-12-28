//! The request-driven write (schema 0.3.15, capability P26, ADR 0026 option 2).
//!
//! In a request-driven write the radio, not the host, says which slice of the image it wants next: it sends a request
//! with an address and a count, and the host answers with one data frame that carries exactly that slice. The radio asks
//! in its own order and its own size, may ask for a slice twice and may skip one.
//!
//! * [`RequestWriteSet`] holds the `request_write` declarations of a protocol, each scoped by model codes and firmware
//!   strings; [`RequestWriteSet::for_identity`] gives the [`RequestWrite`] of an identity, or none. The declarations are
//!   compile-time pack data: no file, environment variable, option or client adds, widens or switches off one.
//! * [`RequestWrite`] names the write sequence, the frame layout of the radio's request (its address and count fields)
//!   and the frame layout of the host's data frame (its address, count and payload). It decodes both from raw frames
//!   ([`RequestWrite::decode_request`], [`RequestWrite::decode_data`]) and is the one place that serves a slice:
//!   [`RequestWrite::serve`] returns bytes only from an [`ApprovedImage`], or a [`ServeRefusal`] that names the offset.
//! * [`RequestServer`] is the machine shape: it is built only from an [`ApprovedImage`] and holds no other image or
//!   buffer to serve from. A pack's write machine asks it what to do with each request ([`RequestServer::on_request`]) and
//!   emits every data frame as [`Action::Serve`], never as a plain [`Action::Send`] ([`send_served`]).
//!
//! The kit's driver checks each served frame before the gate: it decodes the radio's request and the data frame with the
//! same declaration and compares the frame with the approved image (`served-bytes-differ`). This module is sans-IO and
//! never gates or sends anything.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;

use crate::action::{Action, Millis, Served};
use crate::driver_pack::Identity;
use crate::error::{ProtoError, Result};
use crate::machine::{Core, Resolved};
use crate::write_policy::ApprovedImage;

/// The schema version that introduced `request_write`.
const REQUEST_WRITE_SINCE: (u64, u64, u64) = (0, 3, 15);

/// The deepest chain of payload layouts a declaration may walk.
const MAX_DEPTH: usize = 8;

fn spec_err(key: &str, message: String) -> ProtoError {
    ProtoError::Spec {
        step: format!("request_write {key}"),
        message,
    }
}

#[derive(Debug, Clone, Deserialize)]
struct FieldDef {
    name: String,
    offset: usize,
    width: usize,
    #[serde(default)]
    byte_order: Option<String>,
    /// The MSB-first bit range of the field (schema 0.3.30).
    #[serde(default)]
    bit_offset: Option<u32>,
    #[serde(default)]
    bit_count: Option<u32>,
    /// The field exists only in the long form (schema 0.3.30).
    #[serde(default)]
    long_only: bool,
}

#[derive(Debug, Clone, Deserialize)]
struct LengthDef {
    field: String,
    adjust: i64,
}

#[derive(Debug, Clone, Deserialize)]
struct ChecksumDef {
    #[serde(default = "sum8_kind")]
    kind: String,
    start: i64,
    end: i64,
    at: i64,
    /// The byte order of the words of `ones16` (schema 1.2.0).
    #[serde(default)]
    byte_order: Option<String>,
    /// The constant of `inv_sum8_plus` (schema 1.2.0).
    #[serde(default)]
    constant: Option<i64>,
}

fn sum8_kind() -> String {
    "sum8".to_string()
}

/// The schema version that introduced the checksum kinds `ones16` and `inv_sum8_plus`.
const NEW_CHECKSUM_KINDS_SINCE: (u64, u64, u64) = (1, 2, 0);

/// Whether the checksum of a binary frame layout holds for `frame`: the one arithmetic of every checksum kind that the
/// kit checks (`sum8`, `ones16`, `inv_sum8_plus`). `span` is the checked byte range and `at` the offset of the stored
/// checksum; both were resolved against the frame length already. A stored checksum or a span that does not lie inside
/// the frame never holds, and neither does a kind that is not one of the three.
pub(crate) fn checksum_holds(
    kind: &str,
    byte_order: Option<&str>,
    constant: Option<i64>,
    frame: &[u8],
    span: (usize, usize),
    at: usize,
) -> bool {
    let (s, e) = span;
    if s > e || e > frame.len() {
        return false;
    }
    let sum8 = || frame[s..e].iter().fold(0u8, |x, &y| x.wrapping_add(y));
    match kind {
        "sum8" => frame.get(at) == Some(&sum8()),
        "inv_sum8_plus" => {
            let c = constant.unwrap_or(0).rem_euclid(256) as u8;
            frame.get(at) == Some(&(!sum8()).wrapping_add(c))
        }
        "ones16" => {
            let Some(stored) = frame.get(at..at + 2) else {
                return false;
            };
            let le = byte_order == Some("le");
            // a byte of the stored checksum that lies inside the span counts as zero; an odd span ends with a zero byte
            let byte = |j: usize| {
                if j >= e || j == at || j == at + 1 {
                    0
                } else {
                    u32::from(frame[j])
                }
            };
            let mut sum: u32 = 0;
            let mut i = s;
            while i < e {
                let (b0, b1) = (byte(i), byte(i + 1));
                sum += if le { (b1 << 8) | b0 } else { (b0 << 8) | b1 };
                i += 2;
            }
            while sum > 0xFFFF {
                sum = (sum & 0xFFFF) + (sum >> 16);
            }
            let want = !(sum as u16);
            let got = if le {
                u16::from_le_bytes([stored[0], stored[1]])
            } else {
                u16::from_be_bytes([stored[0], stored[1]])
            };
            want == got
        }
        _ => false,
    }
}

#[derive(Debug, Clone, Deserialize)]
struct PayloadDef {
    start: i64,
    end: i64,
    #[serde(default)]
    layout: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct LayoutDef {
    key: String,
    kind: String,
    #[serde(default)]
    fields: Vec<FieldDef>,
    #[serde(default)]
    length: Option<LengthDef>,
    #[serde(default)]
    checksum: Option<ChecksumDef>,
    #[serde(default)]
    payload: Option<PayloadDef>,
    /// The short and the long form (schema 0.3.30).
    #[serde(default)]
    forms: Option<crate::bit_fields::Forms>,
}

type Layouts = BTreeMap<String, LayoutDef>;

fn at(v: i64, n: usize) -> i64 {
    if v < 0 {
        v + n as i64
    } else {
        v
    }
}

fn span(start: i64, end: i64, n: usize) -> Option<(usize, usize)> {
    let (s, e) = (at(start, n), at(end, n));
    (0 <= s && s <= e && e <= n as i64).then_some((s as usize, e as usize))
}

impl LayoutDef {
    /// The frame through this layout: every field, after the length and the checksum held.
    fn read(&self, frame: &[u8]) -> Option<BTreeMap<&str, u64>> {
        let n = frame.len();
        // a layout with forms parses a frame of exactly its short or its long length, nothing else
        let long = match &self.forms {
            Some(forms) => Some(forms.admits(n)?),
            None => None,
        };
        let mut values = BTreeMap::new();
        for f in &self.fields {
            if f.long_only && long != Some(true) {
                continue;
            }
            let raw = frame.get(f.offset..f.offset + f.width)?;
            let v = match (f.bit_offset, f.bit_count) {
                (Some(first), Some(count)) => crate::bit_fields::msb_bits(raw, first, count)?,
                _ => {
                    let fold = |a: u64, b: &u8| (a << 8) | u64::from(*b);
                    if f.byte_order.as_deref() == Some("le") {
                        raw.iter().rev().fold(0, fold)
                    } else {
                        raw.iter().fold(0, fold)
                    }
                }
            };
            values.insert(f.name.as_str(), v);
        }
        if let Some(l) = &self.length {
            if *values.get(l.field.as_str())? as i64 + l.adjust != n as i64 {
                return None;
            }
        }
        if let Some(c) = &self.checksum {
            let (s, e) = span(c.start, c.end, n)?;
            let a = at(c.at, n);
            if a < 0 || a >= n as i64 {
                return None;
            }
            if !checksum_holds(
                &c.kind,
                c.byte_order.as_deref(),
                c.constant,
                frame,
                (s, e),
                a as usize,
            ) {
                return None;
            }
        }
        Some(values)
    }
}

/// A field reference: `name`, or `layout.name` when the field name is not unique along the payload layouts.
fn split(reference: &str) -> (Option<&str>, &str) {
    match reference.split_once('.') {
        Some((layout, name)) => (Some(layout), name),
        None => (None, reference),
    }
}

/// The key of the layout that holds the field `reference`, found from `key` through the payload layouts: the first layout
/// of the chain that has the field, or the named one for a `layout.name` reference.
fn holder(layouts: &Layouts, key: &str, reference: &str) -> Option<String> {
    let (only, field) = split(reference);
    let mut cur = key;
    for _ in 0..MAX_DEPTH {
        let l = layouts.get(cur)?;
        if l.kind != "binary" {
            return None;
        }
        if only.is_none_or(|o| o == l.key) && l.fields.iter().any(|f| f.name == field) {
            return Some(l.key.clone());
        }
        cur = l.payload.as_ref()?.layout.as_deref()?;
    }
    None
}

/// Read `names` out of `frame` through the layout `key`: the values, and the bytes of the layout that holds them.
fn walk<'a>(
    layouts: &Layouts,
    key: &str,
    frame: &'a [u8],
    holder_key: &str,
    names: &[&str],
) -> Option<(Vec<u64>, &'a [u8])> {
    let mut cur = key;
    let mut bytes = frame;
    for _ in 0..MAX_DEPTH {
        let l = layouts.get(cur)?;
        let values = l.read(bytes)?;
        if l.key == holder_key {
            let out: Option<Vec<u64>> = names.iter().map(|n| values.get(n).copied()).collect();
            return Some((out?, bytes));
        }
        let p = l.payload.as_ref()?;
        let (s, e) = span(p.start, p.end, bytes.len())?;
        bytes = &bytes[s..e];
        cur = p.layout.as_deref()?;
    }
    None
}

/// What happens with a request whose count is zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZeroCount {
    /// The request ends the data phase: the radio has all it wants.
    End,
    /// The request is refused like any request outside the image.
    Refuse,
}

/// The layout and the field names of a frame of a declaration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameDecl {
    /// The key of the frame layout.
    pub layout: String,
    /// The address field: `name`, or `layout.name` when the name is not unique along the payload layouts.
    pub address: String,
    /// The count field, named like the address field.
    pub count: String,
    /// The key of the layout that holds both fields (the layout itself or one of its payload layouts).
    holder: String,
}

/// A request of the radio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Request {
    /// The first byte of the image the radio asks for.
    pub address: u32,
    /// How many bytes it asks for.
    pub count: u32,
}

/// A data frame of the host, decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DataFrame<'a> {
    /// The address the frame carries.
    pub address: u32,
    /// The count the frame carries.
    pub count: u32,
    /// The bytes after the payload offset of the data layout, whatever their number.
    pub payload: &'a [u8],
}

/// Why a slice cannot be served: the offset of the first byte that is not in the image, and the region it is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServeRefusal {
    /// The offset of the first byte that is not served: the address when it is outside the image, otherwise the end of
    /// the image.
    pub offset: u64,
    /// `request` for a count the declaration forbids, `image` for a range that is not fully inside the image.
    pub region: &'static str,
    /// What is wrong.
    pub message: String,
}

impl std::fmt::Display for ServeRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} at offset {} in {}",
            self.message, self.offset, self.region
        )
    }
}

impl std::error::Error for ServeRefusal {}

/// One `request_write` declaration for an identity: what the radio asks and what the host answers.
#[derive(Debug, Clone)]
pub struct RequestWrite {
    /// The key of the declaration.
    pub key: String,
    /// The write sequence of the protocol that runs the data phase.
    pub sequence: String,
    /// The step whose framing and timeout apply to the radio's requests.
    pub request_step: String,
    /// The radio's request.
    pub request: FrameDecl,
    /// The host's data frame.
    pub data: FrameDecl,
    /// Where the payload of the data frame starts, counted from the start of the layout that holds the address and the
    /// count; it runs to the end of that layout.
    pub payload_offset: usize,
    /// What a request with a count of zero does.
    pub zero_count: ZeroCount,
    layouts: Arc<Layouts>,
}

impl RequestWrite {
    /// Whether `other` makes the same declaration as `self`: key, sequence, request step, both frames, payload offset
    /// and zero-count rule. The layouts that the declaration resolves its fields against are left out. The driver
    /// compares a pack's hook with its dictionary with this (R10.16).
    pub fn same_declaration(&self, other: &RequestWrite) -> bool {
        self.key == other.key
            && self.sequence == other.sequence
            && self.request_step == other.request_step
            && self.request == other.request
            && self.data == other.data
            && self.payload_offset == other.payload_offset
            && self.zero_count == other.zero_count
    }

    /// The radio's request decoded by the declared layout, or `None` when the frame does not parse as one.
    pub fn decode_request(&self, frame: &[u8]) -> Option<Request> {
        let d = &self.request;
        let (v, _) = walk(
            &self.layouts,
            &d.layout,
            frame,
            &d.holder,
            &[split(&d.address).1, split(&d.count).1],
        )?;
        Some(Request {
            address: u32::try_from(v[0]).ok()?,
            count: u32::try_from(v[1]).ok()?,
        })
    }

    /// The host's data frame decoded by the declared layout, or `None` when the frame does not parse as one.
    pub fn decode_data<'a>(&self, frame: &'a [u8]) -> Option<DataFrame<'a>> {
        let d = &self.data;
        let (v, held) = walk(
            &self.layouts,
            &d.layout,
            frame,
            &d.holder,
            &[split(&d.address).1, split(&d.count).1],
        )?;
        Some(DataFrame {
            address: u32::try_from(v[0]).ok()?,
            count: u32::try_from(v[1]).ok()?,
            payload: held.get(self.payload_offset..)?,
        })
    }

    /// The bytes of `image` from `address`, `count` of them: exactly those bytes, or the refusal that names the offset
    /// and the region. This is the one place that serves a slice, and the image is an [`ApprovedImage`] only.
    pub fn serve<'a>(
        &self,
        image: &'a ApprovedImage,
        address: u32,
        count: u32,
    ) -> std::result::Result<&'a [u8], ServeRefusal> {
        let bytes = image.image();
        if count == 0 && self.zero_count == ZeroCount::Refuse {
            return Err(ServeRefusal {
                offset: u64::from(address),
                region: "request",
                message: "the request asks for no bytes".to_string(),
            });
        }
        let (a, n) = (u64::from(address), u64::from(count));
        let len = bytes.len() as u64;
        if a > len || a + n > len {
            let offset = if a >= len { a } else { len };
            return Err(ServeRefusal {
                offset,
                region: "image",
                message: format!(
                    "the request for {count} bytes at {address} is not inside the image of {len} bytes"
                ),
            });
        }
        Ok(&bytes[address as usize..(a + n) as usize])
    }
}

#[derive(Deserialize)]
struct FrameRaw {
    layout: String,
    address: String,
    count: String,
}

#[derive(Deserialize)]
struct Decl {
    key: String,
    models: Vec<String>,
    firmware: Vec<String>,
    sequence: String,
    request_step: String,
    request: FrameRaw,
    data: FrameRaw,
    payload_offset: usize,
    zero_count: String,
}

#[derive(Deserialize)]
struct Named {
    key: String,
}

#[derive(Deserialize)]
struct SeqRaw {
    key: String,
    #[serde(default)]
    steps: Vec<String>,
}

#[derive(Deserialize)]
struct WriteEntry {
    #[serde(default)]
    targets: Option<Vec<String>>,
}

#[derive(Deserialize, Default)]
struct File {
    #[serde(default)]
    request_write: Vec<Decl>,
    #[serde(default)]
    frame_layouts: Vec<LayoutDef>,
    #[serde(default)]
    sequences: Vec<SeqRaw>,
    #[serde(default)]
    write_set: Vec<WriteEntry>,
    #[serde(default)]
    steps: Vec<Named>,
}

/// The request-driven write declarations of a whole protocol, each with the models and firmware it applies to.
#[derive(Debug, Clone, Default)]
pub struct RequestWriteSet {
    items: Vec<(Vec<String>, Vec<String>, RequestWrite)>,
}

impl RequestWriteSet {
    /// Whether the protocol declares nothing.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The declaration of an identity: its model is in the declaration's models and its firmware in its firmware list.
    /// An identity out of scope has none.
    pub fn for_identity(&self, identity: &Identity) -> Option<RequestWrite> {
        self.items
            .iter()
            .find(|(m, f, _)| m.contains(&identity.model) && f.contains(&identity.firmware))
            .map(|(_, _, r)| r.clone())
    }

    /// The keys of the declarations, in declaration order.
    pub fn keys(&self) -> Vec<&str> {
        self.items.iter().map(|(_, _, r)| r.key.as_str()).collect()
    }
}

fn frame_decl(
    key: &str,
    what: &str,
    raw: &FrameRaw,
    layouts: &Layouts,
) -> Result<(FrameDecl, String)> {
    let Some(layout) = layouts.get(&raw.layout) else {
        return Err(spec_err(
            key,
            format!("the {what} names the unknown frame layout {:?}", raw.layout),
        ));
    };
    if layout.kind != "binary" {
        return Err(spec_err(
            key,
            format!("the {what} layout {:?} is not a binary layout", raw.layout),
        ));
    }
    let find = |field: &str, role: &str| {
        holder(layouts, &raw.layout, field).ok_or_else(|| {
            spec_err(
                key,
                format!(
                    "the {what} layout {:?} has no {role} field {field:?} (not in it nor in its payload layouts)",
                    raw.layout
                ),
            )
        })
    };
    let a = find(&raw.address, "address")?;
    let c = find(&raw.count, "count")?;
    if a != c {
        return Err(spec_err(
            key,
            format!(
                "the {what} address field {:?} is in the layout {a:?} and the count field {:?} in {c:?}: they must be in the same layout",
                raw.address, raw.count
            ),
        ));
    }
    if raw.address == raw.count {
        return Err(spec_err(
            key,
            format!("the {what} address and count are the same field"),
        ));
    }
    Ok((
        FrameDecl {
            layout: raw.layout.clone(),
            address: raw.address.clone(),
            count: raw.count.clone(),
            holder: a.clone(),
        },
        a,
    ))
}

/// The request-driven write declarations of a `protocol.json` value, checked (schema 0.3.15). A dictionary without the
/// section yields an empty set.
pub(crate) fn load(v: &Value) -> Result<RequestWriteSet> {
    let f: File = serde_json::from_value(v.clone()).map_err(|e| spec_err("-", e.to_string()))?;
    if f.request_write.is_empty() {
        return Ok(RequestWriteSet::default());
    }
    if crate::link::version_of(v).is_some_and(|x| x < REQUEST_WRITE_SINCE) {
        return Err(spec_err(
            &f.request_write[0].key,
            "request_write needs a schema_version of 0.3.15 or above".to_string(),
        ));
    }
    for l in &f.frame_layouts {
        let Some(c) = &l.checksum else { continue };
        let known = match c.kind.as_str() {
            "sum8" => None,
            "ones16" | "inv_sum8_plus" => Some(true),
            other => {
                return Err(spec_err(
                    &f.request_write[0].key,
                    format!(
                        "the layout {:?} has the unknown checksum kind {other:?}",
                        l.key
                    ),
                ))
            }
        };
        if known.is_some()
            && !crate::link::version_of(v).is_some_and(|x| x >= NEW_CHECKSUM_KINDS_SINCE)
        {
            return Err(spec_err(
                &f.request_write[0].key,
                format!(
                    "the layout {:?} uses the checksum kind {}, which needs a schema_version of 1.2.0 or above",
                    l.key, c.kind
                ),
            ));
        }
    }
    let layouts: Arc<Layouts> = Arc::new(
        f.frame_layouts
            .iter()
            .map(|l| (l.key.clone(), l.clone()))
            .collect(),
    );
    let steps: BTreeSet<&str> = f.steps.iter().map(|s| s.key.as_str()).collect();
    // the models a write rule is aimed at: an entry without targets applies to every model
    let open = f.write_set.iter().any(|w| w.targets.is_none());
    let targeted: BTreeSet<&str> = f
        .write_set
        .iter()
        .flat_map(|w| w.targets.iter().flatten().map(String::as_str))
        .collect();
    let mut seen = BTreeSet::new();
    let mut set = RequestWriteSet::default();
    for d in f.request_write {
        let k = d.key.as_str();
        if !seen.insert(d.key.clone()) {
            return Err(spec_err(k, "listed twice".to_string()));
        }
        if d.models.is_empty() || d.firmware.is_empty() {
            return Err(spec_err(
                k,
                "names no model or no firmware (the scope is a model and a firmware)".to_string(),
            ));
        }
        if let Some(m) = d
            .models
            .iter()
            .find(|m| !open && !targeted.contains(m.as_str()))
        {
            return Err(spec_err(
                k,
                format!("the model {m:?} is not a target of any write_set entry"),
            ));
        }
        let Some(seq) = f.sequences.iter().find(|s| s.key == d.sequence) else {
            return Err(spec_err(
                k,
                format!(
                    "the sequence {:?} is not a sequence of the protocol",
                    d.sequence
                ),
            ));
        };
        if !steps.contains(d.request_step.as_str()) || !seq.steps.contains(&d.request_step) {
            return Err(spec_err(
                k,
                format!(
                    "the request step {:?} is not a step of the sequence {:?}",
                    d.request_step, d.sequence
                ),
            ));
        }
        let zero_count = match d.zero_count.as_str() {
            "end" => ZeroCount::End,
            "refuse" => ZeroCount::Refuse,
            other => {
                return Err(spec_err(
                    k,
                    format!("zero_count {other:?} must be \"end\" or \"refuse\""),
                ))
            }
        };
        let (request, _) = frame_decl(k, "request", &d.request, &layouts)?;
        let (data, held) = frame_decl(k, "data frame", &d.data, &layouts)?;
        let lay = &layouts[&held];
        let header_end = ["address", "count"]
            .iter()
            .filter_map(|role| {
                let name = if *role == "address" {
                    &d.data.address
                } else {
                    &d.data.count
                };
                lay.fields
                    .iter()
                    .find(|f| f.name == split(name).1)
                    .map(|f| f.offset + f.width)
            })
            .max()
            .unwrap_or(0);
        if d.payload_offset < header_end {
            return Err(spec_err(
                k,
                format!(
                    "the payload offset {} lies inside the address and count fields (they end at {header_end})",
                    d.payload_offset
                ),
            ));
        }
        set.items.push((
            d.models,
            d.firmware,
            RequestWrite {
                key: d.key,
                sequence: d.sequence,
                request_step: d.request_step,
                request,
                data,
                payload_offset: d.payload_offset,
                zero_count,
                layouts: Arc::clone(&layouts),
            },
        ));
    }
    Ok(set)
}

/// What a request-driven machine does with one frame of the radio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// Send this served frame (checked by the driver before the gate). When the request cannot be served from the image,
    /// its `frame` is empty: it decodes as no data frame, so the driver check refuses it with `served-bytes-differ`.
    Serve(Served),
    /// The radio asks for no more bytes: the data phase is over.
    End,
    /// The frame is no request of the declaration (a complete answer of the wrong form).
    Unexpected,
}

/// The machine shape of a request-driven write. It is built only from an [`ApprovedImage`], holds no other image or
/// buffer to serve from, follows the radio's requests in the radio's order and size and serves a repeated request again.
pub struct RequestServer {
    decl: RequestWrite,
    image: ApprovedImage,
}

impl RequestServer {
    /// A server of the approved image under the declaration `decl`. There is no constructor that takes raw image bytes:
    ///
    /// ```compile_fail
    /// use rigpack_proto::{RequestServer, RequestWrite};
    /// fn forged(decl: RequestWrite) -> RequestServer {
    ///     RequestServer::new(decl, vec![0u8; 4])
    /// }
    /// ```
    pub fn new(decl: RequestWrite, image: ApprovedImage) -> RequestServer {
        RequestServer { decl, image }
    }

    /// The declaration the server follows.
    pub fn decl(&self) -> &RequestWrite {
        &self.decl
    }

    /// The backup the approved image was approved against: the backup of the run.
    pub fn backup(&self) -> &[u8] {
        self.image.backup()
    }

    /// The approved bytes the server serves from.
    pub fn approved(&self) -> &[u8] {
        self.image.image()
    }

    /// What to do with the radio's `frame`. A request that the image serves becomes [`Reply::Serve`] with the data frame
    /// `build(address, bytes)` makes: the pack's builder lays the served bytes into its frame form.
    pub fn on_request(&self, frame: &[u8], build: impl Fn(u32, &[u8]) -> Vec<u8>) -> Reply {
        let Some(req) = self.decl.decode_request(frame) else {
            return Reply::Unexpected;
        };
        if req.count == 0 && self.decl.zero_count == ZeroCount::End {
            return Reply::End;
        }
        let served = match self.decl.serve(&self.image, req.address, req.count) {
            Ok(bytes) => build(req.address, bytes),
            Err(_) => Vec::new(),
        };
        Reply::Serve(Served {
            request: frame.to_vec(),
            frame: served,
        })
    }
}

/// Emit a served frame and its `Wait` like [`Core::send`], as [`Action::Serve`]: the frame is never a plain
/// [`Action::Send`], so it cannot reach the gate without the driver's check.
pub fn send_served(
    core: &mut Core,
    out: &mut Vec<Action>,
    now: Millis,
    step: &Resolved,
    served: Served,
    at: (Option<u32>, Option<&str>),
) {
    let first = out.len();
    core.send(out, now, step, served.frame.clone(), at);
    if let Some(slot) = out.get_mut(first) {
        *slot = Action::Serve(served);
    }
}
