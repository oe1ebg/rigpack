//! The generic, spec-driven walker (seeded from jayt, generalised): the pack's `fields.json` says where every
//! value of a record lives and what it means; this module turns record bytes into document values by those facts and
//! knows nothing about any one format. Documents are `serde_json::Value`s; a field's `doc_key` is a dotted path into
//! the document.
//!
//! Everything that needs the spec or the pack's extra field types goes through a [`Codec`], a value of two
//! references ([`Spec`] and [`FieldTypes`]). There is no global spec.
//!
//! What it offers:
//!
//! * [`Codec::decode_record`] / [`Codec::decode_fields`]: the fields of a record (sub-records and counted arrays of
//!   records, unions, counted values, masks, bits, flags, integers of 8 to 64 bits in both byte orders, BCD in both
//!   orders, text in four encodings with a padding, bitmaps, enums with a raw-number fallback, `scale` and `bias`,
//!   and the types a pack registers), written into a document by `doc_key`;
//! * run-time record sizes: [`Codec::decode_record_sized`] and [`Codec::encode_record_sized`] handle only the fields
//!   that fit into the size the pack found at run time;
//! * [`Codec::residual_hex`]: the bits of a record that no decoded field covers, as the `unknown_hex` of an entry;
//! * region helpers: the regions of a format and layout in file order, the children of a region, the
//!   undecoded-range listing ([`segment`], [`unknown_entry`], [`undecoded_regions`]) and the grouping of equal
//!   records ([`runs`]);
//! * the stored integers of a field ([`stored_int`], [`put_stored_at`]);
//! * the encoder, the inverse of the decoder for every field type: [`Codec::encode_field`] (one value),
//!   [`Codec::encode_fields`] / [`Codec::encode_record`] (a record from a document by `doc_key`, with [`Missing`]
//!   and [`EncodeOptions`]), [`Codec::apply_residual`] (the `unknown_hex` bits), [`Codec::encode_doc`] (the strict
//!   form), [`Codec::to_raw`], [`text_field_bytes`], [`bitmap_bytes`];
//! * small helpers ([`hex`], [`from_hex`], [`set_path`], [`get_path`]).
//!
//! Rules of the decoder that the formats share:
//!
//! * Text is decoded strictly. Bytes that are not text of the field's encoding (not printable ASCII, not valid
//!   UTF-8 or UTF-16) are kept as `{"hex": ...}` of the whole field, so that nothing is lost.
//! * Fields that share a `doc_key` with a `doc_part` are parts of one string, joined with their `doc_join`.
//! * A counted sub-record without a `doc_key` writes its fields' own keys.
//! * A union value holds the fields of the record its tag selects, plus `unknown_hex` for the bits of the union that
//!   the record does not decode; a tag that selects no record keeps all bytes as `{"unknown_hex": ...}`.

#![allow(clippy::chunks_exact_to_as_chunks)]

use std::collections::BTreeMap;
use std::io::{Read, Write};

use base64::Engine as _;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use rigpack_spec::{
    mask_of, Error, Field, Region, Result, Scale, SelectCase, Spec, UnionDef, ValueSelect,
};

use crate::field_type::FieldTypes;

// ---------------------------------------------------------------------------------------------------- small helpers

/// Lower-case hex of `bytes`.
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// Bytes of a hex string (`None` for odd length or a non-hex digit).
pub fn from_hex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.is_ascii() {
        return None;
    }
    (0..s.len() / 2)
        .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok())
        .collect()
}

/// SHA-256 of `bytes`, lower-case hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// `b64z` of a lossless document: a zlib stream, base64-encoded, for large raw blocks (capability F21). Any valid
/// stream is accepted on import; the encoder here uses the default deflate, whose output may differ between zlib
/// builds, so compare decoded bytes, not text.
pub fn b64z_encode(raw: &[u8]) -> String {
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    // writing to a Vec cannot fail
    let _ = z.write_all(raw);
    let packed = z.finish().unwrap_or_default();
    base64::engine::general_purpose::STANDARD.encode(packed)
}

/// Decode a `b64z` value.
pub fn b64z_decode(text: &str) -> Result<Vec<u8>> {
    let packed = base64::engine::general_purpose::STANDARD
        .decode(text)
        .map_err(|e| Error::Document(format!("b64z: not base64: {e}")))?;
    let mut raw = Vec::new();
    flate2::read::ZlibDecoder::new(packed.as_slice())
        .read_to_end(&mut raw)
        .map_err(|e| Error::Document(format!("b64z: not a zlib stream: {e}")))?;
    Ok(raw)
}

/// Set `value` at the dotted `path` of `doc`, creating the objects on the way. A non-object on the way is replaced.
pub fn set_path(doc: &mut Map<String, Value>, path: &str, value: Value) {
    match path.split_once('.') {
        None => {
            doc.insert(path.to_owned(), value);
        }
        Some((head, rest)) => {
            let child = doc
                .entry(head.to_owned())
                .or_insert_with(|| Value::Object(Map::new()));
            if !child.is_object() {
                *child = Value::Object(Map::new());
            }
            if let Value::Object(m) = child {
                set_path(m, rest, value);
            }
        }
    }
}

/// The value at the dotted `path` of `doc`. A path part that is a number selects an element of a list.
pub fn get_path<'a>(doc: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(doc, |cur, part| match cur {
        Value::Array(a) => a.get(part.parse::<usize>().ok()?),
        _ => cur.get(part),
    })
}

/// The value at the dotted `path` of `doc`, mutable (a numeric part selects an element of a list).
pub fn get_path_mut<'a>(doc: &'a mut Value, path: &str) -> Option<&'a mut Value> {
    path.split('.').try_fold(doc, |cur, part| match cur {
        Value::Array(a) => a.get_mut(part.parse::<usize>().ok()?),
        _ => cur.get_mut(part),
    })
}

/// The value at the dotted `path` of a document, or a document error.
pub fn lookup<'a>(doc: &'a Value, path: &str) -> Result<&'a Value> {
    get_path(doc, path).ok_or_else(|| Error::Document(format!("the document has no key {path}")))
}

// ---------------------------------------------------------------------------------------------------- codec

/// Where a problem is: the absolute offset of the record and the key of the region (for error messages).
#[derive(Debug, Clone, Copy)]
pub struct At<'a> {
    pub offset: usize,
    pub region: &'a str,
}

impl<'a> At<'a> {
    pub fn new(offset: usize, region: &'a str) -> Self {
        At { offset, region }
    }

    fn plus(&self, d: usize) -> At<'a> {
        At {
            offset: self.offset + d,
            region: self.region,
        }
    }

    fn err(&self, message: impl Into<String>) -> Error {
        Error::parse(self.offset, self.region, message)
    }
}

/// The stored integers of the selectors (`value_select`, schema 0.1.16) that lie in another record than the field they
/// select for: key of the selector field -> its stored integer. A pack reads them from the file
/// ([`Codec::read_selectors`]) or from the document ([`Codec::doc_selectors`]) once per file and hands them to the
/// codec with [`Codec::with_selectors`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selectors(BTreeMap<String, i128>);

impl Selectors {
    /// The stored integer of the selector field `key`.
    pub fn get(&self, key: &str) -> Option<i128> {
        self.0.get(key).copied()
    }

    /// Set the stored integer of the selector field `key`.
    pub fn insert(&mut self, key: &str, value: i128) {
        self.0.insert(key.to_owned(), value);
    }
}

/// The spec of a pack together with the field types the pack registers: what every walker function needs.
#[derive(Debug, Clone, Copy)]
pub struct Codec<'a> {
    pub spec: &'a Spec,
    pub types: FieldTypes<'a>,
    /// The selectors of the file in hand that lie in another record than the field they select for (none: a field
    /// whose selector lies in another record cannot be decoded or encoded).
    pub selectors: Option<&'a Selectors>,
}

impl<'a> Codec<'a> {
    pub fn new(spec: &'a Spec, types: FieldTypes<'a>) -> Self {
        Codec {
            spec,
            types,
            selectors: None,
        }
    }

    /// The same codec with the selectors of the file in hand.
    pub fn with_selectors(self, selectors: &'a Selectors) -> Self {
        Codec {
            selectors: Some(selectors),
            ..self
        }
    }
}

// ---------------------------------------------------------------------------------------------------- field kinds

/// The shape of an integer type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IntShape {
    pub signed: bool,
    pub big_endian: bool,
    /// Width in bytes (1 to 8).
    pub width: usize,
}

/// Integer type table by name: `u8`, `s8` and `u`/`s` followed by 16, 24, 32, 40, 48, 56 or 64 and `le` or `be`.
pub fn int_shape(ty: &str) -> Option<IntShape> {
    let signed = match ty.as_bytes().first()? {
        b'u' => false,
        b's' => true,
        _ => return None,
    };
    let rest = &ty[1..];
    if rest == "8" {
        return Some(IntShape {
            signed,
            big_endian: true,
            width: 1,
        });
    }
    let (bits, big_endian) = if let Some(b) = rest.strip_suffix("be") {
        (b, true)
    } else {
        (rest.strip_suffix("le")?, false)
    };
    let bits: usize = bits.parse().ok()?;
    matches!(bits, 16 | 24 | 32 | 40 | 48 | 56 | 64).then_some(IntShape {
        signed,
        big_endian,
        width: bits / 8,
    })
}

/// Is `ty` a type of the codec itself (not one a pack registers)?
pub fn is_builtin_type(ty: &str) -> bool {
    int_shape(ty).is_some()
        || matches!(
            ty,
            "bits"
                | "flag"
                | "bytes"
                | "bitmap"
                | "bcd_le"
                | "bcd_be"
                | "ascii"
                | "utf8"
                | "utf16le"
                | "utf16be"
                | "record"
                | "union"
        )
}

fn int_le(b: &[u8]) -> u64 {
    b.iter().rev().fold(0, |a, &x| (a << 8) | u64::from(x))
}

fn int_be(b: &[u8]) -> u64 {
    b.iter().fold(0, |a, &x| (a << 8) | u64::from(x))
}

fn sign_extend(v: u64, bytes: usize) -> i64 {
    let bits = bytes * 8;
    if bits >= 64 {
        v as i64
    } else if v & (1 << (bits - 1)) != 0 {
        (v | (u64::MAX << bits)) as i64
    } else {
        v as i64
    }
}

fn int_value(n: i128) -> Option<Value> {
    i64::try_from(n)
        .map(Value::from)
        .ok()
        .or_else(|| u64::try_from(n).ok().map(Value::from))
}

/// The stored integer of the document number `v` of a half-step field: twice the number, which must be an integer.
fn half_raw(f: &Field, v: &Value) -> Result<i128> {
    let bad = || Error::Document(format!("{}: the value is not a multiple of 0.5", f.key));
    if !v.is_number() {
        return Err(bad());
    }
    if let Some(n) = value_int(v) {
        return n.checked_mul(2).ok_or_else(bad);
    }
    let twice = v.as_f64().map(|x| x * 2.0).ok_or_else(bad)?;
    if !twice.is_finite() || twice.fract() != 0.0 || twice.abs() > 9.0e15 {
        return Err(bad());
    }
    Ok(twice as i128)
}

fn value_int(v: &Value) -> Option<i128> {
    v.as_i64()
        .map(i128::from)
        .or_else(|| v.as_u64().map(i128::from))
}

/// The padding of a text field as a code unit (a byte for the byte encodings). Default zero.
fn pad_unit(f: &Field) -> Result<u32> {
    let Some(p) = &f.padding else { return Ok(0) };
    let parsed = if let Some(h) = p.strip_prefix("U+") {
        u32::from_str_radix(h, 16)
            .ok()
            .and_then(char::from_u32)
            .map(u32::from)
    } else if let Some(h) = p.strip_prefix("0x") {
        u8::from_str_radix(h, 16).ok().map(u32::from)
    } else {
        None
    };
    let unit = parsed.ok_or_else(|| Error::Spec(format!("{}: bad padding {p}", f.key)))?;
    let limit = if f.ty.starts_with("utf16") {
        0x1_0000
    } else {
        0x80
    };
    // ASCII also takes a pad byte above 0x7F when it is written as 0xNN
    let limit = if f.ty == "ascii" && p.starts_with("0x") {
        0x100
    } else {
        limit
    };
    if unit >= limit {
        return Err(Error::Spec(format!(
            "{}: padding {p} does not fit a unit of {}",
            f.key, f.ty
        )));
    }
    Ok(unit)
}

/// `char_map` of an `ascii` field as (byte, character) pairs.
fn char_map(f: &Field) -> Result<Vec<(u8, char)>> {
    let Some(m) = &f.char_map else {
        return Ok(Vec::new());
    };
    m.iter()
        .map(|(k, v)| {
            let byte = k
                .strip_prefix("0x")
                .and_then(|h| u8::from_str_radix(h, 16).ok());
            let mut it = v.chars();
            match (byte, it.next(), it.next()) {
                (Some(b), Some(c), None) => Ok((b, c)),
                _ => Err(Error::Spec(format!(
                    "{}: bad char_map entry {k}: {v}",
                    f.key
                ))),
            }
        })
        .collect()
}

/// Decoded value of one field, or the raw bytes when the encoding does not apply.
#[derive(Debug, Clone, PartialEq)]
pub enum FieldValue {
    Value(Value),
    /// Hex of bytes that cannot be turned into a document value (BCD with a nibble above 9).
    Raw(String),
}

/// The case of a `value_select` that a selector value picked.
#[derive(Debug, Clone, Copy)]
struct Selected<'a> {
    /// Key of the selector field.
    key: &'a str,
    case: &'a SelectCase,
}

/// A field whose bytes cannot be turned into a document value and are kept raw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawField {
    /// The field key of `fields.json`.
    pub field: String,
    /// Absolute offset of the field.
    pub offset: usize,
    /// The bytes, hex.
    pub hex: String,
}

/// The result of decoding a record whose size was found at run time.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecordDecode {
    pub raw: Vec<RawField>,
    /// Keys of the fields that lie (partly) beyond the run-time size and were therefore not decoded.
    pub skipped: Vec<String>,
}

/// Packed BCD, two decimal digits per byte. `None` when a nibble is above 9 or the value is too large.
fn bcd_value(bytes: &[u8], big_endian: bool) -> Option<i128> {
    let mut v: u128 = 0;
    let digits = |b: &u8| (u128::from(b >> 4), u128::from(b & 0x0F));
    let mut step = |b: &u8| -> Option<()> {
        let (hi, lo) = digits(b);
        if hi > 9 || lo > 9 {
            return None;
        }
        v = v.checked_mul(100)?.checked_add(hi * 10 + lo)?;
        Some(())
    };
    if big_endian {
        bytes.iter().try_for_each(&mut step)?;
    } else {
        bytes.iter().rev().try_for_each(&mut step)?;
    }
    i128::try_from(v).ok()
}

/// The indexes of the set bits of a bitmap. `lsb0`: bit g is bit `g % 8` of byte `g / 8`; `msb0`: bit `7 - g % 8`.
pub fn bitmap_bits(bytes: &[u8], msb0: bool) -> Vec<Value> {
    let mut out = Vec::new();
    for (i, b) in bytes.iter().enumerate() {
        for g in 0..8 {
            let bit = if msb0 { 7 - g } else { g };
            if b & (1 << bit) != 0 {
                out.push(Value::from(i * 8 + g));
            }
        }
    }
    out
}

fn msb0(f: &Field) -> Result<bool> {
    match f.bit_order.as_deref() {
        None | Some("lsb0") => Ok(false),
        Some("msb0") => Ok(true),
        Some(o) => Err(Error::Spec(format!("{}: unsupported bit_order {o}", f.key))),
    }
}

/// How Python's `str()` writes a document value that is joined into a string.
fn plain_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// The stored integer of one element of a field from exactly its bytes `b`: a `flag` or `bits` value (masked and
/// shifted down), or an integer type (masked and shifted down when the field has a mask, else sign extended for the
/// signed types). `None` when `f` is of another type or `b` is too short.
pub fn stored_int(f: &Field, b: &[u8]) -> Result<Option<i128>> {
    let mask = mask_of(f)?;
    if f.ty == "flag" || f.ty == "bits" {
        let Some(&byte) = b.first() else {
            return Ok(None);
        };
        let (m, sh) = mask.map_or((0xFF, 0), |m| (m, m.trailing_zeros()));
        return Ok(Some(i128::from((u64::from(byte) & m) >> sh)));
    }
    let Some(shape) = int_shape(&f.ty) else {
        return Ok(None);
    };
    let Some(b) = b.get(..shape.width) else {
        return Ok(None);
    };
    let mut v = if shape.big_endian {
        int_be(b)
    } else {
        int_le(b)
    };
    if let Some(m) = mask {
        v = (v & m) >> m.trailing_zeros();
        return Ok(Some(i128::from(v)));
    }
    Ok(Some(if shape.signed {
        i128::from(sign_extend(v, shape.width))
    } else {
        i128::from(v)
    }))
}

/// Store a stored integer into the element of field `f` that starts at the absolute offset `off` of `buf`: the exact
/// inverse of [`stored_int`]. A masked value clears the mask bits, ORs in `value << shift` and leaves every other
/// bit of the word alone; a value that does not fit the mask or the width is refused.
pub fn put_stored_at(f: &Field, buf: &mut [u8], off: usize, value: i128) -> Result<()> {
    let bad = |what: &str| Error::Document(format!("{}: the value {what}", f.key));
    let short = || {
        Error::parse(
            off,
            f.record.clone(),
            format!("{}: the data ends before the field", f.key),
        )
    };
    let mask = mask_of(f)?;
    if f.ty == "flag" || f.ty == "bits" {
        let m = mask.ok_or_else(|| Error::Spec(format!("{}: no mask", f.key)))?;
        let sh = m.trailing_zeros();
        if m > 0xFF || value < 0 || ((value as u128) << sh) & !u128::from(m) != 0 {
            return Err(bad("does not fit the mask"));
        }
        let b = buf.get_mut(off).ok_or_else(short)?;
        *b = (*b & !(m as u8)) | ((value as u8) << sh);
        return Ok(());
    }
    let shape = int_shape(&f.ty).ok_or_else(|| bad("cannot be stored as an integer"))?;
    let dst = buf.get_mut(off..off + shape.width).ok_or_else(short)?;
    let word = if let Some(m) = mask {
        let sh = m.trailing_zeros();
        if value < 0 || ((value as u128) << sh) & !u128::from(m) != 0 {
            return Err(bad("does not fit the mask"));
        }
        let old = if shape.big_endian {
            int_be(dst)
        } else {
            int_le(dst)
        };
        (old & !m) | ((value as u64) << sh)
    } else {
        let bits = shape.width * 8;
        let fits = if shape.signed {
            let half = 1i128 << (bits - 1);
            (-half..half).contains(&value)
        } else {
            (0..(1i128 << bits)).contains(&value)
        };
        if !fits {
            return Err(bad(&format!("is out of range for {}", f.ty)));
        }
        value as u64
    };
    let bytes = word.to_le_bytes();
    for (i, d) in dst.iter_mut().enumerate() {
        *d = if shape.big_endian {
            bytes[shape.width - 1 - i]
        } else {
            bytes[i]
        };
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------------- decoding

impl Codec<'_> {
    fn scaled(&self, f: &Field, raw: i128, at: At) -> Result<i128> {
        let scale = match f.scale {
            None => 1,
            Some(Scale::Int(n)) => n,
            Some(Scale::Half) => {
                return Err(at.err(format!("{}: a half step is not an integer", f.key)))
            }
        };
        raw.checked_mul(i128::from(scale))
            .and_then(|n| n.checked_add(i128::from(f.bias.unwrap_or(0))))
            .ok_or_else(|| at.err(format!("{}: the scaled value overflows", f.key)))
    }

    /// A stored number as document value: the enum name if the field has an enum and the table has the value, else
    /// the number times the field's `scale` plus its `bias`.
    pub(crate) fn number_doc(&self, f: &Field, raw: i128, at: At) -> Result<Value> {
        self.number_doc_with(f, f.enum_key.as_deref(), raw, at)
    }

    /// [`Codec::number_doc`] with the enum of a selected case in place of the field's own.
    fn number_doc_with(
        &self,
        f: &Field,
        enum_key: Option<&str>,
        raw: i128,
        at: At,
    ) -> Result<Value> {
        if let Some(key) = enum_key {
            if self.spec.enumeration(key).is_none() {
                return Err(Error::Spec(format!("{}: unknown enum {key}", f.key)));
            }
            if let Some(n) = i64::try_from(raw)
                .ok()
                .and_then(|c| self.spec.enum_name(key, c))
            {
                return Ok(Value::String(n.to_owned()));
            }
        }
        if raw == 0 && f.value_select.is_none() {
            if let Some(z) = &f.zero_value {
                return Ok(Value::String(z.clone()));
            }
        }
        if f.scale == Some(Scale::Half) {
            // the half step: an integer when raw is even, else a number ending in .5
            if raw % 2 == 0 {
                return int_value(raw / 2)
                    .ok_or_else(|| at.err(format!("{}: the value is out of range", f.key)));
            }
            return serde_json::Number::from_f64(raw as f64 / 2.0)
                .map(Value::Number)
                .ok_or_else(|| at.err(format!("{}: the value is out of range", f.key)));
        }
        let n = self.scaled(f, raw, at)?;
        int_value(n).ok_or_else(|| at.err(format!("{}: the value is out of range", f.key)))
    }

    /// Text field, decoded strictly; bytes that are not text of the encoding stay `{"hex": ...}`.
    fn decode_text(&self, f: &Field, bytes: &[u8], at: At) -> Result<Value> {
        let hex_form = || serde_json::json!({ "hex": hex(bytes) });
        let pad = pad_unit(f)?;
        let text = match f.ty.as_str() {
            "ascii" => {
                let map = char_map(f)?;
                let end = bytes
                    .iter()
                    .rposition(|&c| u32::from(c) != pad)
                    .map_or(0, |p| p + 1);
                let mut s = String::with_capacity(end);
                for &c in &bytes[..end] {
                    if let Some((_, ch)) = map.iter().find(|(b, _)| *b == c) {
                        s.push(*ch);
                    } else if (32..127).contains(&c) {
                        s.push(c as char);
                    } else {
                        return Ok(hex_form());
                    }
                }
                s
            }
            "utf8" => {
                let end = bytes
                    .iter()
                    .rposition(|&c| u32::from(c) != pad)
                    .map_or(0, |p| p + 1);
                match std::str::from_utf8(&bytes[..end]) {
                    Ok(s) => s.to_owned(),
                    Err(_) => return Ok(hex_form()),
                }
            }
            _ => {
                if !bytes.len().is_multiple_of(2) {
                    return Err(at.err(format!("{}: odd byte count for UTF-16", f.key)));
                }
                let mut units: Vec<u16> = bytes
                    .chunks(2)
                    .map(|c| {
                        if f.ty == "utf16be" {
                            u16::from_be_bytes([c[0], c[1]])
                        } else {
                            u16::from_le_bytes([c[0], c[1]])
                        }
                    })
                    .collect();
                while units.last().is_some_and(|&u| u32::from(u) == pad) {
                    units.pop();
                }
                match String::from_utf16(&units) {
                    Ok(s) => s,
                    Err(_) => return Ok(hex_form()),
                }
            }
        };
        if f.empty_text.as_deref() == Some(text.as_str()) {
            return Ok(Value::Null);
        }
        Ok(Value::String(text))
    }

    /// Decode one element of a field from exactly its bytes `b`, through the case that the selector of the field
    /// picked (`case`).
    fn decode_one_sel(
        &self,
        f: &Field,
        b: &[u8],
        at: At,
        case: Option<&SelectCase>,
    ) -> Result<FieldValue> {
        let ty = f.ty.as_str();
        match ty {
            "bcd_le" | "bcd_be" => Ok(match bcd_value(b, ty == "bcd_be") {
                Some(v) => FieldValue::Value(self.number_doc(f, v, at)?),
                None => FieldValue::Raw(hex(b)),
            }),
            "ascii" | "utf8" | "utf16le" | "utf16be" => {
                self.decode_text(f, b, at).map(FieldValue::Value)
            }
            "bitmap" => Ok(FieldValue::Value(Value::Array(bitmap_bits(b, msb0(f)?)))),
            "bytes" => Ok(FieldValue::Value(Value::String(hex(b)))),
            "record" | "union" => Err(Error::Spec(format!(
                "{}: a {ty} field is decoded by decode_fields",
                f.key
            ))),
            _ if ty == "flag" || ty == "bits" || int_shape(ty).is_some() => {
                let raw = stored_int(f, b)?.ok_or_else(|| {
                    at.err(if b.is_empty() {
                        "empty field".to_owned()
                    } else {
                        format!("{}: field shorter than its type", f.key)
                    })
                })?;
                Ok(FieldValue::Value(if ty == "flag" {
                    Value::Bool(raw != 0)
                } else if let Some(c) = case {
                    let shifted = raw + i128::from(c.offset.unwrap_or(0));
                    self.number_doc_with(f, c.enum_key.as_deref(), shifted, at)?
                } else {
                    self.number_doc(f, raw, at)?
                }))
            }
            other => {
                let t = self
                    .types
                    .get(other)
                    .ok_or_else(|| Error::Spec(format!("{}: unsupported type {other}", f.key)))?;
                match t.decode(f, b) {
                    Ok(v) => Ok(FieldValue::Value(v)),
                    Err(Error::FieldType(m)) => Err(at.err(format!("{}: {m}", f.key))),
                    Err(e) => Err(e),
                }
            }
        }
    }

    /// Decode field `f` from the record bytes `rec` (`rec[f.offset..]` holds the field). A counted field (`count`)
    /// gives an array of its elements.
    pub fn decode_field(&self, f: &Field, rec: &[u8], at: At) -> Result<FieldValue> {
        // a masked field (schema 0.1.13) is unmasked with the seed stored in the same record
        let unmasked = crate::mask::unmasked_record(self.spec, f, rec);
        let rec = unmasked.as_deref().unwrap_or(rec);
        let r = self.decode_field_inner(f, rec, at);
        if !f.secret {
            return r;
        }
        // a secret never appears in an error or in the raw bytes of a field (SPEC R20)
        match r {
            Ok(FieldValue::Raw(_)) => Ok(FieldValue::Raw(String::new())),
            Err(_) => Err(at.plus(f.offset).err(format!(
                "{}: the secret value cannot be decoded (value not shown)",
                f.key
            ))),
            ok => ok,
        }
    }

    /// The document value `v` in the form in which field `f` gives it back after a build and a parse (a text loses
    /// its trailing padding). `v` itself when the field cannot hold it. Only for a field that is not counted, secret
    /// or selected; a mask does not change the value and is not applied.
    pub(crate) fn as_built(&self, f: &Field, v: &Value) -> Value {
        let mut rec = vec![0; f.offset + f.size];
        let decoded = self
            .encode_field(f, v, &mut rec, 0)
            .and_then(|()| self.decode_field_inner(f, &rec, At::new(0, &f.key)));
        match decoded {
            Ok(FieldValue::Value(built)) => built,
            _ => v.clone(),
        }
    }

    /// The number of live elements of a counted field whose count is stored in another field (`count_from`).
    /// `None` for a field without one. A stored count above the capacity is a parse error.
    fn live_count(&self, f: &Field, rec: &[u8], at: At) -> Result<Option<usize>> {
        let Some(c) = &f.count_from else {
            return Ok(None);
        };
        let cf = self
            .spec
            .field(c)
            .ok_or_else(|| Error::Spec(format!("{}: unknown count field {c}", f.key)))?;
        let cap = f.count.unwrap_or(1);
        let at = at.plus(cf.offset);
        let n = rec
            .get(cf.offset..)
            .map(|b| stored_int(cf, b))
            .transpose()?
            .flatten()
            .ok_or_else(|| at.err(format!("{}: record ends before the count field", f.key)))?;
        usize::try_from(n)
            .ok()
            .filter(|n| *n <= cap)
            .map(Some)
            .ok_or_else(|| {
                at.err(format!(
                    "{}: the count field {c} says {n}, the field holds at most {cap}",
                    f.key
                ))
            })
    }

    fn decode_field_inner(&self, f: &Field, rec: &[u8], at: At) -> Result<FieldValue> {
        let end = f.offset + f.size;
        let bytes = rec.get(f.offset..end).ok_or_else(|| {
            at.plus(f.offset)
                .err(format!("{}: record ends before the field", f.key))
        })?;
        let case = match &f.value_select {
            Some(vs) => Some(self.selected_case(f, vs, rec, at)?),
            None => None,
        };
        match f.count {
            Some(n) if n >= 1 && f.ty != "bitmap" && f.ty != "bytes" => {
                let each = f.size / n;
                let live = self.live_count(f, rec, at)?.unwrap_or(n);
                let mut items = Vec::with_capacity(live);
                for i in 0..live {
                    match self.decode_one_sel(
                        f,
                        &bytes[i * each..(i + 1) * each],
                        at.plus(f.offset + i * each),
                        case,
                    )? {
                        FieldValue::Value(v) => items.push(v),
                        FieldValue::Raw(_) => return Ok(FieldValue::Raw(hex(bytes))),
                    }
                }
                Ok(FieldValue::Value(Value::Array(items)))
            }
            _ => self.decode_one_sel(f, bytes, at.plus(f.offset), case),
        }
    }

    /// The stored integer of the selector of `f`: read from the record bytes `rec` when the selector lies in the same
    /// record, else taken from the selectors of the file.
    fn selector_in(&self, f: &Field, vs: &ValueSelect, rec: &[u8], at: At) -> Result<i128> {
        let sel = self
            .spec
            .field(&vs.selector)
            .ok_or_else(|| Error::Spec(format!("{}: unknown selector {}", f.key, vs.selector)))?;
        let here = at.plus(f.offset);
        if sel.record == f.record {
            return rec
                .get(sel.offset..)
                .map(|b| stored_int(sel, b))
                .transpose()?
                .flatten()
                .ok_or_else(|| {
                    here.err(format!(
                        "{}: record ends before the selector {}",
                        f.key, sel.key
                    ))
                });
        }
        self.selectors.and_then(|s| s.get(&sel.key)).ok_or_else(|| {
            here.err(format!(
                "{}: the selector {} lies in another record and the file's selectors are not known",
                f.key, sel.key
            ))
        })
    }

    /// The case that the selector of the field `f` (stored integer from `rec` or the file's selectors) picks.
    fn selected_case<'s>(
        &self,
        f: &Field,
        vs: &'s ValueSelect,
        rec: &[u8],
        at: At,
    ) -> Result<&'s SelectCase> {
        let value = self.selector_in(f, vs, rec, at)?;
        vs.case(value).ok_or_else(|| {
            at.plus(f.offset).err(format!(
                "{}: the selector {} holds {value}, which no case of its value_select names",
                f.key, vs.selector
            ))
        })
    }

    /// The residual mask of the record `record` for `size` bytes: the static mask, cut or extended with 0xFF (bytes
    /// beyond the spec's record are all undecoded).
    pub fn residual_mask_sized(&self, record: &str, size: usize) -> Result<Vec<u8>> {
        let mut m = self
            .spec
            .residual_mask(record)
            .ok_or_else(|| Error::Spec(format!("unknown record {record}")))?
            .to_vec();
        m.resize(size, 0xFF);
        Ok(m)
    }

    fn decode_union(
        &self,
        f: &Field,
        u: &UnionDef,
        rec: &[u8],
        at: At,
        raw: &mut Vec<RawField>,
    ) -> Result<Value> {
        let bytes = rec.get(f.offset..f.offset + f.size).ok_or_else(|| {
            at.plus(f.offset)
                .err(format!("{}: record ends before the union", f.key))
        })?;
        let tag_field = self
            .spec
            .field(&u.tag)
            .ok_or_else(|| Error::Spec(format!("{}: unknown tag field {}", f.key, u.tag)))?;
        let tag = rec
            .get(tag_field.offset..)
            .map(|b| stored_int(tag_field, b))
            .transpose()?
            .flatten()
            .ok_or_else(|| {
                at.plus(f.offset)
                    .err(format!("{}: record ends before the tag", f.key))
            })?;
        let Some(case) = u.cases.iter().find(|c| i128::from(c.tag) == tag) else {
            return Ok(serde_json::json!({ "unknown_hex": hex(bytes) }));
        };
        let rsize = self
            .spec
            .record(&case.record)
            .ok_or_else(|| Error::Spec(format!("{}: unknown record {}", f.key, case.record)))?
            .size;
        let mut m = Map::new();
        raw.extend(self.decode_record_into(
            &case.record,
            &bytes[..rsize],
            at.plus(f.offset),
            &mut m,
        )?);
        let mask = self.residual_mask_sized(&case.record, f.size)?;
        let res: Vec<u8> = mask.iter().zip(bytes).map(|(m, b)| m & b).collect();
        if res.iter().any(|&b| b != 0) {
            m.insert("unknown_hex".into(), Value::String(hex(&res)));
        }
        Ok(Value::Object(m))
    }

    /// Decode `fields` of a record (bytes `rec`, found at `at`) into `out` by `doc_key`; sub-record fields recurse (a
    /// counted sub-record field with a `doc_key` becomes an array of objects; without a `doc_key` its fields write
    /// their own keys). Returns the fields that had to stay raw.
    pub fn decode_fields(
        &self,
        fields: &[&Field],
        rec: &[u8],
        at: At,
        out: &mut Map<String, Value>,
    ) -> Result<Vec<RawField>> {
        let mut raw = Vec::new();
        self.decode_fields_in(fields, rec, at, out, &mut raw, None)?;
        Ok(raw)
    }

    /// The worker of [`Codec::decode_fields`]. With `skipped`, a field that does not fit into `rec` is listed there
    /// instead of being an error (run-time record size).
    fn decode_fields_in(
        &self,
        fields: &[&Field],
        rec: &[u8],
        at: At,
        out: &mut Map<String, Value>,
        raw: &mut Vec<RawField>,
        mut skipped: Option<&mut Vec<String>>,
    ) -> Result<()> {
        // parts of one string: (doc_key, doc_join) -> position -> text
        type Parts<'k> = BTreeMap<(&'k str, &'k str), BTreeMap<usize, String>>;
        let mut parts: Parts = BTreeMap::new();
        for f in fields {
            if let Some(s) = skipped.as_deref_mut() {
                if f.offset + f.size > rec.len() {
                    s.push(f.key.clone());
                    continue;
                }
            }
            if f.ty == "record" {
                // a record field without element is opaque: its bytes are undecoded bytes
                let Some(el) = f.element.as_deref() else {
                    continue;
                };
                let size = self
                    .spec
                    .record(el)
                    .ok_or_else(|| Error::Spec(format!("{}: unknown record {el}", f.key)))?
                    .size;
                let n = f.count.unwrap_or(1);
                let n = self.live_count(f, rec, at)?.unwrap_or(n);
                let mut items = Vec::new();
                for i in 0..n {
                    let off = f.offset + i * size;
                    let sub = rec.get(off..off + size).ok_or_else(|| {
                        at.plus(off)
                            .err(format!("{}: record ends before the element", f.key))
                    })?;
                    let mut m = Map::new();
                    let target = if f.doc_key.is_some() {
                        &mut m
                    } else {
                        &mut *out
                    };
                    raw.extend(self.decode_record_into(el, sub, at.plus(off), target)?);
                    if f.doc_key.is_some() {
                        items.push(Value::Object(m));
                    }
                }
                if let Some(k) = &f.doc_key {
                    let v = if f.count.is_some() {
                        Value::Array(items)
                    } else {
                        items.pop().unwrap_or(Value::Null)
                    };
                    set_path(out, k, v);
                    self.decode_tail(f, k, rec, size, n, out);
                }
            } else if f.ty == "union" {
                if let (Some(k), Some(u)) = (&f.doc_key, &f.union) {
                    let v = self.decode_union(f, u, rec, at, raw)?;
                    set_path(out, k, v);
                }
            } else if let Some(k) = &f.doc_key {
                match (self.decode_field(f, rec, at)?, f.doc_part) {
                    (FieldValue::Value(v), Some(part)) => {
                        let join = f.doc_join.as_deref().unwrap_or_default();
                        parts
                            .entry((k, join))
                            .or_default()
                            .insert(part, plain_text(&v));
                    }
                    (FieldValue::Raw(h), Some(part)) => {
                        let join = f.doc_join.as_deref().unwrap_or_default();
                        parts.entry((k, join)).or_default().insert(part, h);
                    }
                    (FieldValue::Value(v), None) => {
                        set_path(out, k, v);
                        if let (Some(cap), Some(_)) = (f.count, &f.count_from) {
                            let live = self.live_count(f, rec, at)?.unwrap_or(cap);
                            self.decode_tail(f, k, rec, f.size / cap, live, out);
                        }
                    }
                    (FieldValue::Raw(h), None) => raw.push(RawField {
                        field: f.key.clone(),
                        offset: at.offset + f.offset,
                        hex: h,
                    }),
                }
            }
        }
        for ((key, join), ps) in parts {
            let text = ps.values().cloned().collect::<Vec<_>>().join(join);
            set_path(out, key, Value::String(text));
        }
        Ok(())
    }

    /// The bytes after the live elements of a `count_from` field, when they are not zero: the document keeps them in
    /// `<doc_key>_tail_hex` so that a stale tail survives a round trip.
    fn decode_tail(
        &self,
        f: &Field,
        key: &str,
        rec: &[u8],
        each: usize,
        live: usize,
        out: &mut Map<String, Value>,
    ) {
        if f.count_from.is_none() {
            return;
        }
        let tail = rec
            .get(f.offset + live * each..f.offset + f.count.unwrap_or(1) * each)
            .unwrap_or_default();
        if tail.iter().any(|&b| b != 0) {
            set_path(out, &format!("{key}_tail_hex"), Value::String(hex(tail)));
        }
    }

    fn decode_record_into(
        &self,
        record: &str,
        buf: &[u8],
        at: At,
        out: &mut Map<String, Value>,
    ) -> Result<Vec<RawField>> {
        self.decode_fields(&self.spec.record_fields(record), buf, at, out)
    }

    /// Decode the record `record` from `buf` (at least the record's size) into `out`.
    pub fn decode_record(
        &self,
        record: &str,
        buf: &[u8],
        at: At,
        out: &mut Map<String, Value>,
    ) -> Result<Vec<RawField>> {
        let size = self
            .spec
            .record(record)
            .ok_or_else(|| Error::Spec(format!("unknown record {record}")))?
            .size;
        if buf.len() < size {
            return Err(at.err(format!("{record}: {} bytes, {size} needed", buf.len())));
        }
        self.decode_record_into(record, &buf[..size], at, out)
    }

    /// Decode a record whose size the pack found at run time (`size`, which may differ from the spec's): only the
    /// fields that lie completely inside `size` bytes are decoded; the others are listed in
    /// [`RecordDecode::skipped`]. `buf` must hold `size` bytes.
    pub fn decode_record_sized(
        &self,
        record: &str,
        buf: &[u8],
        size: usize,
        at: At,
        out: &mut Map<String, Value>,
    ) -> Result<RecordDecode> {
        if self.spec.record(record).is_none() {
            return Err(Error::Spec(format!("unknown record {record}")));
        }
        let rec = buf
            .get(..size)
            .ok_or_else(|| at.err(format!("{record}: {} bytes, {size} needed", buf.len())))?;
        let mut d = RecordDecode::default();
        self.decode_fields_in(
            &self.spec.record_fields(record),
            rec,
            at,
            out,
            &mut d.raw,
            Some(&mut d.skipped),
        )?;
        Ok(d)
    }

    /// Decode record `record` found at `base` of `buf` into `out`; fields that stay raw are left out. The
    /// document-only form of [`Codec::decode_record`] for records inside a larger buffer.
    pub fn decode_doc(
        &self,
        record: &str,
        buf: &[u8],
        base: usize,
        out: &mut Map<String, Value>,
    ) -> Result<()> {
        let rec = buf.get(base..).unwrap_or_default();
        self.decode_record(record, rec, At::new(base, record), out)
            .map(|_| ())
    }

    /// The document value of field `f` of the record at `base` of `buf`; bytes that stay raw give their hex.
    pub fn field_doc(&self, f: &Field, buf: &[u8], base: usize) -> Result<Value> {
        let rec = buf.get(base..).unwrap_or_default();
        Ok(match self.decode_field(f, rec, At::new(base, &f.record))? {
            FieldValue::Value(v) => v,
            FieldValue::Raw(h) => Value::String(h),
        })
    }

    /// The bits of `buf` that no decoded field of `record` covers, as hex; `None` when all of them are 0.
    pub fn residual_hex(&self, record: &str, buf: &[u8]) -> Result<Option<String>> {
        let masked = self.residual(record, buf)?;
        Ok(masked.iter().any(|&b| b != 0).then(|| hex(&masked)))
    }

    /// The bits of `buf` that no decoded field of `record` covers (the bytes [`Codec::residual_hex`] writes as hex).
    pub fn residual(&self, record: &str, buf: &[u8]) -> Result<Vec<u8>> {
        let mask = self
            .spec
            .residual_mask(record)
            .ok_or_else(|| Error::Spec(format!("unknown record {record}")))?;
        Ok(mask.iter().zip(buf).map(|(m, b)| m & b).collect())
    }
}

// ---------------------------------------------------------------------------------------------------- encoding

/// Bytes of a fixed text field from a document string (the inverse of the text decoder): `{"hex": ...}` gives the
/// field's bytes as they are; text is encoded as the type says (ASCII with the field's `char_map`, UTF-8, UTF-16)
/// and filled up to `size` with the padding of the field (else zero). Text longer than the field is refused, never
/// cut.
pub fn text_field_bytes(f: &Field, v: &Value, size: usize) -> Result<Vec<u8>> {
    if let Some(h) = v.get("hex").and_then(Value::as_str) {
        let b = from_hex(h)
            .ok_or_else(|| Error::Document(format!("{}: {{\"hex\"}} is not hex", f.key)))?;
        if b.len() != size {
            return Err(Error::Document(format!(
                "{}: {{\"hex\"}} has {} bytes, the field {size}",
                f.key,
                b.len()
            )));
        }
        return Ok(b);
    }
    let text = match (v, &f.empty_text) {
        (Value::Null, Some(e)) => e.as_str(),
        _ => v
            .as_str()
            .ok_or_else(|| Error::Document(format!("{}: expected text", f.key)))?,
    };
    let pad = pad_unit(f)?;
    let too_long = |n: usize, unit: &str| {
        Error::Document(format!(
            "{}: the text is longer than the field ({n} {unit})",
            f.key
        ))
    };
    match f.ty.as_str() {
        "ascii" => {
            let map = char_map(f)?;
            let mut b = Vec::with_capacity(size);
            for c in text.chars() {
                if let Some((byte, _)) = map.iter().find(|(_, ch)| *ch == c) {
                    b.push(*byte);
                } else if (' '..='~').contains(&c) {
                    b.push(c as u8);
                } else {
                    return Err(Error::Document(format!(
                        "{}: the text has a character that is not printable ASCII (use {{\"hex\"}})",
                        f.key
                    )));
                }
            }
            if b.len() > size {
                return Err(too_long(size, "bytes"));
            }
            b.resize(size, pad as u8);
            Ok(b)
        }
        "utf8" => {
            let mut b = text.as_bytes().to_vec();
            if b.len() > size {
                return Err(too_long(size, "bytes"));
            }
            b.resize(size, pad as u8);
            Ok(b)
        }
        ty @ ("utf16be" | "utf16le") => {
            let units_max = size / 2;
            let mut units: Vec<u16> = text.encode_utf16().collect();
            if units.len() > units_max {
                return Err(too_long(units_max, "characters"));
            }
            units.resize(units_max, pad as u16);
            let mut b = Vec::with_capacity(size);
            for u in units {
                b.extend(if ty == "utf16be" {
                    u.to_be_bytes()
                } else {
                    u.to_le_bytes()
                });
            }
            b.resize(size, 0);
            Ok(b)
        }
        other => Err(Error::Spec(format!(
            "{}: {other} is not a text type",
            f.key
        ))),
    }
}

/// The bytes of a `bitmap` value (a list of bit indexes) of `size` bytes, in the bit order of the field.
pub fn bitmap_bytes(f: &Field, v: &Value, size: usize) -> Result<Vec<u8>> {
    let msb = msb0(f)?;
    let list = v
        .as_array()
        .ok_or_else(|| Error::Document(format!("{}: expected a list of bit numbers", f.key)))?;
    let mut b = vec![0u8; size];
    for x in list {
        let n = x
            .as_u64()
            .ok_or_else(|| Error::Document(format!("{}: an entry is not a bit number", f.key)))?
            as usize;
        let byte = b.get_mut(n / 8).ok_or_else(|| {
            Error::Document(format!(
                "{}: a bit number is outside the {} bits of the field",
                f.key,
                size * 8
            ))
        })?;
        let bit = if msb { 7 - n % 8 } else { n % 8 };
        *byte |= 1 << bit;
    }
    Ok(b)
}

/// What an encoder does with a field whose `doc_key` the document lacks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    /// A document error naming the key (a document must be complete unless a base supplies the bytes).
    Error,
    /// The bytes already in the buffer stay (a template or earlier content is the base).
    Keep,
}

/// Options of the document encoder ([`Codec::encode_fields`]).
#[derive(Debug, Clone, Copy)]
pub struct EncodeOptions {
    pub missing: Missing,
    /// Encode only fields of kind `decoded` (the rule of [`Codec::encode_doc`]); else every field that has a
    /// `doc_key`, so the fields of kind `zero` that the document still carries (reserved bitmaps) are written, too.
    pub decoded_only: bool,
}

impl EncodeOptions {
    /// Every key must be present; every field with a `doc_key` is written.
    pub const STRICT: EncodeOptions = EncodeOptions {
        missing: Missing::Error,
        decoded_only: false,
    };
    /// Keys the document lacks keep the bytes of the buffer.
    pub const KEEP: EncodeOptions = EncodeOptions {
        missing: Missing::Keep,
        decoded_only: false,
    };
}

fn missing_key(f: &Field, key: &str, opts: EncodeOptions) -> Result<()> {
    match opts.missing {
        Missing::Error => Err(Error::Document(format!(
            "the document has no key {key} (field {})",
            f.key
        ))),
        Missing::Keep => Ok(()),
    }
}

/// An error of a document value, located at the document key `key` (the key path of the error grows outward).
fn in_key(e: Error, key: &str) -> Error {
    match e {
        Error::Document(m) => Error::Document(format!("{key}: {m}")),
        e => e,
    }
}

/// An error of a document value, located in entry `i` of the list at `key`.
fn in_entry(e: Error, key: &str, i: usize) -> Error {
    match e {
        Error::Document(m) => Error::Document(format!("{key}[{i}].{m}")),
        e => e,
    }
}

fn short(f: &Field, off: usize) -> Error {
    Error::parse(
        off,
        f.record.clone(),
        format!("{}: the data ends before the field", f.key),
    )
}

/// OR/AND the residual bits: put the bits of `unknown` (hex; `None` = all zero) into the bits of `buf` that `mask`
/// marks and clear those bits first. Bits of `unknown` outside the mask are a document error.
fn apply_mask(label: &str, mask: &[u8], buf: &mut [u8], unknown: Option<&str>) -> Result<()> {
    let bits = match unknown {
        None => vec![0u8; mask.len()],
        Some(h) => from_hex(h)
            .filter(|b| b.len() == mask.len())
            .ok_or_else(|| {
                Error::Document(format!(
                    "unknown_hex of {label} must be {} bytes of hex",
                    mask.len()
                ))
            })?,
    };
    for (i, (b, (m, u))) in buf.iter_mut().zip(mask.iter().zip(&bits)).enumerate() {
        if u & !m != 0 {
            return Err(Error::Document(format!(
                "unknown_hex of {label}: byte {i} has bits that a named field owns"
            )));
        }
        *b = (*b & !m) | u;
    }
    Ok(())
}

impl<'a> Codec<'a> {
    /// The stored integer of a document value (enum name, flag, scale, bias): the inverse of the number rule of the
    /// decoder.
    pub fn to_raw(&self, f: &Field, v: &Value) -> Result<i128> {
        self.raw_with_enum(f, f.enum_key.as_deref(), v)
    }

    /// [`Codec::to_raw`] with the enum of a selected case in place of the field's own.
    fn raw_with_enum(&self, f: &Field, enum_key: Option<&str>, v: &Value) -> Result<i128> {
        if let (Some(e), Value::String(name)) = (enum_key, v) {
            return self
                .spec
                .enum_code(e, name)
                .map(i128::from)
                .ok_or_else(|| Error::Document(format!("{}: the name is not in enum {e}", f.key)));
        }
        if f.ty == "flag" {
            return Ok(i128::from(match v {
                Value::Bool(b) => *b,
                Value::Null => false,
                Value::Number(n) => n.as_f64() != Some(0.0),
                Value::String(s) => !s.is_empty(),
                _ => true,
            }));
        }
        if f.scale == Some(Scale::Half) {
            return half_raw(f, v);
        }
        if let Some(z) = &f.zero_value {
            if v.as_str() == Some(z.as_str()) {
                return Ok(0);
            }
            let raw = self.scaled_raw(f, v)?;
            if raw == 0 {
                return Err(Error::Document(format!(
                    "{}: the value 0 is the special value {z:?}",
                    f.key
                )));
            }
            return Ok(raw);
        }
        self.scaled_raw(f, v)
    }

    /// The stored integer of a number: `(n - bias) / scale`, which must be exact.
    fn scaled_raw(&self, f: &Field, v: &Value) -> Result<i128> {
        let n = value_int(v)
            .ok_or_else(|| Error::Document(format!("{}: expected an integer", f.key)))?;
        let scale = match f.scale {
            Some(Scale::Int(n)) => i128::from(n),
            _ => 1,
        };
        let n = n - i128::from(f.bias.unwrap_or(0));
        if scale != 0 && n % scale != 0 {
            return Err(Error::Document(format!(
                "{}: the value is not a multiple of {scale} above {}",
                f.key,
                f.bias.unwrap_or(0)
            )));
        }
        Ok(if scale == 0 { n } else { n / scale })
    }

    /// An error of a field with a special scale form, located at `off` in the region of its record.
    fn located(&self, f: &Field, off: usize, e: Error) -> Error {
        match e {
            Error::Document(m) if f.zero_value.is_some() || f.scale == Some(Scale::Half) => {
                let region = self
                    .spec
                    .regions
                    .iter()
                    .find(|r| r.record.as_deref() == Some(f.record.as_str()))
                    .map_or(f.record.as_str(), |r| r.key.as_str());
                Error::parse(off, region, m)
            }
            e => e,
        }
    }

    /// The bytes of a BCD value: `(n - bias) / scale` in decimal digits, two per byte.
    fn bcd_bytes(&self, f: &Field, v: &Value, size: usize) -> Result<Vec<u8>> {
        let raw = self.to_raw(f, v)?;
        let mut n = u128::try_from(raw)
            .map_err(|_| Error::Document(format!("{}: the value is negative", f.key)))?;
        let mut b = vec![0u8; size];
        // least significant byte first, then turned for big endian
        for x in b.iter_mut() {
            let lo = (n % 10) as u8;
            n /= 10;
            let hi = (n % 10) as u8;
            n /= 10;
            *x = (hi << 4) | lo;
        }
        if n != 0 {
            return Err(Error::Document(format!(
                "{}: the value has more digits than {size} bytes of BCD hold",
                f.key
            )));
        }
        if f.ty == "bcd_be" {
            b.reverse();
        }
        Ok(b)
    }

    /// Write one element of field `f` (value `v`) at the absolute offset `off` of `buf`; `size` is the element's size.
    fn encode_one(
        &self,
        f: &Field,
        v: &Value,
        buf: &mut [u8],
        off: usize,
        size: usize,
        sel: Option<Selected>,
    ) -> Result<()> {
        let put = |buf: &mut [u8], bytes: &[u8]| -> Result<()> {
            buf.get_mut(off..off + bytes.len())
                .ok_or_else(|| short(f, off))?
                .copy_from_slice(bytes);
            Ok(())
        };
        let ty = f.ty.as_str();
        match ty {
            "bitmap" => put(buf, &bitmap_bytes(f, v, size)?),
            "bytes" => {
                let b = v
                    .as_str()
                    .and_then(from_hex)
                    .ok_or_else(|| Error::Document(format!("{}: expected hex text", f.key)))?;
                if b.len() != size {
                    return Err(Error::Document(format!(
                        "{}: {} bytes, the field {size}",
                        f.key,
                        b.len()
                    )));
                }
                put(buf, &b)
            }
            "ascii" | "utf8" | "utf16be" | "utf16le" => put(buf, &text_field_bytes(f, v, size)?),
            "bcd_le" | "bcd_be" => put(buf, &self.bcd_bytes(f, v, size)?),
            "record" | "union" => Err(Error::Spec(format!(
                "{}: a {ty} field is encoded by encode_fields",
                f.key
            ))),
            _ if sel.is_some() && (ty == "bits" || int_shape(ty).is_some()) => {
                let sel = sel.expect("checked");
                let raw = self.selected_raw(f, v, sel)?;
                put_stored_at(f, buf, off, raw).map_err(|e| match e {
                    Error::Document(m) => Error::Document(format!(
                        "{m} (selector {}, offset {})",
                        sel.key,
                        sel.case.offset.unwrap_or(0)
                    )),
                    e => e,
                })
            }
            _ if ty == "flag" || ty == "bits" || int_shape(ty).is_some() => self
                .to_raw(f, v)
                .and_then(|raw| put_stored_at(f, buf, off, raw))
                .map_err(|e| self.located(f, off, e)),
            other => {
                let t = self
                    .types
                    .get(other)
                    .ok_or_else(|| Error::Spec(format!("{}: unsupported type {other}", f.key)))?;
                let out = buf.get_mut(off..off + size).ok_or_else(|| short(f, off))?;
                match t.encode(f, v, out) {
                    Err(Error::FieldType(m)) => Err(Error::Document(format!("{}: {m}", f.key))),
                    r => r,
                }
            }
        }
    }

    /// Encode the value `v` of field `f` into the record that starts at `base` of `buf`: the inverse of
    /// [`Codec::decode_field`] (a counted field takes a list of exactly `count` elements).
    pub fn encode_field(&self, f: &Field, v: &Value, buf: &mut [u8], base: usize) -> Result<()> {
        self.encode_field_sel(f, v, buf, base, None)
    }

    /// [`Codec::encode_field`] for a field that may have a `value_select`: `selector` is the stored integer of its
    /// selector as the build writes it from the document; without it the stored bytes of the selector in `buf` (the
    /// same record) or the file's selectors (another record) say.
    fn encode_field_sel(
        &self,
        f: &Field,
        v: &Value,
        buf: &mut [u8],
        base: usize,
        selector: Option<i128>,
    ) -> Result<()> {
        let r = self.encode_field_inner(f, v, buf, base, selector);
        if f.secret && r.is_err() {
            // a secret never appears in an error (SPEC R20)
            return Err(Error::Document(format!(
                "{}: the secret value does not fit the field (value not shown)",
                f.key
            )));
        }
        r
    }

    fn encode_field_inner(
        &self,
        f: &Field,
        v: &Value,
        buf: &mut [u8],
        base: usize,
        selector: Option<i128>,
    ) -> Result<()> {
        let off = base + f.offset;
        let sel = match &f.value_select {
            Some(vs) => Some(self.selected(f, vs, buf, base, selector)?),
            None => None,
        };
        match f.count {
            Some(n) if n >= 1 && f.ty != "bitmap" && f.ty != "bytes" => {
                let live = f.count_from.is_some();
                let list = v
                    .as_array()
                    .filter(|a| if live { a.len() <= n } else { a.len() == n })
                    .ok_or_else(|| {
                        Error::Document(format!(
                            "{}: expected a list of {}{n} values",
                            f.key,
                            if live { "at most " } else { "" }
                        ))
                    })?;
                let each = f.size / n;
                for (i, x) in list.iter().enumerate() {
                    self.encode_one(f, x, buf, off + i * each, each, sel)?;
                }
                self.write_live_count(f, list.len(), buf, base)
            }
            _ => self.encode_one(f, v, buf, off, f.size, sel),
        }
    }

    /// Store the number of live elements into the count field of a `count_from` field.
    fn write_live_count(&self, f: &Field, live: usize, buf: &mut [u8], base: usize) -> Result<()> {
        let Some(c) = &f.count_from else {
            return Ok(());
        };
        let cf = self
            .spec
            .field(c)
            .ok_or_else(|| Error::Spec(format!("{}: unknown count field {c}", f.key)))?;
        put_stored_at(cf, buf, base + cf.offset, live as i128)
    }

    /// Zero the bytes after the live elements of a `count_from` field, then write `<doc_key>_tail_hex` there when the
    /// document has it (the inverse of the decoder's tail rule).
    fn encode_tail(
        &self,
        f: &Field,
        doc: &Value,
        key: &str,
        live: usize,
        buf: &mut [u8],
        base: usize,
    ) -> Result<()> {
        let Some(cap) = f.count.filter(|_| f.count_from.is_some()) else {
            return Ok(());
        };
        let each = f.size / cap;
        let from = base + f.offset + live * each;
        let to = base + f.offset + cap * each;
        let tail = buf.get_mut(from..to).ok_or_else(|| short(f, from))?;
        tail.fill(0);
        if let Some(h) = get_path(doc, &format!("{key}_tail_hex")) {
            let b = h
                .as_str()
                .and_then(from_hex)
                .filter(|b| b.len() == tail.len())
                .ok_or_else(|| {
                    Error::Document(format!(
                        "{key}_tail_hex must be hex of exactly {} bytes",
                        tail.len()
                    ))
                })?;
            tail.copy_from_slice(&b);
        }
        Ok(())
    }

    /// The records that the regions of `format` in `layout` place, and the records those hold as elements or union
    /// cases.
    fn placed_records(&self, format: &'a str, layout: &'a str) -> Vec<&'a str> {
        let mut out: Vec<&str> = Vec::new();
        let mut todo: Vec<&str> = self
            .spec
            .regions_of(format, layout)
            .filter_map(|r| r.record.as_deref())
            .collect();
        while let Some(rec) = todo.pop() {
            if out.contains(&rec) {
                continue;
            }
            out.push(rec);
            for f in self.spec.record_fields(rec) {
                todo.extend(f.element.as_deref());
                todo.extend(
                    f.union
                        .iter()
                        .flat_map(|u| u.cases.iter().map(|c| c.record.as_str())),
                );
            }
        }
        out
    }

    /// The selector fields (`value_select`, schema 0.1.16) that lie in another record than the field they select
    /// for, for the fields of the records of `format` in `layout`, chains of selectors included.
    pub fn cross_selectors(&self, format: &'a str, layout: &'a str) -> Vec<&'a Field> {
        let mut out: Vec<&Field> = Vec::new();
        let mut todo: Vec<&Field> = self
            .placed_records(format, layout)
            .into_iter()
            .flat_map(|r| self.spec.record_fields(r))
            .collect();
        while let Some(f) = todo.pop() {
            let Some(sel) = f
                .value_select
                .as_ref()
                .and_then(|vs| self.spec.field(&vs.selector))
            else {
                continue;
            };
            if sel.record != f.record && !out.iter().any(|o| o.key == sel.key) {
                out.push(sel);
                todo.push(sel);
            }
        }
        out
    }

    /// The one region of `format` in `layout` that places the record `record` without a count.
    fn selector_region(
        &self,
        format: &'a str,
        layout: &'a str,
        record: &str,
    ) -> Result<&'a Region> {
        self.spec
            .regions_of(format, layout)
            .find(|r| r.record.as_deref() == Some(record) && r.count.is_none())
            .ok_or_else(|| {
                Error::Spec(format!(
                    "no region of {format} in layout {layout} places the record {record} once"
                ))
            })
    }

    /// The selectors that the fields of the records of `format` in `layout` need from other records, read from the
    /// part of a file at `base` of `bytes` (the stored integers). Hand them to the codec with
    /// [`Codec::with_selectors`] before decoding.
    pub fn read_selectors(
        &self,
        format: &str,
        layout: &str,
        bytes: &[u8],
        base: usize,
    ) -> Result<Selectors> {
        let mut out = Selectors::default();
        for s in self.cross_selectors(format, layout) {
            let r = self.selector_region(format, layout, &s.record)?;
            let at = base + r.offset;
            let value = bytes
                .get(at..)
                .map(|b| stored_int(s, b.get(s.offset..).unwrap_or_default()))
                .transpose()?
                .flatten()
                .ok_or_else(|| {
                    Error::parse(
                        at + s.offset,
                        &r.key,
                        format!("{}: the data ends before the selector", s.key),
                    )
                })?;
            out.insert(&s.key, value);
        }
        Ok(out)
    }

    /// The selectors that the fields of the records of `format` in `layout` need from other records, as a build
    /// writes them from the document: `entry_of` gives the document entry of the record that a region places.
    pub fn doc_selectors<'d>(
        &self,
        format: &str,
        layout: &str,
        entry_of: &dyn Fn(&Region) -> Option<&'d Value>,
    ) -> Result<Selectors> {
        let mut out = Selectors::default();
        for s in self.cross_selectors(format, layout) {
            let v = self.doc_selector(s, format, layout, entry_of, 0)?;
            out.insert(&s.key, v);
        }
        Ok(out)
    }

    fn doc_selector<'d>(
        &self,
        s: &Field,
        format: &str,
        layout: &str,
        entry_of: &dyn Fn(&Region) -> Option<&'d Value>,
        depth: usize,
    ) -> Result<i128> {
        let r = self.selector_region(format, layout, &s.record)?;
        let entry = entry_of(r).ok_or_else(|| {
            Error::Document(format!(
                "the document has no entry for the region {}",
                r.key
            ))
        })?;
        let cross = |t: &Field| -> Result<i128> {
            if depth > 16 {
                return Err(Error::Spec(format!("{}: the selectors do not end", s.key)));
            }
            self.doc_selector(t, format, layout, entry_of, depth + 1)
        };
        self.doc_stored(s, entry, &cross, 0)
    }

    /// The case that the selector value of `f` picks, with the value; `selector` is the value that the build writes,
    /// else it is read from `buf` (the record at `base`) or from the file's selectors.
    fn selected<'s>(
        &self,
        f: &Field,
        vs: &'s ValueSelect,
        buf: &[u8],
        base: usize,
        selector: Option<i128>,
    ) -> Result<Selected<'s>> {
        let sel = self
            .spec
            .field(&vs.selector)
            .ok_or_else(|| Error::Spec(format!("{}: unknown selector {}", f.key, vs.selector)))?;
        let value = match selector {
            Some(v) => v,
            None if sel.record == f.record => buf
                .get(base + sel.offset..)
                .map(|b| stored_int(sel, b))
                .transpose()?
                .flatten()
                .ok_or_else(|| short(sel, base + sel.offset))?,
            None => self
                .selectors
                .and_then(|s| s.get(&sel.key))
                .ok_or_else(|| {
                    Error::Document(format!(
                        "{}: the selector {} lies in another record and the file's selectors are not known",
                        f.key, sel.key
                    ))
                })?,
        };
        let case = vs.case(value).ok_or_else(|| {
            Error::Document(format!(
                "{}: the value of the selector {} matches no case of its value_select",
                f.key, sel.key
            ))
        })?;
        Ok(Selected {
            key: &vs.selector,
            case,
        })
    }

    /// The stored integer of the document value `v` of `f` in the case `sel` picked: the case's enum turns a name into
    /// its code, a number is taken as is, then the case's offset is subtracted.
    fn selected_raw(&self, f: &Field, v: &Value, sel: Selected) -> Result<i128> {
        let at = |m: String| Error::Document(format!("{m} (selector {})", sel.key));
        if sel.case.enum_key.is_none() && v.is_string() {
            return Err(at(format!(
                "{}: the value is a name, the case of the selector value has no enum",
                f.key
            )));
        }
        let code = self
            .raw_with_enum(f, sel.case.enum_key.as_deref(), v)
            .map_err(|e| match e {
                Error::Document(m) => at(m),
                e => e,
            })?;
        Ok(code - i128::from(sel.case.offset.unwrap_or(0)))
    }

    /// The stored integer that a build writes for the selector field `s` from its document value in `entry`, chains
    /// of selectors included. `cross` gives the stored integer of a selector in another record.
    fn doc_stored(
        &self,
        s: &Field,
        entry: &Value,
        cross: &dyn Fn(&Field) -> Result<i128>,
        depth: usize,
    ) -> Result<i128> {
        let key = s.doc_key.as_deref().ok_or_else(|| {
            Error::Document(format!("{}: the selector has no document key", s.key))
        })?;
        let v = get_path(entry, key)
            .ok_or_else(|| Error::Document(format!("the document has no key {key}")))?;
        let Some(vs) = &s.value_select else {
            return self.to_raw(s, v);
        };
        if depth > 16 {
            return Err(Error::Spec(format!("{}: the selectors do not end", s.key)));
        }
        let t = self
            .spec
            .field(&vs.selector)
            .ok_or_else(|| Error::Spec(format!("{}: unknown selector {}", s.key, vs.selector)))?;
        let value = if t.record == s.record {
            self.doc_stored(t, entry, cross, depth + 1)?
        } else {
            cross(t)?
        };
        let case = vs.case(value).ok_or_else(|| {
            Error::Document(format!(
                "{}: the value of the selector {} matches no case of its value_select",
                s.key, t.key
            ))
        })?;
        self.selected_raw(
            s,
            v,
            Selected {
                key: &vs.selector,
                case,
            },
        )
    }

    /// The stored integer of the selector of `f` as the build writes it from `doc` (the document of the record):
    /// `None` when the document does not hold the selector (the stored bytes say then).
    fn selector_from_doc(&self, f: &Field, vs: &ValueSelect, doc: &Value) -> Result<Option<i128>> {
        let Some(sel) = self.spec.field(&vs.selector) else {
            return Ok(None);
        };
        let held = sel.record == f.record
            && sel.doc_part.is_none()
            && sel
                .doc_key
                .as_deref()
                .is_some_and(|k| get_path(doc, k).is_some());
        if !held {
            return Ok(None);
        }
        let cross = |t: &Field| -> Result<i128> {
            self.selectors.and_then(|s| s.get(&t.key)).ok_or_else(|| {
                Error::Document(format!(
                    "{}: the selector {} lies in another record and the file's selectors are not known",
                    f.key, t.key
                ))
            })
        };
        self.doc_stored(sel, doc, &cross, 0).map(Some)
    }

    fn encode_union(
        &self,
        f: &Field,
        u: &UnionDef,
        v: &Value,
        buf: &mut [u8],
        base: usize,
        opts: EncodeOptions,
    ) -> Result<()> {
        let off = base + f.offset;
        let tag_field = self
            .spec
            .field(&u.tag)
            .ok_or_else(|| Error::Spec(format!("{}: unknown tag field {}", f.key, u.tag)))?;
        let tag = buf
            .get(base + tag_field.offset..)
            .map(|b| stored_int(tag_field, b))
            .transpose()?
            .flatten()
            .ok_or_else(|| short(tag_field, base + tag_field.offset))?;
        let dst = buf
            .get_mut(off..off + f.size)
            .ok_or_else(|| short(f, off))?;
        let Some(case) = u.cases.iter().find(|c| i128::from(c.tag) == tag) else {
            let b = v
                .get("unknown_hex")
                .and_then(Value::as_str)
                .and_then(from_hex)
                .filter(|b| b.len() == f.size)
                .ok_or_else(|| {
                    Error::Document(format!(
                        "{}: the tag names no case, the value needs unknown_hex of {} bytes",
                        f.key, f.size
                    ))
                })?;
            dst.copy_from_slice(&b);
            return Ok(());
        };
        let rsize = self
            .spec
            .record(&case.record)
            .ok_or_else(|| Error::Spec(format!("{}: unknown record {}", f.key, case.record)))?
            .size;
        let mask = self.residual_mask_sized(&case.record, f.size)?;
        // the bits the record does not decode come from unknown_hex (or are zero)
        apply_mask(
            &f.key,
            &mask,
            dst,
            v.get("unknown_hex").and_then(Value::as_str),
        )?;
        let sub = self.spec.record_fields(&case.record);
        self.encode_fields(&sub, v, buf, off, opts)?;
        let _ = rsize;
        Ok(())
    }

    /// Encode `fields` of a record found at `base` of `buf` from `doc` by `doc_key`: the inverse of
    /// [`Codec::decode_fields`]. Sub-record fields recurse (a counted one with a `doc_key` takes a list of objects;
    /// one without a `doc_key` reads its fields' own keys from `doc`; a counted one without any key cannot be told
    /// apart in a document and is skipped), fields that share a `doc_key` are parts of one joined string and are
    /// split again, union fields are written after all other fields (their tag is read from the buffer), and
    /// derived fields (not in `fields`) are never written. The bits and bytes no field names are left alone: see
    /// [`Codec::apply_residual`].
    pub fn encode_fields(
        &self,
        fields: &[&Field],
        doc: &Value,
        buf: &mut [u8],
        base: usize,
        opts: EncodeOptions,
    ) -> Result<()> {
        self.encode_fields_in(fields, doc, buf, base, opts, None)
    }

    /// The worker of [`Codec::encode_fields`]. With `limit` (the absolute end of the record), fields that do not fit
    /// are skipped (run-time record size).
    fn encode_fields_in(
        &self,
        fields: &[&Field],
        doc: &Value,
        buf: &mut [u8],
        base: usize,
        opts: EncodeOptions,
        limit: Option<usize>,
    ) -> Result<()> {
        // parts of one string: (doc_key, doc_join) -> (part, field)
        let mut parts: BTreeMap<(&str, &str), BTreeMap<usize, &Field>> = BTreeMap::new();
        let mut unions: Vec<&Field> = Vec::new();
        for f in fields {
            if limit.is_some_and(|l| base + f.offset + f.size > l) {
                continue;
            }
            if f.ty == "record" {
                let Some(el) = f.element.as_deref() else {
                    continue;
                };
                let size = self
                    .spec
                    .record(el)
                    .ok_or_else(|| Error::Spec(format!("{}: unknown record {el}", f.key)))?
                    .size;
                let sub = self.spec.record_fields(el);
                match (&f.doc_key, f.count) {
                    (Some(k), Some(n)) => match get_path(doc, k) {
                        None => missing_key(f, k, opts)?,
                        Some(v) => {
                            let live = f.count_from.is_some();
                            let list = v
                                .as_array()
                                .filter(|a| if live { a.len() <= n } else { a.len() == n })
                                .ok_or_else(|| {
                                    Error::Document(format!("{k}: expected a list of {n} entries"))
                                })?;
                            for (i, item) in list.iter().enumerate() {
                                self.encode_fields(
                                    &sub,
                                    item,
                                    buf,
                                    base + f.offset + i * size,
                                    opts,
                                )
                                .map_err(|e| in_entry(e, k, i))?;
                            }
                            self.write_live_count(f, list.len(), buf, base)?;
                            self.encode_tail(f, doc, k, list.len(), buf, base)?;
                        }
                    },
                    (Some(k), None) => match get_path(doc, k) {
                        None => missing_key(f, k, opts)?,
                        Some(v) => self
                            .encode_fields(&sub, v, buf, base + f.offset, opts)
                            .map_err(|e| in_key(e, k))?,
                    },
                    (None, None) => self.encode_fields(&sub, doc, buf, base + f.offset, opts)?,
                    (None, Some(_)) => {}
                }
            } else if f.ty == "union" {
                unions.push(f);
            } else if let Some(k) = &f.doc_key {
                if opts.decoded_only && f.kind != "decoded" {
                    continue;
                }
                if let Some(part) = f.doc_part {
                    let join = f.doc_join.as_deref().unwrap_or_default();
                    parts.entry((k, join)).or_default().insert(part, f);
                    continue;
                }
                match get_path(doc, k) {
                    None => missing_key(f, k, opts)?,
                    Some(v) => {
                        let selector = match &f.value_select {
                            Some(vs) => self.selector_from_doc(f, vs, doc)?,
                            None => None,
                        };
                        self.encode_field_sel(f, v, buf, base, selector)
                            .map_err(|e| in_key(e, k))?;
                        if let (Some(_), Some(a)) = (&f.count_from, v.as_array()) {
                            self.encode_tail(f, doc, k, a.len(), buf, base)?;
                        }
                    }
                }
            }
        }
        for ((key, join), group) in parts {
            let Some(v) = get_path(doc, key) else {
                for f in group.values() {
                    missing_key(f, key, opts)?;
                }
                continue;
            };
            let text = plain_text(v);
            let pieces: Vec<&str> = if join.is_empty() {
                vec![text.as_str()]
            } else {
                text.split(join).collect()
            };
            if pieces.len() != group.len() {
                return Err(Error::Document(format!(
                    "{key}: the text has {} parts joined with {join:?}, the file stores {}",
                    pieces.len(),
                    group.len()
                )));
            }
            for (piece, f) in pieces.into_iter().zip(group.values()) {
                let val =
                    if int_shape(&f.ty).is_some() && f.enum_key.is_none() {
                        Value::from(piece.parse::<i64>().map_err(|_| {
                            Error::Document(format!("{key}: a part is not a number"))
                        })?)
                    } else {
                        Value::String(piece.to_owned())
                    };
                self.encode_field(f, &val, buf, base)
                    .map_err(|e| in_key(e, key))?;
            }
        }
        for f in unions {
            let (Some(k), Some(u)) = (&f.doc_key, &f.union) else {
                continue;
            };
            match get_path(doc, k) {
                None => missing_key(f, k, opts)?,
                Some(v) => self
                    .encode_union(f, u, v, buf, base, opts)
                    .map_err(|e| in_key(e, k))?,
            }
        }
        // masked fields (schema 0.1.13) are masked with the seed that the record now holds
        crate::mask::mask_written(self.spec, fields, buf, base, limit, |f| {
            f.doc_key
                .as_deref()
                .is_some_and(|k| get_path(doc, k).is_some())
        })?;
        Ok(())
    }

    /// Encode record `record` from `doc` into the record that starts at `base` of `buf` ([`Codec::encode_fields`]
    /// over the fields of the record).
    pub fn encode_record(
        &self,
        record: &str,
        doc: &Value,
        buf: &mut [u8],
        base: usize,
        opts: EncodeOptions,
    ) -> Result<()> {
        if self.spec.record(record).is_none() {
            return Err(Error::Spec(format!("unknown record {record}")));
        }
        self.encode_fields(&self.spec.record_fields(record), doc, buf, base, opts)
    }

    /// [`Codec::encode_record`] for entry `index` of the list `section` of the document: an error about a value of the
    /// entry names it (`section[index].key`), so that a refusal never needs the value to say where it is.
    #[allow(clippy::too_many_arguments)]
    pub fn encode_entry(
        &self,
        record: &str,
        section: &str,
        index: usize,
        doc: &Value,
        buf: &mut [u8],
        base: usize,
        opts: EncodeOptions,
    ) -> Result<()> {
        self.encode_record(record, doc, buf, base, opts)
            .map_err(|e| in_entry(e, section, index))
    }

    /// Like [`Codec::encode_record`] for a record whose size the pack found at run time: only the fields that lie
    /// completely inside `size` bytes from `base` are written; the others are skipped.
    pub fn encode_record_sized(
        &self,
        record: &str,
        doc: &Value,
        buf: &mut [u8],
        base: usize,
        size: usize,
        opts: EncodeOptions,
    ) -> Result<()> {
        if self.spec.record(record).is_none() {
            return Err(Error::Spec(format!("unknown record {record}")));
        }
        self.encode_fields_in(
            &self.spec.record_fields(record),
            doc,
            buf,
            base,
            opts,
            Some(base + size),
        )
    }

    /// [`Codec::encode_record_sized`] for entry `index` of the list `section`: an error about a value of the entry
    /// names it (`section[index].key`).
    #[allow(clippy::too_many_arguments)]
    pub fn encode_entry_sized(
        &self,
        record: &str,
        section: &str,
        index: usize,
        doc: &Value,
        buf: &mut [u8],
        base: usize,
        size: usize,
        opts: EncodeOptions,
    ) -> Result<()> {
        self.encode_record_sized(record, doc, buf, base, size, opts)
            .map_err(|e| in_entry(e, section, index))
    }

    /// Put the bits of `unknown` (the `unknown_hex` of an entry; `None` = all zero) into the bits of `buf` that no
    /// decoded field of `record` covers (see [`Codec::residual`]) and clear those bits first, so the result is what
    /// the decoder would have read. Bits of `unknown` inside a decoded field are a document error.
    pub fn apply_residual(
        &self,
        record: &str,
        buf: &mut [u8],
        unknown: Option<&str>,
    ) -> Result<()> {
        let mask = self
            .spec
            .residual_mask(record)
            .ok_or_else(|| Error::Spec(format!("unknown record {record}")))?;
        apply_mask(record, mask, buf, unknown)
    }

    /// Record bytes from a document entry (the inverse of [`Codec::decode_record`] for the fields of kind `decoded`
    /// that have a `doc_key`; every key must be present); `res` ORs the bits no field names back.
    pub fn encode_doc(&self, record: &str, doc: &Value, res: Option<&[u8]>) -> Result<Vec<u8>> {
        let size = self
            .spec
            .record(record)
            .ok_or_else(|| Error::Spec(format!("unknown record {record}")))?
            .size;
        let mut buf = vec![0u8; size];
        self.encode_record(
            record,
            doc,
            &mut buf,
            0,
            EncodeOptions {
                missing: Missing::Error,
                decoded_only: true,
            },
        )?;
        if let Some(r) = res {
            for (b, x) in buf.iter_mut().zip(r) {
                *b |= x;
            }
        }
        Ok(buf)
    }
}

/// The image bytes of the `unknown_hex` entries of a document, written at `offset - shift` of `buf` (`zero` or
/// `unknown_hex` hex; the `sha256` of a zero piece is derived and ignored). Entries below `shift` or beyond `buf` are
/// refused.
pub fn apply_unknown_hex(buf: &mut [u8], list: Option<&Value>, shift: usize) -> Result<()> {
    let Some(list) = list else {
        return Ok(());
    };
    let list = list
        .as_array()
        .ok_or_else(|| Error::Document("unknown_hex must be a list".into()))?;
    for (i, e) in list.iter().enumerate() {
        let at = |what: &str| Error::Document(format!("unknown_hex[{i}]: {what}"));
        let off = e
            .get("offset")
            .and_then(Value::as_u64)
            .ok_or_else(|| at("no offset"))? as usize;
        let len = e
            .get("length")
            .and_then(Value::as_u64)
            .ok_or_else(|| at("no length"))? as usize;
        let start = off
            .checked_sub(shift)
            .ok_or_else(|| at("the range lies before the file part"))?;
        let dst = buf
            .get_mut(start..start.saturating_add(len))
            .ok_or_else(|| at("the range is outside the file"))?;
        if e.get("zero").and_then(Value::as_bool) == Some(true) {
            dst.fill(0);
        } else {
            let bytes = match e.get("b64z").and_then(Value::as_str) {
                Some(z) => Some(b64z_decode(z)?),
                None => e
                    .get("unknown_hex")
                    .and_then(Value::as_str)
                    .and_then(from_hex),
            }
            .filter(|b| b.len() == len)
            .ok_or_else(|| at("needs zero, unknown_hex or b64z of exactly length bytes"))?;
            dst.copy_from_slice(&bytes);
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------------- regions

/// The stored position of the record that holds logical entry `logical` of `region` (ADR 0032 F29). A region with a
/// `record_order` stores its first `reverse_first` records in reverse; every other position maps to itself.
/// Parsing puts stored record `stored_index(r, i)` at document entry `i`, building writes entry `i` to that record.
pub fn stored_index(region: &Region, logical: usize) -> usize {
    region.stored_index(logical)
}

/// The logical entry that stored record `stored` of `region` holds. The mapping is its own inverse.
pub fn logical_index(region: &Region, stored: usize) -> usize {
    region.stored_index(stored)
}

/// The byte offset (from the start of the region) of the stored record that holds logical entry `logical`, for
/// records of `size` bytes.
pub fn record_offset(region: &Region, logical: usize, size: usize) -> usize {
    stored_index(region, logical) * size
}

/// The regions of `format` valid in `layout` that have no parent, in file order.
pub fn top_regions<'a>(spec: &'a Spec, format: &str, layout: &str) -> Vec<&'a Region> {
    let mut v: Vec<_> = spec
        .regions
        .iter()
        .filter(|r| {
            r.format == format && r.parent.is_none() && r.layouts.iter().any(|l| l == layout)
        })
        .collect();
    v.sort_by_key(|r| r.offset);
    v
}

/// The sub-regions of `parent` valid in `layout`, in file order.
pub fn child_regions<'a>(spec: &'a Spec, parent: &str, layout: &str) -> Vec<&'a Region> {
    let mut v: Vec<_> = spec
        .regions
        .iter()
        .filter(|r| r.parent.as_deref() == Some(parent) && r.layouts.iter().any(|l| l == layout))
        .collect();
    v.sort_by_key(|r| r.offset);
    v
}

/// The top-level regions a container's document leaves undecoded: regions of kind `unknown` or `zero`, and regions
/// decoded elsewhere that list `container` in `raw_in` (the container program does not transfer them).
pub fn undecoded_regions<'a>(
    spec: &'a Spec,
    format: &str,
    layout: &str,
    container: &str,
) -> Vec<&'a Region> {
    top_regions(spec, format, layout)
        .into_iter()
        .filter(|r| {
            r.kind == "unknown" || r.kind == "zero" || r.raw_in.iter().any(|c| c == container)
        })
        .collect()
}

/// The `name` of the `unknown_hex` entries of a region: its `doc_name`, else the key after the format with the
/// `_<layout>` suffix removed and `_` written as `-`.
pub fn doc_name(r: &Region, layout: &str) -> String {
    if let Some(n) = &r.doc_name {
        return n.clone();
    }
    let short = r.key.split_once('.').map_or(r.key.as_str(), |(_, s)| s);
    let short = short.strip_suffix(&format!("_{layout}")).unwrap_or(short);
    short.replace('_', "-")
}

/// Split `buf[start..end]` into `(offset, length, is_zero)` pieces: a run of at least `min_zero` zero bytes is a
/// zero piece, a range that is zero all through is one zero piece.
pub fn segment(buf: &[u8], start: usize, end: usize, min_zero: usize) -> Vec<(usize, usize, bool)> {
    if end <= start {
        return Vec::new();
    }
    if buf[start..end].iter().all(|&b| b == 0) {
        return vec![(start, end - start, true)];
    }
    let mut zero_runs = Vec::new();
    let mut i = start;
    while i < end {
        if buf[i] == 0 {
            let mut j = i;
            while j < end && buf[j] == 0 {
                j += 1;
            }
            if j - i >= min_zero {
                zero_runs.push((i, j));
            }
            i = j;
        } else {
            i += 1;
        }
    }
    let mut out = Vec::new();
    let mut pos = start;
    for (a, b) in zero_runs {
        if a > pos {
            out.push((pos, a - pos, false));
        }
        out.push((a, b - a, true));
        pos = b;
    }
    if pos < end {
        out.push((pos, end - pos, false));
    }
    out
}

/// One `unknown_hex` entry of the radio document: `{name, offset, length, zero, sha256}` for a zero piece (the hash
/// of the zero bytes), `{name, offset, length, unknown_hex}` otherwise.
pub fn unknown_entry(name: &str, offset: usize, chunk: &[u8], is_zero: bool) -> Value {
    let mut e = Map::new();
    e.insert("name".into(), name.into());
    e.insert("offset".into(), offset.into());
    e.insert("length".into(), chunk.len().into());
    if is_zero {
        e.insert("zero".into(), true.into());
        e.insert("sha256".into(), sha256_hex(chunk).into());
    } else {
        e.insert("unknown_hex".into(), hex(chunk).into());
    }
    Value::Object(e)
}

/// The `unknown_hex` entry of a piece of region `r` (layout `layout`): named by [`doc_name`], and a piece that is not
/// all zero is carried as `b64z` when the region says `doc_form: "b64z"`, else as hex (see [`unknown_entry`]).
pub fn unknown_entry_for(
    r: &Region,
    layout: &str,
    offset: usize,
    chunk: &[u8],
    is_zero: bool,
) -> Value {
    let mut e = unknown_entry(&doc_name(r, layout), offset, chunk, is_zero);
    if !is_zero && r.doc_form.as_deref() == Some("b64z") {
        if let Value::Object(m) = &mut e {
            m.remove("unknown_hex");
            m.insert("b64z".into(), b64z_encode(chunk).into());
        }
    }
    e
}

/// A run of consecutive items with equal content: `(first index, count)`; the content is in the first item.
pub fn runs<T: PartialEq>(items: impl IntoIterator<Item = (usize, T)>) -> Vec<(usize, usize, T)> {
    let mut out: Vec<(usize, usize, T)> = Vec::new();
    for (i, item) in items {
        match out.last_mut() {
            Some((first, count, content)) if *first + *count == i && *content == item => {
                *count += 1
            }
            _ => out.push((i, 1, item)),
        }
    }
    out
}

#[cfg(test)]
#[path = "walker_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "walker_ext_tests.rs"]
mod ext_tests;

#[cfg(test)]
#[path = "select_tests.rs"]
mod select_tests;

#[cfg(test)]
#[path = "quote_tests.rs"]
mod quote_tests;
