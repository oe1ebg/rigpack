//! The spec of one pack: its dictionaries, embedded at compile time, validated against the kit schemas and parsed
//! into typed tables (ADR 0003, 0005, 0008).
//!
//! A [`Spec`] is built once per pack from `&'static [(&'static str, &'static str)]` (file name, file content) by
//! [`Spec::new`], usually through the macro [`embed_spec!`](crate::embed_spec), which reads the files with
//! `include_str!`. There is no constructor that takes a path, a reader or a string that is not `'static`, and there
//! is no global spec: every function that needs a spec takes `&Spec`.
//!
//! Known file names (`fields.json`, `enums.json`, `undecoded.json`, `check.json`, `normalisation.json`,
//! `version.json`) are validated against their kit schema and parsed. `fields.json` and `version.json` are
//! required. Any other `*.json` file is the pack's own: it must be valid JSON and is kept raw
//! ([`Spec::dictionary`]). Unknown keys are tolerated by the typed tables (the schemas decide what is allowed).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde::Deserialize;
use serde_json::Value;

use crate::attributes::AttributeDef;
use crate::dependencies::DependencyDef;
use crate::error::{Error, Result};
use crate::masks::MaskDef;
use crate::schema;
use crate::tables::{check_list_rule_versions, DerivedDef, Identity, RefDef, TableDef};

// ---------------------------------------------------------------------------------------------- fields.json

/// One layout of a format: its name and size (a minimum when `variable`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Layout {
    pub name: String,
    pub size: usize,
    #[serde(default)]
    pub variable: bool,
    /// Model names or codes this layout belongs to (layout variants per model).
    #[serde(default)]
    pub models: Vec<String>,
    /// The firmware range this layout belongs to (schema 0.1.8): an inclusive lower and an exclusive upper bound, either
    /// one optional. Absent: every firmware.
    #[serde(default)]
    pub firmware: Option<FirmwareRange>,
}

/// A firmware range of a layout: `from` is inclusive, `until` is exclusive.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FirmwareRange {
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub until: Option<String>,
}

/// A firmware version: dot-separated unsigned decimal components, compared numerically. A missing component counts as 0
/// (`2.1` equals `2.1.0`), so `2.10` is above `2.9`.
#[derive(Debug, Clone)]
pub struct FirmwareVersion(Vec<u64>);

impl PartialEq for FirmwareVersion {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == std::cmp::Ordering::Equal
    }
}

impl Eq for FirmwareVersion {}

impl FirmwareVersion {
    /// The version of a text, or `None` when a component is not an unsigned decimal number or the text is empty.
    pub fn parse(text: &str) -> Option<FirmwareVersion> {
        let parts: Option<Vec<u64>> = text
            .split('.')
            .map(|c| {
                if c.is_empty() || !c.bytes().all(|b| b.is_ascii_digit()) {
                    None
                } else {
                    c.parse().ok()
                }
            })
            .collect();
        parts.map(FirmwareVersion)
    }
}

impl Ord for FirmwareVersion {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        let n = self.0.len().max(other.0.len());
        for i in 0..n {
            let a = self.0.get(i).copied().unwrap_or(0);
            let b = other.0.get(i).copied().unwrap_or(0);
            if a != b {
                return a.cmp(&b);
            }
        }
        std::cmp::Ordering::Equal
    }
}

impl PartialOrd for FirmwareVersion {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl FirmwareRange {
    /// The bounds as versions, or the text of the first one that does not parse.
    fn bounds(
        &self,
    ) -> std::result::Result<(Option<FirmwareVersion>, Option<FirmwareVersion>), String> {
        let one = |t: &Option<String>| match t {
            None => Ok(None),
            Some(t) => FirmwareVersion::parse(t)
                .map(Some)
                .ok_or_else(|| format!("firmware version {t:?} does not parse")),
        };
        Ok((one(&self.from)?, one(&self.until)?))
    }

    /// Whether `v` lies in the range (a range that does not parse holds nothing; the loader refuses it).
    pub fn contains(&self, v: &FirmwareVersion) -> bool {
        match self.bounds() {
            Ok((lo, hi)) => lo.is_none_or(|l| *v >= l) && hi.is_none_or(|h| *v < h),
            Err(_) => false,
        }
    }
}

/// The layouts chosen for a model and a firmware.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LayoutChoice<'a> {
    /// The layouts that apply (the same as the choice by model when no layout of the model has a firmware range).
    Chosen(Vec<&'a Layout>),
    /// A layout of the model has a firmware range and the firmware is empty or does not parse: it is not known which
    /// layout applies.
    Unknown,
}

/// A present key is a value, also `null` (a `default` of null is a default).
fn some_value<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<Value>, D::Error> {
    Value::deserialize(d).map(Some)
}

/// A hex string: an even number of hex digits.
fn is_hex(s: &str) -> bool {
    s.len().is_multiple_of(2) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn yes() -> bool {
    true
}

/// A checksum of a format (schema 0.1.6): a sum over a byte range, stored in a field of the file.
#[derive(Debug, Clone, Deserialize)]
pub struct ChecksumDef {
    pub key: String,
    /// `sum8`, `sum16` (wrapping sums) or `crc32` (the reflected CRC-32).
    pub kind: String,
    /// Key of the field that stores the value: an integer field of the width of the kind, or an `ascii` field of
    /// twice that width with hex storage.
    pub field: String,
    /// File offset of the first summed byte.
    pub start: usize,
    /// End of the range relative to the end of the file (0 or negative).
    #[serde(default)]
    pub end: i64,
    /// Constant bytes added to the sum after the range; not stored in the file.
    #[serde(default)]
    pub suffix_hex: Option<String>,
    /// A fixed range `[start, start + length)` instead of `end` (schema 0.1.9).
    #[serde(default)]
    pub length: Option<usize>,
    /// `integer` (also when absent), `hex_upper` or `hex_lower` (schema 0.1.9).
    #[serde(default)]
    pub stored_as: Option<String>,
}

impl ChecksumDef {
    /// The case of the hex text when the value is stored as text: `Some(true)` upper, `Some(false)` lower, `None` for
    /// integer storage.
    pub fn hex_upper(&self) -> Option<bool> {
        match self.stored_as.as_deref() {
            Some("hex_upper") => Some(true),
            Some("hex_lower") => Some(false),
            _ => None,
        }
    }

    /// The width in bytes of the value of the kind (1, 2 or 4), `None` for an unknown kind.
    pub fn value_width(&self) -> Option<usize> {
        match self.kind.as_str() {
            "sum8" => Some(1),
            "sum16" => Some(2),
            "crc32" => Some(4),
            _ => None,
        }
    }
}

/// The `scale` of a field (schema 0.1.9): a non-zero integer, or the half step 0.5.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scale {
    /// document value = raw * n (the loader refuses 0).
    Int(i64),
    /// document value = raw / 2.
    Half,
}

impl<'de> Deserialize<'de> for Scale {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        if let Some(n) = v.as_i64() {
            return Ok(Scale::Int(n));
        }
        if v.as_f64() == Some(0.5) {
            return Ok(Scale::Half);
        }
        Err(serde::de::Error::custom(format!(
            "scale {v} is neither an integer nor 0.5"
        )))
    }
}

/// An entry of `formats`. (The codec has a `Format` trait; this is the data side.)
#[derive(Debug, Clone, Deserialize)]
pub struct FormatDef {
    pub key: String,
    pub name: String,
    /// False for a format that is never a file of its own (decoded body, wire frames).
    #[serde(default = "yes")]
    pub file: bool,
    pub radio: String,
    #[serde(default)]
    pub embeds: Option<String>,
    pub layouts: Vec<Layout>,
    /// The content tests of detection (`rules`), for the pack's detect code.
    #[serde(default)]
    pub detect: Option<Value>,
    /// Free-form facts of the pack's code for this format.
    #[serde(default)]
    pub params: Value,
    /// True when a file of the format can be built from the defaults of the spec (no template).
    #[serde(default)]
    pub build_from_defaults: bool,
    /// The declared checksums of the format (schema 0.1.6).
    #[serde(default)]
    pub checksums: Vec<ChecksumDef>,
}

impl FormatDef {
    pub fn layout(&self, name: &str) -> Option<&Layout> {
        self.layouts.iter().find(|l| l.name == name)
    }

    /// The layouts that belong to `model` (a layout without `models` belongs to every model).
    pub fn layouts_for_model<'a>(&'a self, model: &'a str) -> impl Iterator<Item = &'a Layout> {
        self.layouts
            .iter()
            .filter(move |l| l.models.is_empty() || l.models.iter().any(|m| m == model))
    }

    /// The layouts of `model` at `firmware` (schema 0.1.8, capability P29). A layout without a firmware range applies to
    /// every firmware, so for a format whose layouts for the model have no range this is the choice by model. An empty
    /// or unparsable firmware is [`LayoutChoice::Unknown`] when a layout of the model has a range.
    pub fn choose_layouts<'a>(&'a self, model: &'a str, firmware: &str) -> LayoutChoice<'a> {
        let all: Vec<&Layout> = self.layouts_for_model(model).collect();
        if all.iter().all(|l| l.firmware.is_none()) {
            return LayoutChoice::Chosen(all);
        }
        match FirmwareVersion::parse(firmware.trim()) {
            None => LayoutChoice::Unknown,
            Some(v) => LayoutChoice::Chosen(
                all.into_iter()
                    .filter(|l| l.firmware.as_ref().is_none_or(|r| r.contains(&v)))
                    .collect(),
            ),
        }
    }

    /// The firmware ranges of the layouts: each parses, the lower bound is below the upper one, and no two layouts of
    /// one model (a layout without models belongs to every model) have ranges that overlap.
    fn check_firmware(&self) -> Result<()> {
        let bad = |m: String| {
            Err(Error::Spec(format!(
                "fields.json: format {}: {m}",
                self.key
            )))
        };
        let mut ranged = Vec::new();
        for l in &self.layouts {
            let Some(r) = &l.firmware else { continue };
            let (lo, hi) = match r.bounds() {
                Ok(b) => b,
                Err(e) => return bad(format!("layout {}: {e}", l.name)),
            };
            if lo.is_none() && hi.is_none() {
                return bad(format!("layout {}: a firmware range has no bound", l.name));
            }
            if let (Some(a), Some(b)) = (&lo, &hi) {
                if a >= b {
                    return bad(format!(
                        "layout {}: the lower firmware bound is not below the upper bound",
                        l.name
                    ));
                }
            }
            ranged.push((l, lo, hi));
        }
        for (i, (a, alo, ahi)) in ranged.iter().enumerate() {
            for (b, blo, bhi) in &ranged[i + 1..] {
                let share = a.models.is_empty()
                    || b.models.is_empty()
                    || a.models.iter().any(|m| b.models.contains(m));
                let below = |hi: &Option<FirmwareVersion>, lo: &Option<FirmwareVersion>| matches!((hi, lo), (Some(h), Some(l)) if h <= l);
                if share && !below(ahi, blo) && !below(bhi, alo) {
                    return bad(format!(
                        "layouts {} and {} of one model have overlapping firmware ranges",
                        a.name, b.name
                    ));
                }
            }
        }
        Ok(())
    }
}

/// An entry of `regions`: a part of a file, in a gap-free tiling. The codec also returns regions of this type when
/// a pack supplies them at run time (`Format::regions`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Region {
    pub key: String,
    pub format: String,
    pub layouts: Vec<String>,
    pub offset: usize,
    pub size: usize,
    /// `structure`, `decoded`, `unused`, `zero` or `unknown`.
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub record: Option<String>,
    #[serde(default)]
    pub count: Option<usize>,
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub raw_in: Vec<String>,
    #[serde(default)]
    pub size_rule: Option<String>,
    /// Name of the `unknown_hex` entries that list the undecoded bytes of this region.
    #[serde(default)]
    pub doc_name: Option<String>,
    /// The program's own name of the block.
    #[serde(default)]
    pub vendor_name: Option<String>,
    /// Region of the same format whose bytes this region repeats.
    #[serde(default)]
    pub copy_of: Option<String>,
    /// Secret (SPEC R20).
    #[serde(default)]
    pub secret: bool,
    /// How a lossless document carries the bytes of an unknown, zero or unused region: `hex` (default) or `b64z`.
    #[serde(default)]
    pub doc_form: Option<String>,
    /// Byte ranges that may change between two reads of an idle radio (capability F23).
    #[serde(default)]
    pub volatile: Option<Volatile>,
    /// The vendor program stores the first records in reverse (schema 0.1.7).
    #[serde(default)]
    pub record_order: Option<RecordOrder>,
    /// A region with `copy_of`: which side is authoritative, `original` (also when absent) or `copy` (schema 0.1.10).
    #[serde(default)]
    pub authority: Option<String>,
    /// A region with `copy_of`: how the copy is derived from the original (schema 0.1.10).
    #[serde(default)]
    pub copy_transform: Option<CopyTransform>,
    /// A counted region: link rings and a self-index field (schema 0.1.10).
    #[serde(default)]
    pub links: Option<Links>,
    /// Which records of a counted region are in use (schema 0.1.15).
    #[serde(default)]
    pub in_use: Option<InUse>,
}

/// The `in_use` object of a region (schema 0.1.15): exactly one of `bitmap` (key of a bitmap field: bit n set means
/// logical record n is in use) or `field` (key of an integer or bits field of the region's own record: non-zero
/// means in use).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct InUse {
    #[serde(default)]
    pub bitmap: Option<String>,
    #[serde(default)]
    pub field: Option<String>,
}

/// The `copy_transform` of a region: `prefix` (the copy holds the first `length` bytes of the original) or `byte_order`
/// (each element of `width` bytes, 2, 4 or 8, is stored reversed).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CopyTransform {
    pub kind: String,
    #[serde(default)]
    pub length: Option<usize>,
    #[serde(default)]
    pub width: Option<usize>,
}

/// The `links` of a counted region: a ring over the live records, a self-index field, and the models that regenerate.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Links {
    /// Slot numbers are stored plus this base.
    #[serde(default)]
    pub base: i64,
    #[serde(default)]
    pub ring: Option<Ring>,
    /// Key of the integer field that holds the record's own slot number plus `base`.
    #[serde(default)]
    pub self_index: Option<String>,
    /// Model codes for which a build writes the links.
    pub regenerate: Vec<String>,
}

/// The `ring` of [`Links`]: next and previous live record in slot order, wrapping.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Ring {
    pub next: String,
    pub previous: String,
    /// The stored value of the ring fields of a record that is not live.
    pub non_live: i64,
    /// Key of the integer field that is non-zero in a live record; without it every record is live.
    #[serde(default)]
    pub in_use: Option<String>,
}

/// The `text_copy` of a field: the field holds the first `chars` characters of the text field `of`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TextCopy {
    pub of: String,
    pub kind: String,
    pub chars: usize,
}

impl Region {
    /// Does this region (a copy) declare that its own bytes are the authoritative side?
    pub fn authority_is_copy(&self) -> bool {
        self.authority.as_deref() == Some("copy")
    }
}

/// The `record_order` object of a region: the first `reverse_first` records are stored in reverse logical order,
/// all later records in place.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RecordOrder {
    pub reverse_first: usize,
}

impl Region {
    /// The stored position of the record that holds logical entry `logical`: entry `i < reverse_first` is stored
    /// at `reverse_first - 1 - i`, every other entry in place. Without a record order every position maps to itself.
    /// The mapping is its own inverse, so it also gives the logical entry of a stored position.
    pub fn stored_index(&self, logical: usize) -> usize {
        match &self.record_order {
            Some(o) if logical < o.reverse_first => o.reverse_first - 1 - logical,
            _ => logical,
        }
    }
}

/// The `volatile` object of a region: bytes that may change between two reads of an idle radio.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Volatile {
    /// Non-empty, strictly ascending, inside the region, never overlapping.
    pub ranges: Vec<VolatileRange>,
    #[serde(default)]
    pub doc: Option<String>,
}

/// One range of a [`Volatile`]; `offset` counts bytes from the region start.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct VolatileRange {
    pub offset: usize,
    pub size: usize,
    pub name: String,
}

/// An entry of `records`: a fixed or variable structure made of fields.
#[derive(Debug, Clone, Deserialize)]
pub struct Record {
    pub key: String,
    pub name: String,
    pub size: usize,
    #[serde(default)]
    pub byte_order: Option<String>,
    #[serde(default)]
    pub variable: bool,
}

/// One case of a `union` field.
#[derive(Debug, Clone, Deserialize)]
pub struct UnionCase {
    pub tag: i64,
    pub record: String,
    #[serde(default)]
    pub name: Option<String>,
}

/// The `union` of a field: which record the bytes are, by the stored integer of a sibling field.
#[derive(Debug, Clone, Deserialize)]
pub struct UnionDef {
    pub tag: String,
    pub cases: Vec<UnionCase>,
}

/// One case of a `value_select`: the coding of the field while its selector holds `value` (schema 0.1.16).
#[derive(Debug, Clone, Deserialize)]
pub struct SelectCase {
    pub value: i64,
    /// Key of the enum that names the (offset-shifted) value.
    #[serde(default, rename = "enum")]
    pub enum_key: Option<String>,
    /// Added to the stored value on decode, before the enum lookup; subtracted on encode, after it.
    #[serde(default)]
    pub offset: Option<i64>,
    #[serde(default)]
    pub name: Option<String>,
}

/// The `value_select` of a field (schema 0.1.16): the stored integer of the `selector` field picks the case that
/// codes the value.
#[derive(Debug, Clone, Deserialize)]
pub struct ValueSelect {
    pub selector: String,
    pub cases: Vec<SelectCase>,
}

impl ValueSelect {
    /// The case for the selector value `v`.
    pub fn case(&self, v: i128) -> Option<&SelectCase> {
        self.cases.iter().find(|c| i128::from(c.value) == v)
    }
}

impl Field {
    /// Is the number `x` inside `min` to `max` of the field's range? A field without a range, or a range without
    /// that bound, has no limit there. The `step` is not looked at.
    pub fn inside_range(&self, x: f64) -> bool {
        let Some(r) = &self.range else { return true };
        let get = |k: &str| r.get(k).and_then(Value::as_f64);
        !(get("min").is_some_and(|m| x < m) || get("max").is_some_and(|m| x > m))
    }

    /// The one test of the range of a number (ADR 0052): is `x` inside the range, or exactly the `unset_value` of the
    /// field? With `grid`, a value inside `min` to `max` must also lie on the `step` grid. The `unset_value` passes
    /// also when it is off the grid. Used by the check, the edit functions, the defaults and the dependency rules. The
    /// generated document schema states the same as `minimum`, `maximum` and a separate `const`.
    pub fn in_range_or_unset(&self, x: f64, grid: bool) -> bool {
        if self.unset_value.is_some_and(|u| u as f64 == x) {
            return true;
        }
        if !self.inside_range(x) {
            return false;
        }
        if grid {
            if let Some(r) = &self.range {
                let get = |k: &str| r.get(k).and_then(Value::as_f64);
                if get("step").is_some_and(|s| {
                    s > 0.0 && ((x - get("min").unwrap_or(0.0)) / s).fract().abs() > 1e-9
                }) {
                    return false;
                }
            }
        }
        true
    }
}

/// An entry of `fields`: a value at an offset (and optionally a bit mask) of a record.
#[derive(Debug, Clone, Deserialize)]
pub struct Field {
    pub key: String,
    pub record: String,
    pub offset: usize,
    pub size: usize,
    #[serde(default)]
    pub mask: Option<String>,
    #[serde(rename = "type")]
    pub ty: String,
    pub kind: String,
    #[serde(default)]
    pub doc_key: Option<String>,
    #[serde(default)]
    pub element: Option<String>,
    #[serde(default, rename = "enum")]
    pub enum_key: Option<String>,
    #[serde(default)]
    pub unit: Option<String>,
    /// document value = raw * scale + bias
    #[serde(default)]
    pub scale: Option<Scale>,
    #[serde(default)]
    pub bias: Option<i64>,
    /// The document value that a raw 0 stands for (schema 0.1.9).
    #[serde(default)]
    pub zero_value: Option<String>,
    #[serde(default)]
    pub range: Option<Value>,
    /// The one document value outside `range` that means "not set" (schema 1.4.0, ADR 0052).
    #[serde(default)]
    pub unset_value: Option<i64>,
    #[serde(default)]
    pub chars: Option<usize>,
    /// Text padding: `U+XXXX` (a character) or `0xNN` (a byte value).
    #[serde(default)]
    pub padding: Option<String>,
    /// ascii: bytes that stand for another character in the document (`0xNN` -> one character).
    #[serde(default)]
    pub char_map: Option<BTreeMap<String, String>>,
    #[serde(default)]
    pub count: Option<usize>,
    #[serde(default)]
    pub bit_order: Option<String>,
    #[serde(default)]
    pub derived: bool,
    /// Secret (SPEC R20).
    #[serde(default)]
    pub secret: bool,
    /// Fields that share a `doc_key` are parts of one value: this is the part's position, `doc_join` the separator.
    #[serde(default)]
    pub doc_part: Option<usize>,
    #[serde(default)]
    pub doc_join: Option<String>,
    #[serde(default)]
    pub union: Option<UnionDef>,
    /// Text fields: the placeholder text of an empty slot (decoded as null, null is encoded as this text).
    #[serde(default)]
    pub empty_text: Option<String>,
    /// Counted fields: key of the integer field of the same record that holds the number of live elements.
    #[serde(default)]
    pub count_from: Option<String>,
    /// Member lists: the fewest members an edit may leave (schema 1.2.0, ADR 0046).
    #[serde(default)]
    pub min_members: Option<crate::tables::MinMembers>,
    /// Free-form parameters of a pack-registered type.
    #[serde(default)]
    pub params: Value,
    /// Name of the field in other programs, kept raw.
    #[serde(default)]
    pub vendor_names: Value,
    /// Build from defaults: the document value that a file built without a template gets.
    #[serde(default, deserialize_with = "some_value")]
    pub default: Option<Value>,
    /// Build from defaults: the name of the caller parameter that supplies the document value.
    #[serde(default)]
    pub default_param: Option<String>,
    /// Integer fields: keys of regions; a build writes the size of the one that the layout places (schema 0.1.6).
    #[serde(default)]
    pub length_of: Vec<String>,
    /// `accept` (also when absent) or `regenerate` (a build writes the declared `default`) (schema 0.1.6).
    #[serde(default)]
    pub value_policy: Option<String>,
    /// Text fields: this field holds the first characters of another text field (schema 0.1.10).
    #[serde(default)]
    pub text_copy: Option<TextCopy>,
    /// Integer fields: the value coding is chosen by the stored integer of a selector field (schema 0.1.16).
    #[serde(default)]
    pub value_select: Option<ValueSelect>,
    /// Presentation only (schema 1.1.0, ADR 0043): the display label.
    #[serde(default)]
    pub label: Option<String>,
    /// Presentation only: the unit of the display value.
    #[serde(default)]
    pub display_unit: Option<String>,
    /// Presentation only: display value = document value / divisor, shown with `decimals` decimals.
    #[serde(default)]
    pub display_format: Option<DisplayFormat>,
    /// Presentation only: the flat group the field is shown in.
    #[serde(default)]
    pub group: Option<String>,
    /// Presentation only: the display order hint, lower first.
    #[serde(default)]
    pub order: Option<i64>,
}

/// The display format of a field (schema 1.1.0): a divisor and a number of decimals.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, Deserialize)]
pub struct DisplayFormat {
    pub divisor: u64,
    pub decimals: u64,
}

#[derive(Debug, Deserialize)]
struct FieldsFile {
    spec_version: String,
    schema_version: String,
    formats: Vec<FormatDef>,
    regions: Vec<Region>,
    records: Vec<Record>,
    fields: Vec<Field>,
    #[serde(default)]
    tables: Vec<TableDef>,
    #[serde(default)]
    references: Vec<RefDef>,
    #[serde(default)]
    derived: Vec<DerivedDef>,
    #[serde(default)]
    attributes: Vec<AttributeDef>,
    #[serde(default)]
    dependencies: Vec<DependencyDef>,
    #[serde(default)]
    masks: Vec<MaskDef>,
}

// ---------------------------------------------------------------------------------------------- conversion.json

/// The source of a conversion rule: a pack and one of its formats.
#[derive(Debug, Clone, Deserialize)]
pub struct ConversionSource {
    pub pack: String,
    pub format: String,
}

/// One field mapping of a conversion rule.
#[derive(Debug, Clone, Deserialize)]
pub struct ConversionMap {
    /// Path in the plain document of the source (`[]` = every entry of a list).
    pub from: String,
    /// Key of the target field that types the value.
    pub to: String,
    /// Path in the target document.
    pub to_path: String,
    #[serde(default)]
    pub enum_map: BTreeMap<String, String>,
    #[serde(default)]
    pub replacement: Option<String>,
    #[serde(default)]
    pub multiply: Option<i64>,
    /// Key of a caller parameter of the rule that is the factor (schema 0.1.1 of the conversion schema).
    #[serde(default)]
    pub multiply_param: Option<String>,
    /// (1.1.0) The target enum name for every source value without a partner.
    #[serde(default)]
    pub enum_fallback: Option<String>,
    /// (1.1.0) The text of the note of `enum_fallback`.
    #[serde(default)]
    pub enum_note: Option<String>,
    /// (1.1.0) Text changes before the length cut.
    #[serde(default)]
    pub text: Option<ConversionText>,
}

/// (1.1.0) The text rule of a field mapping: upper case, then the declared character set.
#[derive(Debug, Clone, Deserialize)]
pub struct ConversionText {
    #[serde(default)]
    pub upper: bool,
    #[serde(default)]
    pub charset: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
}

/// A caller parameter of a conversion rule: an integer the caller gives with the conversion.
#[derive(Debug, Clone, Deserialize)]
pub struct ConversionParam {
    pub key: String,
    /// Only `integer`.
    #[serde(rename = "type")]
    pub ty: String,
    #[serde(default)]
    pub min: Option<i64>,
    #[serde(default)]
    pub max: Option<i64>,
    #[serde(default)]
    pub doc: Option<String>,
}

/// A source list entry check. With `equals`, the entries whose field equals the value are left out (1.0.0). With
/// `min` and `max` (inclusive) or `in` (1.1.0), the entries whose field fails the check or is missing are left out.
#[derive(Debug, Clone, Deserialize)]
pub struct ConversionFilter {
    pub path: String,
    #[serde(default, deserialize_with = "some_value")]
    pub equals: Option<Value>,
    #[serde(default)]
    pub min: Option<i64>,
    #[serde(default)]
    pub max: Option<i64>,
    #[serde(default, rename = "in")]
    pub accept: Option<Vec<Value>>,
    /// (1.1.0) The text of the entry-dropped note of this check.
    #[serde(default)]
    pub note: Option<String>,
}

/// (1.1.0) One range of a number map.
#[derive(Debug, Clone, Deserialize)]
pub struct NumberRange {
    /// The first source number.
    pub from: i64,
    /// How many numbers (at least 1).
    pub count: i64,
    /// The first target number.
    pub to: i64,
}

/// (1.1.0) A number map of one source list.
#[derive(Debug, Clone, Deserialize)]
pub struct NumberMap {
    /// The source list.
    pub list: String,
    pub source_key: String,
    pub target_key: String,
    pub ranges: Vec<NumberRange>,
    #[serde(default)]
    pub note: Option<String>,
}

/// (1.1.0) A fixed value of the target.
#[derive(Debug, Clone, Deserialize)]
pub struct ConversionConstant {
    pub to: String,
    pub to_path: String,
    pub value: Value,
}

/// (1.1.0) A fixed entry of a target list.
#[derive(Debug, Clone, Deserialize)]
pub struct FixedEntry {
    pub list: String,
    pub entry: Value,
}

/// (1.1.0) The second operand of a calculated source: a path of the source document or an integer.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum Operand {
    Number(i64),
    Path(String),
}

/// (1.1.0) One source of a calculated integer.
#[derive(Debug, Clone, Deserialize)]
pub struct CalculatedSource {
    pub from: String,
    #[serde(default)]
    pub plus: Option<Operand>,
    #[serde(default)]
    pub minus: Option<Operand>,
    #[serde(default)]
    pub sign_by: Option<String>,
    #[serde(default)]
    pub sign_map: BTreeMap<String, String>,
}

/// (1.1.0) A calculated integer of the target.
#[derive(Debug, Clone, Deserialize)]
pub struct Calculated {
    pub to: String,
    pub to_path: String,
    pub sources: Vec<CalculatedSource>,
    #[serde(default)]
    pub note: Option<String>,
}

/// A note code (and optionally a path) that ends the conversion.
#[derive(Debug, Clone, Deserialize)]
pub struct ConversionRefuse {
    pub code: String,
    #[serde(default)]
    pub path: Option<String>,
}

/// A conversion rule of a target pack (`conversion.json`).
#[derive(Debug, Clone, Deserialize)]
pub struct ConversionRule {
    pub key: String,
    pub source: ConversionSource,
    pub target: String,
    pub fields: Vec<ConversionMap>,
    #[serde(default)]
    pub filters: Vec<ConversionFilter>,
    #[serde(default)]
    pub ignore: Vec<String>,
    #[serde(default)]
    pub refuse: Vec<ConversionRefuse>,
    /// The caller parameters of the rule.
    #[serde(default)]
    pub params: Vec<ConversionParam>,
    /// (1.1.0) Number maps, one per source list.
    #[serde(default)]
    pub number_map: Vec<NumberMap>,
    /// (1.1.0) Fixed values of the target.
    #[serde(default)]
    pub constants: Vec<ConversionConstant>,
    /// (1.1.0) Fixed entries of target lists.
    #[serde(default)]
    pub fixed_entries: Vec<FixedEntry>,
    /// (1.1.0) Calculated integers of the target.
    #[serde(default)]
    pub calculated: Vec<Calculated>,
}

#[derive(Debug, Deserialize)]
struct ConversionFile {
    rules: Vec<ConversionRule>,
}

// ---------------------------------------------------------------------------------------------- enums.json

#[derive(Debug, Clone, Deserialize)]
pub struct EnumValue {
    pub value: i64,
    pub name: String,
    #[serde(default)]
    pub number: Option<f64>,
    #[serde(default)]
    pub display: Value,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Enum {
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub models: Vec<String>,
    #[serde(default)]
    pub unit: Option<String>,
    pub values: Vec<EnumValue>,
    /// Valid stored codes without a name (the document shows the number).
    #[serde(default)]
    pub raw_values: Vec<i64>,
}

#[derive(Debug, Deserialize)]
struct EnumsFile {
    enums: Vec<Enum>,
}

// ---------------------------------------------------------------------------------------------- undecoded.json

/// A range that the spec knows is not (or not completely) decoded.
#[derive(Debug, Clone, Deserialize)]
pub struct UndecodedRange {
    pub key: String,
    pub format: String,
    pub layouts: Vec<String>,
    pub kind: String,
    #[serde(default)]
    pub regions: Vec<String>,
    #[serde(default)]
    pub offset: Option<usize>,
    #[serde(default)]
    pub size: Option<usize>,
    #[serde(default)]
    pub field: Option<String>,
    /// Hex strings of whole-range contents that are known and finding-free.
    #[serde(default)]
    pub values_seen: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct UndecodedFile {
    ranges: Vec<UndecodedRange>,
}

// ---------------------------------------------------------------------------------------------- check.json

/// A finding code of `check.json`.
#[derive(Debug, Clone, Deserialize)]
pub struct CheckCode {
    pub key: String,
    pub severities: Vec<String>,
    pub summary: String,
}

/// A check rule of `check.json`; `params` stays raw (each rule reads its own).
#[derive(Debug, Clone, Deserialize)]
pub struct CheckRule {
    pub key: String,
    pub code: String,
    pub severity: String,
    pub formats: Vec<String>,
    /// `file` or `document`.
    pub input: String,
    #[serde(default)]
    pub fatal: bool,
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Deserialize)]
struct CheckFile {
    codes: Vec<CheckCode>,
    rules: Vec<CheckRule>,
}

// ---------------------------------------------------------------------------------------------- version.json

/// A model code the pack knows (`version.json`, `models`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ModelInfo {
    pub code: String,
    #[serde(default)]
    pub name: Option<String>,
    /// Tested against files or a radio.
    pub verified: bool,
}

/// What detection says about the model code of a file (SPEC R6, capability F22).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ModelStatus {
    /// Listed in `version.json` with `verified: true`.
    Verified,
    /// Listed, but not verified: the pack's facts for this model are untested.
    Unverified,
    /// Not listed.
    #[default]
    Unknown,
}

/// `version.json`: the version of the pack's spec and the radios it describes.
#[derive(Debug, Clone, Deserialize)]
pub struct VersionInfo {
    pub spec_version: String,
    pub schema_version: String,
    pub date: String,
    pub radios: Vec<String>,
    #[serde(default)]
    pub models: Vec<ModelInfo>,
}

// ---------------------------------------------------------------------------------------------- the whole spec

/// The parsed spec of one pack. Build it with [`Spec::new`] or [`embed_spec!`](crate::embed_spec).
#[derive(Debug)]
pub struct Spec {
    pub version: String,
    /// The schema version `fields.json` follows.
    pub schema_version: String,
    pub info: VersionInfo,
    pub formats: Vec<FormatDef>,
    pub regions: Vec<Region>,
    pub records: Vec<Record>,
    pub fields: Vec<Field>,
    /// Tables an edit may change (schema 0.1.5).
    pub tables: Vec<TableDef>,
    /// Values that name an entry of a table.
    pub references: Vec<RefDef>,
    /// Values an edit recomputes.
    pub derived: Vec<DerivedDef>,
    /// File-only attribute tables of slot tables (schema 0.1.11).
    pub attributes: Vec<AttributeDef>,
    /// Field dependency rules (schema 0.1.12).
    pub dependencies: Vec<DependencyDef>,
    /// Keyed masks of fields (schema 0.1.13).
    pub masks: Vec<MaskDef>,
    pub enums: Vec<Enum>,
    pub undecoded: Vec<UndecodedRange>,
    pub check_codes: Vec<CheckCode>,
    pub check_rules: Vec<CheckRule>,
    /// The rules of `conversion.json` (empty when the pack has none).
    pub conversions: Vec<ConversionRule>,
    /// The `fill` of the regions that have one (region key -> the `0xNN` text), for a build from defaults. It is kept
    /// beside the regions so that a pack that builds its own `Region` values need not know it.
    fills: HashMap<String, String>,
    /// `normalisation.json`, raw (`Null` when the pack has none).
    pub normalisation: Value,
    raw: BTreeMap<&'static str, Value>,
    format_ix: HashMap<String, usize>,
    region_ix: HashMap<String, usize>,
    record_ix: HashMap<String, usize>,
    enum_ix: HashMap<String, usize>,
    rule_ix: HashMap<String, usize>,
    field_ix: HashMap<String, usize>,
    /// Non-derived fields per record: indexes into `fields`, ordered by offset and, at one offset, by larger mask first.
    plan_ix: HashMap<String, Vec<usize>>,
    enum_by_name: HashMap<String, HashMap<String, i64>>,
    enum_by_value: HashMap<String, HashMap<i64, String>>,
    residual: HashMap<String, Vec<u8>>,
    /// The records that are not settings records, computed once when the spec is built (ADR 0057).
    pub(crate) non_settings: HashSet<String>,
}

/// Before the schema check: an empty `ranges` list or a size-0 range is refused here so that the error names the
/// region and the offset, as every other `volatile` refusal does. Shapes this does not recognise go on to the schema.
fn precheck_attributes(fields: &Value) -> Result<()> {
    for a in fields
        .get("attributes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let (Some(key), Some(0)) = (
            a.get("key").and_then(Value::as_str),
            a.get("max_bytes").and_then(Value::as_u64),
        ) {
            return Err(Error::Spec(format!(
                "attribute {key}: max_bytes is below 1"
            )));
        }
    }
    Ok(())
}

fn precheck_volatile(fields: &Value) -> Result<()> {
    let Some(regions) = fields.get("regions").and_then(Value::as_array) else {
        return Ok(());
    };
    for r in regions {
        let (Some(key), Some(ranges)) = (
            r.get("key").and_then(Value::as_str),
            r.pointer("/volatile/ranges").and_then(Value::as_array),
        ) else {
            continue;
        };
        if ranges.is_empty() {
            return Err(Error::Spec(format!("region {key}: volatile has no ranges")));
        }
        for g in ranges {
            if g.get("size").and_then(Value::as_u64) == Some(0) {
                let name = g.get("name").and_then(Value::as_str).unwrap_or("");
                let off = g.get("offset").and_then(Value::as_u64).unwrap_or(0);
                return Err(Error::Spec(format!(
                    "region {key}: volatile range {name:?} at offset {off} has size 0"
                )));
            }
        }
    }
    Ok(())
}

/// Refuse `volatile` ranges that are empty, zero-sized, outside the region, unordered or overlapping (F23).
pub(crate) fn check_volatile(r: &Region, v: &Volatile) -> Result<()> {
    let bad = |m: String| Err(Error::Spec(format!("region {}: volatile {m}", r.key)));
    if v.ranges.is_empty() {
        return bad("has no ranges".into());
    }
    if r.size == 0 {
        return bad(format!(
            "range {:?} at offset {}: a variable-size region cannot have volatile ranges",
            v.ranges[0].name, v.ranges[0].offset
        ));
    }
    let mut prev_end = 0usize;
    let mut prev_off: Option<usize> = None;
    for g in &v.ranges {
        if g.size == 0 {
            return bad(format!(
                "range {:?} at offset {} has size 0",
                g.name, g.offset
            ));
        }
        match g.offset.checked_add(g.size) {
            Some(end) if end <= r.size => {
                if prev_off.is_some_and(|p| g.offset <= p) {
                    return bad(format!(
                        "range {:?} at offset {} is not after the previous range (offsets must ascend strictly)",
                        g.name, g.offset
                    ));
                }
                if g.offset < prev_end {
                    return bad(format!(
                        "range {:?} at offset {} overlaps the previous range, which ends at {prev_end}",
                        g.name, g.offset
                    ));
                }
                prev_off = Some(g.offset);
                prev_end = end;
            }
            _ => {
                return bad(format!(
                    "range {:?} at offset {} (size {}) ends past the region size {}",
                    g.name, g.offset, g.size, r.size
                ))
            }
        }
    }
    Ok(())
}

fn parse_file<T: for<'de> Deserialize<'de>>(name: &str, v: &Value) -> Result<T> {
    serde_json::from_value(v.clone()).map_err(|e| Error::Spec(format!("{name}: {e}")))
}

fn index<T>(items: &[T], key: impl Fn(&T) -> &str, what: &str) -> Result<HashMap<String, usize>> {
    let mut m = HashMap::new();
    for (i, x) in items.iter().enumerate() {
        if m.insert(key(x).to_owned(), i).is_some() {
            return Err(Error::Spec(format!("{what} {:?} is defined twice", key(x))));
        }
    }
    Ok(m)
}

/// The properties that conversion schema 1.1.0 added. A file that declares 1.0.x does not use them: the loader
/// refuses it and names the rule and the property (issue 516).
fn refuse_new_in_old_conversion(v: &Value) -> Result<()> {
    const RULE: [&str; 4] = ["number_map", "constants", "fixed_entries", "calculated"];
    const FIELD: [&str; 3] = ["enum_fallback", "enum_note", "text"];
    const FILTER: [&str; 4] = ["min", "max", "in", "note"];
    let mut ver = v["schema_version"].as_str().unwrap_or_default().split('.');
    if (ver.next(), ver.next()) != (Some("1"), Some("0")) {
        return Ok(());
    }
    let list = |v: &Value, k: &str| v[k].as_array().cloned().unwrap_or_default();
    let used =
        |v: &Value, names: &[&'static str]| names.iter().copied().find(|n| v.get(n).is_some());
    for r in list(v, "rules") {
        let found = used(&r, &RULE)
            .map(|n| ("", n))
            .or_else(|| {
                let mut fields = list(&r, "fields").into_iter();
                fields
                    .find_map(|f| used(&f, &FIELD))
                    .map(|n| ("fields: ", n))
            })
            .or_else(|| {
                let mut filters = list(&r, "filters").into_iter();
                filters
                    .find_map(|f| used(&f, &FILTER))
                    .map(|n| ("filters: ", n))
            });
        if let Some((place, name)) = found {
            return Err(Error::Spec(format!(
                "conversion.json: rule {}: {place}{name} needs conversion schema 1.1.0, but the file declares 1.0.x",
                r["key"].as_str().unwrap_or_default()
            )));
        }
    }
    Ok(())
}

/// The mask of a field as a number (`None` without a mask).
pub fn mask_of(f: &Field) -> Result<Option<u64>> {
    match &f.mask {
        None => Ok(None),
        Some(m) => u64::from_str_radix(m.trim_start_matches("0x"), 16)
            .map(Some)
            .map_err(|_| Error::Spec(format!("{}: bad mask {m}", f.key))),
    }
}

impl Spec {
    /// Build the spec from embedded files: validate every known dictionary against its kit schema, check the schema
    /// and spec versions, parse the tables and check that keys are unique, that references resolve, that fields lie
    /// inside their record and that the regions of every fixed layout tile it without a gap.
    pub fn new(files: &'static [(&'static str, &'static str)]) -> Result<Spec> {
        let mut raw: BTreeMap<&'static str, Value> = BTreeMap::new();
        for &(name, text) in files {
            let v: Value =
                serde_json::from_str(text).map_err(|e| Error::Spec(format!("{name}: {e}")))?;
            if raw.insert(name, v).is_some() {
                return Err(Error::Spec(format!("{name} is listed twice")));
            }
        }
        for (file, schema_name) in schema::DICTIONARY_SCHEMAS {
            let Some(v) = raw.get(file) else { continue };
            if *file == "fields.json" {
                precheck_volatile(v)?;
                precheck_attributes(v)?;
            }
            schema::validate(schema_name, v, file)?;
            let declared = v["schema_version"].as_str().unwrap_or_default();
            schema::check_schema_version(declared, schema_name, file)?;
        }
        let need = |name: &str| -> Result<&Value> {
            raw.get(name)
                .ok_or_else(|| Error::Spec(format!("the spec has no {name}")))
        };
        let f: FieldsFile = parse_file("fields.json", need("fields.json")?)?;
        schema::check_property_version(
            "fields.json",
            &f.schema_version,
            (0, 1, 16),
            "value_select",
            f.fields
                .iter()
                .find(|x| x.value_select.is_some())
                .map(|x| x.key.as_str()),
        )?;
        for (property, used) in [
            ("label", f.fields.iter().find(|x| x.label.is_some())),
            (
                "display_unit",
                f.fields.iter().find(|x| x.display_unit.is_some()),
            ),
            (
                "display_format",
                f.fields.iter().find(|x| x.display_format.is_some()),
            ),
            ("group", f.fields.iter().find(|x| x.group.is_some())),
            ("order", f.fields.iter().find(|x| x.order.is_some())),
        ] {
            schema::check_property_version(
                "fields.json",
                &f.schema_version,
                (1, 1, 0),
                property,
                used.map(|x| x.key.as_str()),
            )?;
        }
        schema::check_property_version(
            "fields.json",
            &f.schema_version,
            (1, 4, 0),
            "unset_value",
            f.fields
                .iter()
                .find(|x| x.unset_value.is_some())
                .map(|x| x.key.as_str()),
        )?;
        check_list_rule_versions(need("fields.json")?, &f.schema_version)?;
        let info: VersionInfo = parse_file("version.json", need("version.json")?)?;
        if info.spec_version != f.spec_version {
            return Err(Error::Spec(format!(
                "version.json says {}, fields.json says {}",
                info.spec_version, f.spec_version
            )));
        }
        for (name, v) in &raw {
            if let Some(sv) = v.get("spec_version").and_then(Value::as_str) {
                if *name != "version.json" && sv != f.spec_version {
                    return Err(Error::Spec(format!(
                        "{name}: spec_version {sv} differs from fields.json ({})",
                        f.spec_version
                    )));
                }
            }
        }
        let e: EnumsFile = match raw.get("enums.json") {
            Some(v) => parse_file("enums.json", v)?,
            None => EnumsFile { enums: Vec::new() },
        };
        let u: UndecodedFile = match raw.get("undecoded.json") {
            Some(v) => parse_file("undecoded.json", v)?,
            None => UndecodedFile { ranges: Vec::new() },
        };
        let c: CheckFile = match raw.get("check.json") {
            Some(v) => parse_file("check.json", v)?,
            None => CheckFile {
                codes: Vec::new(),
                rules: Vec::new(),
            },
        };
        let fills: HashMap<String, String> = need("fields.json")?
            .get("regions")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|r| {
                Some((
                    r.get("key")?.as_str()?.to_owned(),
                    r.get("fill")?.as_str()?.to_owned(),
                ))
            })
            .collect();
        let conv: ConversionFile = match raw.get("conversion.json") {
            Some(v) => {
                refuse_new_in_old_conversion(v)?;
                parse_file("conversion.json", v)?
            }
            None => ConversionFile { rules: Vec::new() },
        };
        let normalisation = raw
            .get("normalisation.json")
            .cloned()
            .unwrap_or(Value::Null);

        let enum_by_name = e
            .enums
            .iter()
            .map(|x| {
                (
                    x.key.clone(),
                    x.values.iter().map(|v| (v.name.clone(), v.value)).collect(),
                )
            })
            .collect();
        let enum_by_value = e
            .enums
            .iter()
            .map(|x| {
                (
                    x.key.clone(),
                    x.values.iter().map(|v| (v.value, v.name.clone())).collect(),
                )
            })
            .collect();
        let mut spec = Spec {
            version: f.spec_version,
            schema_version: f.schema_version,
            info,
            format_ix: index(&f.formats, |x| &x.key, "format")?,
            region_ix: index(&f.regions, |x| &x.key, "region")?,
            record_ix: index(&f.records, |x| &x.key, "record")?,
            field_ix: index(&f.fields, |x| &x.key, "field")?,
            enum_ix: index(&e.enums, |x| &x.key, "enum")?,
            rule_ix: index(&c.rules, |x| &x.key, "check rule")?,
            formats: f.formats,
            regions: f.regions,
            records: f.records,
            fields: f.fields,
            tables: f.tables,
            references: f.references,
            derived: f.derived,
            attributes: f.attributes,
            dependencies: f.dependencies,
            masks: f.masks,
            enums: e.enums,
            undecoded: u.ranges,
            check_codes: c.codes,
            check_rules: c.rules,
            conversions: conv.rules,
            fills,
            normalisation,
            raw,
            plan_ix: HashMap::new(),
            enum_by_name,
            enum_by_value,
            residual: HashMap::new(),
            non_settings: HashSet::new(),
        };
        index(&spec.undecoded, |x| &x.key, "undecoded range")?;
        index(&spec.check_codes, |x| &x.key, "check code")?;
        index(&spec.info.models, |x| &x.code, "version.json: model")?;
        index(&spec.conversions, |x| &x.key, "conversion rule")?;
        spec.check_references()?;
        spec.check_text_copies()?;
        spec.check_conversions()?;
        spec.build_plans()?;
        spec.check_tiling()?;
        spec.non_settings = spec.compute_non_settings();
        spec.check_edit_rules()?;
        spec.check_attributes()?;
        spec.check_dependencies()?;
        spec.check_masks()?;
        spec.check_container_items()?;
        Ok(spec)
    }

    // ------------------------------------------------------------------------------------------ copies and links

    /// The regions that place `record` in `format`.
    pub fn regions_of_record<'a>(
        &'a self,
        format: &'a str,
        record: &'a str,
    ) -> impl Iterator<Item = &'a Region> + 'a {
        self.regions
            .iter()
            .filter(move |r| r.format == format && r.record.as_deref() == Some(record))
    }

    /// The region of `format` in `layout` that holds the format it embeds, and the embedded format (the one rule that
    /// the defaults build, the loader and the copy functions share): the region without record or `copy_of`, of
    /// kind `structure`, whose size equals the embedded format's layout of the same name. `None` for a format
    /// without `embeds` or without such a region.
    pub fn embedded_slot<'a>(
        &'a self,
        format: &str,
        layout: &str,
    ) -> Option<(&'a str, &'a Region)> {
        let e = self.format(format)?.embeds.as_deref()?;
        let size = self.format(e)?.layout(layout)?.size;
        let slot = self
            .regions
            .iter()
            .filter(|r| r.format == format && r.layouts.iter().any(|l| l == layout))
            .find(|r| {
                r.record.is_none() && r.copy_of.is_none() && r.size == size && r.kind == "structure"
            })?;
        Some((e, slot))
    }

    /// The offset of the embedded part of `format` in `layout` (see [`Spec::embedded_slot`]).
    pub fn embedded_offset(&self, format: &str, layout: &str) -> Option<usize> {
        self.embedded_slot(format, layout).map(|(_, r)| r.offset)
    }

    /// The cross-format `copy_of` of `r` onto `o` of another format (schema 0.1.14): `r`'s format directly embeds
    /// `o`'s format, the sizes are equal, and in every layout of `r` the original belongs to the layout of the same
    /// name and the embedded part can be found.
    fn check_cross_copy(&self, r: &Region, o: &Region) -> Result<()> {
        let bad = |m: String| Err(Error::Spec(format!("region {}: {m}", r.key)));
        let c = &o.key;
        let embeds = self.format(&r.format).and_then(|f| f.embeds.as_deref());
        if embeds != Some(o.format.as_str()) {
            return bad(format!(
                "copy_of {c} is a region of format {}, which format {} does not embed directly",
                o.format, r.format
            ));
        }
        if r.size != o.size {
            let advice = if r.size > o.size {
                format!(
                    "; split the region into a copy region of {} bytes with copy_of and adjacent regions without copy_of for the other bytes",
                    o.size
                )
            } else {
                String::new()
            };
            return bad(format!(
                "copy_of {c} across the embedded format must have equal size: the copy has {} bytes, the original {}{advice}",
                r.size, o.size
            ));
        }
        if r.authority_is_copy() {
            return bad(format!(
                "authority copy is not allowed on copy_of {c} across the embedded format (the embedded format must decode on its own)"
            ));
        }
        for l in &r.layouts {
            if !o.layouts.iter().any(|x| x == l) {
                return bad(format!(
                    "copy_of {c}: the original is not in layout {l} of format {}",
                    o.format
                ));
            }
            if self.embedded_offset(&r.format, l).is_none() {
                return bad(format!(
                    "copy_of {c}: the embedded part of format {} cannot be found in layout {l}",
                    r.format
                ));
            }
        }
        Ok(())
    }

    /// `copy_of`, `authority` and `copy_transform` of one region (schema 0.1.10; across an embedded format 0.1.14).
    fn check_copy_region(&self, r: &Region) -> Result<()> {
        let bad = |m: String| Err(Error::Spec(format!("region {}: {m}", r.key)));
        let Some(c) = &r.copy_of else {
            if r.authority.is_some() || r.copy_transform.is_some() {
                return bad("authority and copy_transform need copy_of".into());
            }
            return Ok(());
        };
        let Some(o) = self.region(c) else {
            return bad(format!("copy_of {c} is not a region of the spec"));
        };
        if o.format != r.format {
            self.check_cross_copy(r, o)?;
        }
        if let Some(a) = r.authority.as_deref() {
            if a != "original" && a != "copy" {
                return bad(format!("unknown authority {a}"));
            }
        }
        let Some(t) = &r.copy_transform else {
            if o.size != r.size {
                return bad(format!(
                    "copy_of {c} must be a region of the same format and size"
                ));
            }
            return Ok(());
        };
        match t.kind.as_str() {
            "prefix" => {
                let Some(n) = t.length else {
                    return bad("a prefix copy needs a length".into());
                };
                if r.size != n {
                    return bad(format!(
                        "a prefix copy has size {}, not the declared length {n}",
                        r.size
                    ));
                }
                if n == 0 || n >= o.size {
                    return bad(format!(
                        "a prefix copy's length {n} is not smaller than the original ({} bytes)",
                        o.size
                    ));
                }
                if r.authority_is_copy() {
                    return bad("a truncated copy cannot be authoritative".into());
                }
            }
            "byte_order" => {
                let w = t.width.unwrap_or(0);
                if !matches!(w, 2 | 4 | 8) {
                    return bad(format!("byte_order width {w} is not 2, 4 or 8"));
                }
                if r.size != o.size {
                    return bad(format!(
                        "a byte_order copy has size {}, the original {}",
                        r.size, o.size
                    ));
                }
                if !r.size.is_multiple_of(w) {
                    return bad(format!(
                        "a byte_order copy of {} bytes is not a multiple of the width {w}",
                        r.size
                    ));
                }
            }
            k => return bad(format!("unknown copy_transform kind {k}")),
        }
        Ok(())
    }

    /// An integer field of the record of region `r`, named by `key`.
    fn links_field(&self, r: &Region, key: &str, what: &str) -> Result<&Field> {
        let rec = r.record.as_deref().unwrap_or_default();
        match self.field(key) {
            Some(f)
                if f.record == rec
                    && f.count.is_none()
                    && crate::container::int_type_width(&f.ty).is_some() =>
            {
                Ok(f)
            }
            _ => Err(Error::Spec(format!(
                "region {}: {what} {key} is not an integer field of the record {rec}",
                r.key
            ))),
        }
    }

    /// `links` of one region (schema 0.1.10).
    fn check_links(&self, r: &Region) -> Result<()> {
        let Some(l) = &r.links else { return Ok(()) };
        let bad = |m: String| Err(Error::Spec(format!("region {}: {m}", r.key)));
        if r.count.is_none() || r.record.is_none() {
            return bad("links need a counted region with a record".into());
        }
        if l.ring.is_none() && l.self_index.is_none() {
            return bad("links declare neither a ring nor a self_index".into());
        }
        if let Some(g) = &l.ring {
            self.links_field(r, &g.next, "ring next")?;
            self.links_field(r, &g.previous, "ring previous")?;
            if let Some(u) = &g.in_use {
                self.links_field(r, u, "ring in_use")?;
            }
        }
        if let Some(k) = &l.self_index {
            self.links_field(r, k, "self_index")?;
        }
        if let Some(fmt) = self.format(&r.format) {
            for m in &l.regenerate {
                if !fmt.layouts.iter().any(|y| y.models.contains(m)) {
                    return bad(format!(
                        "regenerate lists model {m}, which no layout of {} lists",
                        r.format
                    ));
                }
            }
        }
        Ok(())
    }

    /// `in_use` of one region (schema 0.1.15).
    fn check_in_use(&self, r: &Region) -> Result<()> {
        let Some(u) = &r.in_use else { return Ok(()) };
        let bad = |m: String| Err(Error::Spec(format!("region {}: in_use {m}", r.key)));
        let (Some(rec), Some(count)) = (r.record.as_deref(), r.count) else {
            return bad("needs a counted region with a record".into());
        };
        // the slot table that covers the record, with the last segment of its live path
        let live = self
            .tables
            .iter()
            .find(|t| t.identity == Identity::Slot && t.record == rec)
            .and_then(|t| t.live.as_deref())
            .map(|l| l.rsplit('.').next().unwrap_or(l));
        match (&u.bitmap, &u.field) {
            (Some(key), None) => {
                let Some(f) = self.field(key).filter(|f| f.ty == "bitmap") else {
                    return bad(format!("bitmap {key} is not a bitmap field"));
                };
                if f.size * 8 < count {
                    return bad(format!(
                        "bitmap {key} has {} bits, fewer than the count {count}",
                        f.size * 8
                    ));
                }
                for l in &r.layouts {
                    let held = self.regions_of_record(&r.format, &f.record).any(|b| {
                        b.count.is_none_or(|n| n == 1) && b.layouts.iter().any(|x| x == l)
                    });
                    if !held {
                        return bad(format!(
                            "bitmap {key}: no region of format {} holds its record {} in layout {l}",
                            r.format, f.record
                        ));
                    }
                }
                if let Some(l) = live {
                    if f.doc_key.as_deref() != Some(l) {
                        return bad(format!(
                            "bitmap {key} does not have the doc_key {l} of the live path of the slot table"
                        ));
                    }
                }
            }
            (None, Some(key)) => {
                let f = match self.field(key) {
                    Some(f)
                        if f.record == rec
                            && f.count.is_none()
                            && (f.ty == "bits"
                                || crate::container::int_type_width(&f.ty).is_some()) =>
                    {
                        f
                    }
                    _ => {
                        return bad(format!(
                            "field {key} is not an integer or bits field of the record {rec}"
                        ))
                    }
                };
                if let Some(ring) = r.links.as_ref().and_then(|l| l.ring.as_ref()) {
                    if ring.in_use.as_deref().is_some_and(|k| k != f.key) {
                        return bad(format!(
                            "field {key} differs from the in_use field of links.ring"
                        ));
                    }
                }
            }
            _ => return bad("names exactly one of bitmap and field".into()),
        }
        Ok(())
    }

    /// A selector of a `value_select`: a plain stored integer field (no count, not secret).
    fn is_stored_int(f: &Field) -> bool {
        (f.ty == "bits" || crate::container::int_type_width(&f.ty).is_some())
            && f.count.is_none()
            && !f.secret
    }

    /// `value_select` of one field (schema 0.1.16): the selector, the cases, the chain of selectors and the placement
    /// of the selector's record.
    pub(crate) fn check_value_select(&self, f: &Field) -> Result<()> {
        let Some(vs) = &f.value_select else {
            return Ok(());
        };
        let bad = |m: String| Err(Error::Spec(format!("field {}: value_select {m}", f.key)));
        if f.ty != "bits" && crate::container::int_type_width(&f.ty).is_none() {
            return bad(format!("needs an integer or bits field, not {}", f.ty));
        }
        if f.enum_key.is_some() {
            return bad("cannot be used together with enum".into());
        }
        let Some(sel) = self.field(&vs.selector) else {
            return bad(format!("names the unknown selector {}", vs.selector));
        };
        // the chain of selectors ends (no cycle, also not the field itself)
        let mut cur = sel;
        let mut seen = vec![f.key.as_str()];
        loop {
            if seen.contains(&cur.key.as_str()) {
                return bad(format!("has a cycle of selectors through {}", cur.key));
            }
            seen.push(cur.key.as_str());
            match cur
                .value_select
                .as_ref()
                .and_then(|v| self.field(&v.selector))
            {
                Some(next) => cur = next,
                None => break,
            }
        }
        if !Self::is_stored_int(sel) {
            return bad(format!(
                "selector {} is not a stored integer field (an integer or bits type without count, not secret)",
                sel.key
            ));
        }
        if sel.record != f.record {
            let mut places = Vec::new();
            for r in self.regions_of_record_any(&f.record) {
                for l in &r.layouts {
                    if !places.contains(&(r.format.as_str(), l.as_str())) {
                        places.push((r.format.as_str(), l.as_str()));
                    }
                }
            }
            for (format, layout) in places {
                let held = self
                    .regions_of_record(format, &sel.record)
                    .filter(|b| b.layouts.iter().any(|x| x == layout))
                    .collect::<Vec<_>>();
                if held.len() != 1 || held[0].count.is_some() {
                    return bad(format!(
                        "selector {}: the layout {layout} of format {format} must place its record {} exactly once, in a region without a count",
                        sel.key, sel.record
                    ));
                }
            }
        }
        for (i, c) in vs.cases.iter().enumerate() {
            if c.enum_key.is_none() && c.offset.is_none() {
                return bad(format!("case {} has neither enum nor offset", c.value));
            }
            if let Some(e) = &c.enum_key {
                if self.enumeration(e).is_none() {
                    return bad(format!("case {} names the unknown enum {e}", c.value));
                }
            }
            if vs.cases[..i].iter().any(|o| o.value == c.value) {
                return bad(format!("has two cases for the value {}", c.value));
            }
        }
        Ok(())
    }

    /// The regions of any format that place `record`.
    fn regions_of_record_any<'a>(
        &'a self,
        record: &'a str,
    ) -> impl Iterator<Item = &'a Region> + 'a {
        self.regions
            .iter()
            .filter(move |r| r.record.as_deref() == Some(record))
    }

    /// `text_copy` of every field (schema 0.1.10).
    fn check_text_copies(&self) -> Result<()> {
        let text = |f: &Field| matches!(f.ty.as_str(), "ascii" | "utf8");
        for f in self.fields.iter().filter(|f| f.text_copy.is_some()) {
            let t = f.text_copy.as_ref().expect("filtered");
            let bad = |m: String| Err(Error::Spec(format!("field {}: {m}", f.key)));
            if t.kind != "first_chars" {
                return bad(format!("unknown text_copy kind {}", t.kind));
            }
            let Some(src) = self.field(&t.of) else {
                return bad(format!("text_copy of unknown field {}", t.of));
            };
            if !text(f) || !text(src) {
                return bad("a text_copy pairs two text fields".into());
            }
            if t.chars == 0 || t.chars > f.size || t.chars > src.size {
                return bad(format!(
                    "text_copy of {} characters does not fit the fields ({} and {} bytes)",
                    t.chars, f.size, src.size
                ));
            }
            // the regions that place the two records, per format: element i pairs with element i
            for r in self
                .regions
                .iter()
                .filter(|r| r.record.as_deref() == Some(&f.record))
            {
                for s in self.regions_of_record(&r.format, &src.record) {
                    if r.count != s.count {
                        return bad(format!(
                            "text_copy: the regions {} and {} have different counts",
                            r.key, s.key
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------------------------------------ construction

    fn check_references(&self) -> Result<()> {
        let bad = |m: String| Err(Error::Spec(m));
        for r in &self.regions {
            let Some(fmt) = self.format(&r.format) else {
                return bad(format!("region {}: unknown format {}", r.key, r.format));
            };
            for l in &r.layouts {
                if fmt.layout(l).is_none() {
                    return bad(format!(
                        "region {}: format {} has no layout {l}",
                        r.key, r.format
                    ));
                }
            }
            if let Some(rec) = &r.record {
                if self.record(rec).is_none() {
                    return bad(format!("region {}: unknown record {rec}", r.key));
                }
            }
            if let Some(p) = &r.parent {
                if self.region(p).is_none() {
                    return bad(format!("region {}: unknown parent {p}", r.key));
                }
            }
            if r.doc_form
                .as_deref()
                .is_some_and(|d| d != "hex" && d != "b64z")
            {
                return bad(format!("region {}: unknown doc_form", r.key));
            }
            if let Some(v) = &r.volatile {
                check_volatile(r, v)?;
            }
            if let Some(o) = &r.record_order {
                let Some(rec) = &r.record else {
                    return bad(format!("region {}: record_order needs a record", r.key));
                };
                let Some(count) = r.count else {
                    return bad(format!("region {}: record_order needs a count", r.key));
                };
                if o.reverse_first < 2 || o.reverse_first > count {
                    return bad(format!(
                        "region {}: record_order reverse_first {} is not between 2 and the count {count}",
                        r.key, o.reverse_first
                    ));
                }
                if self
                    .tables
                    .iter()
                    .any(|t| t.identity == Identity::Slot && &t.record == rec)
                {
                    return bad(format!(
                        "region {}: record_order on the record of a slot-identity table (which position a liveness bit refers to is not known)",
                        r.key
                    ));
                }
            }
            self.check_copy_region(r)?;
            self.check_links(r)?;
            self.check_in_use(r)?;
        }
        for f in &self.formats {
            if let Some(e) = &f.embeds {
                if self.format(e).is_none() {
                    return bad(format!("format {}: unknown embedded format {e}", f.key));
                }
            }
            f.check_firmware()?;
            if !self.info.models.is_empty() {
                for m in f
                    .layouts
                    .iter()
                    .flat_map(|l| l.models.iter().map(move |m| (l, m)))
                {
                    if !self.info.models.iter().any(|i| &i.code == m.1) {
                        return bad(format!(
                            "fields.json: layout {} of {} names model {}, which version.json does not list",
                            m.0.name, f.key, m.1
                        ));
                    }
                }
            }
        }
        for u in &self.undecoded {
            let at = format!("undecoded.json: range {}", u.key);
            let Some(fmt) = self.format(&u.format) else {
                return bad(format!("{at}: unknown format {}", u.format));
            };
            for l in &u.layouts {
                if fmt.layout(l).is_none() {
                    return bad(format!("{at}: format {} has no layout {l}", u.format));
                }
            }
            for k in &u.regions {
                if self.region(k).is_none() {
                    return bad(format!("{at}: unknown region {k}"));
                }
            }
            if let Some(k) = &u.field {
                if self.field(k).is_none() {
                    return bad(format!("{at}: unknown field {k}"));
                }
            }
            if let Some(n) = u.size {
                if u.values_seen.iter().any(|v| v.len() != 2 * n) {
                    return bad(format!("{at}: a value of values_seen is not {n} bytes"));
                }
            }
        }
        for r in &self.check_rules {
            for k in &r.formats {
                if self.format(k).is_none() {
                    return bad(format!("check.json: rule {}: unknown format {k}", r.key));
                }
            }
        }
        for f in &self.fields {
            let Some(rec) = self.record(&f.record) else {
                return bad(format!("field {}: unknown record {}", f.key, f.record));
            };
            if !rec.variable && !f.derived && f.offset + f.size > rec.size {
                return bad(format!(
                    "field {} ends at byte {}, the record {} has {}",
                    f.key,
                    f.offset + f.size,
                    rec.key,
                    rec.size
                ));
            }
            if let Some(el) = &f.element {
                if self.record(el).is_none() {
                    return bad(format!("field {}: unknown element record {el}", f.key));
                }
            }
            if let Some(e) = &f.enum_key {
                if self.enumeration(e).is_none() {
                    return bad(format!("field {}: unknown enum {e}", f.key));
                }
            }
            self.check_value_select(f)?;
            if let Some(u) = &f.union {
                if f.ty != "union" {
                    return bad(format!(
                        "field {}: union data on a field of type {}",
                        f.key, f.ty
                    ));
                }
                match self.field(&u.tag) {
                    Some(t) if t.record == f.record => {}
                    _ => {
                        return bad(format!(
                            "field {}: tag {} is not a field of the same record",
                            f.key, u.tag
                        ))
                    }
                }
                for c in &u.cases {
                    match self.record(&c.record) {
                        None => {
                            return bad(format!("field {}: unknown record {}", f.key, c.record))
                        }
                        Some(r) if r.size > f.size => {
                            return bad(format!(
                                "field {}: record {} ({} bytes) does not fit the union ({} bytes)",
                                f.key, r.key, r.size, f.size
                            ))
                        }
                        Some(_) => {}
                    }
                }
            } else if f.ty == "union" {
                return bad(format!("field {}: type union without union data", f.key));
            }
            if f.ty == "record" && f.element.is_none() {
                // an opaque record field: reserved bytes, no modelled members
                let refused = [
                    ("doc_key", f.doc_key.is_some()),
                    ("count", f.count.is_some()),
                    ("count_from", f.count_from.is_some()),
                    ("default", f.default.is_some()),
                    ("default_param", f.default_param.is_some()),
                    ("enum", f.enum_key.is_some()),
                    ("mask", f.mask.is_some()),
                ];
                if let Some((name, _)) = refused.iter().find(|(_, set)| *set) {
                    return bad(format!(
                        "field {}: opaque record field (type record without element) does not take {name}",
                        f.key
                    ));
                }
            }
            if let Some(c) = &f.count_from {
                let ok_count = f.count.is_some() && f.ty != "bitmap" && f.ty != "bytes";
                let counter = self.field(c).filter(|t| t.record == f.record);
                if !ok_count || counter.is_none_or(|t| t.doc_key.is_some()) {
                    return bad(format!(
                        "field {}: count_from {c} needs a counted field and an integer field of the same record without a doc_key",
                        f.key
                    ));
                }
            }
            if f.empty_text.is_some()
                && !matches!(f.ty.as_str(), "ascii" | "utf8" | "utf16le" | "utf16be")
            {
                return bad(format!(
                    "field {}: empty_text on a field that is not text",
                    f.key
                ));
            }
        }
        Ok(())
    }

    /// The target format and the target field keys of every conversion rule exist; the last key of `to_path` is the
    /// `doc_key` of the target field; a refuse entry names a note code.
    fn check_conversions(&self) -> Result<()> {
        for r in &self.conversions {
            let bad = |m: String| Err(Error::Spec(format!("conversion.json: rule {}: {m}", r.key)));
            if self.format(&r.target).is_none() {
                return bad(format!("unknown target format {}", r.target));
            }
            for m in &r.fields {
                let Some(f) = self.field(&m.to) else {
                    return bad(format!("unknown target field {}", m.to));
                };
                let last = m.to_path.rsplit('.').next().unwrap_or_default();
                if f.doc_key.as_deref().is_none_or(|k| k != last) {
                    return bad(format!(
                        "target path {} does not end in the doc_key of field {}",
                        m.to_path, m.to
                    ));
                }
                if let Some(k) = &m.multiply_param {
                    if m.multiply.is_some() {
                        return bad(format!(
                            "mapping to {} has both multiply and multiply_param",
                            m.to
                        ));
                    }
                    if !r.params.iter().any(|p| &p.key == k) {
                        return bad(format!("multiply_param {k} names no param of the rule"));
                    }
                }
            }
            self.check_conversion_parts(r)?;
            for (i, p) in r.params.iter().enumerate() {
                if r.params[..i].iter().any(|o| o.key == p.key) {
                    return bad(format!("param {} is declared twice", p.key));
                }
                if p.ty != "integer" {
                    return bad(format!("param {}: type {} is not integer", p.key, p.ty));
                }
                if p.min.zip(p.max).is_some_and(|(a, b)| a > b) {
                    return bad(format!("param {}: min is greater than max", p.key));
                }
                if !r
                    .fields
                    .iter()
                    .any(|m| m.multiply_param.as_deref() == Some(&p.key))
                {
                    return bad(format!("param {} is used by no mapping", p.key));
                }
            }
        }
        Ok(())
    }

    /// Does the target field `f` accept the document value `v` (a constant or a fixed entry value)?
    /// The `unset_value` of the field is accepted also outside its range. A field of a pack type that the spec cannot
    /// judge is left to the pack.
    ///
    /// It accepts every form that a document can hold for the field (the forms of the generated document schema):
    /// an array of single values for a counted field, the `zero_value`, the `unset_value`, a number on the half step,
    /// text as a string, `{"hex": ...}` or null (with `empty_text`), an enum name or code, and the enum names of the
    /// cases of a `value_select`.
    fn accepts(&self, f: &Field, v: &Value) -> bool {
        let counted =
            f.count.is_some_and(|n| n >= 1) && !matches!(f.ty.as_str(), "bitmap" | "bytes");
        if counted {
            let n = f.count.unwrap_or(0);
            return match v.as_array() {
                Some(a) => a.len() <= n && a.iter().all(|e| self.accepts_one(f, e)),
                None => false,
            };
        }
        self.accepts_one(f, v)
    }

    /// Does the field accept `v` as one element?
    fn accepts_one(&self, f: &Field, v: &Value) -> bool {
        if f.unset_value.is_some() && v.as_i64() == f.unset_value {
            return true;
        }
        let in_range = |v: &Value| match (f.scale.as_ref(), v) {
            (Some(Scale::Half), Value::Number(n)) => n.as_f64().is_some_and(|x| {
                // value minus bias must be a multiple of the scale 0.5
                let d = (x - f.bias.unwrap_or(0) as f64) * 2.0;
                f.inside_range(x) && (d - d.round()).abs() < 1e-9
            }),
            (scale, Value::Number(n)) => n.as_i64().is_some_and(|x| {
                let step = match scale {
                    Some(Scale::Int(s)) => *s,
                    _ => 1,
                };
                let exact = x
                    .checked_sub(f.bias.unwrap_or(0))
                    .is_some_and(|d| step != 0 && d % step == 0);
                exact && f.inside_range(x as f64)
            }),
            _ => false,
        };
        let numeric = |t: &str| {
            matches!(t, "bits" | "bcd_le" | "bcd_be")
                || crate::container::int_type_width(t).is_some()
        };
        if numeric(&f.ty) {
            if f.zero_value
                .as_deref()
                .is_some_and(|z| v.as_str() == Some(z))
            {
                return true;
            }
            if let Some(n) = v.as_str() {
                let in_enum = f
                    .enum_key
                    .as_deref()
                    .is_some_and(|e| self.enum_code(e, n).is_some());
                let in_case = f.value_select.as_ref().is_some_and(|vs| {
                    vs.cases.iter().any(|c| {
                        c.enum_key
                            .as_deref()
                            .is_some_and(|e| self.enum_code(e, n).is_some())
                    })
                });
                return in_enum || in_case;
            }
            return in_range(v);
        }
        if let Some(e) = f.enum_key.as_deref() {
            // an enum name is accepted; any other form follows the type of the field below (a number type
            // returned above)
            if v.as_str().is_some_and(|n| self.enum_code(e, n).is_some()) || in_range(v) {
                return true;
            }
        }
        match f.ty.as_str() {
            "ascii" | "utf8" | "utf16le" | "utf16be" => match v {
                Value::String(_) => true,
                Value::Null => f.empty_text.is_some(),
                Value::Object(o) => {
                    o.len() == 1 && o.get("hex").and_then(Value::as_str).is_some_and(is_hex)
                }
                _ => false,
            },
            "flag" => v.is_boolean(),
            "bytes" => v.as_str().is_some_and(is_hex),
            _ => true,
        }
    }

    /// The target list that the rule line `from` of source list `list` write to (`None`: none, or more than one).
    pub fn conversion_target_list(&self, r: &ConversionRule, list: &str) -> Option<String> {
        let prefix = format!("{list}[]");
        let mut found: Vec<&str> = r
            .fields
            .iter()
            .filter(|m| m.from.starts_with(&prefix))
            .filter_map(|m| m.to_path.split_once("[]").map(|(l, _)| l))
            .collect();
        found.sort_unstable();
        found.dedup();
        (found.len() == 1).then(|| found[0].to_owned())
    }

    /// `record` and its sub-records.
    fn record_tree<'a>(&'a self, record: &'a str, out: &mut Vec<&'a str>) {
        if out.contains(&record) {
            return;
        }
        out.push(record);
        for f in self.fields_of(record) {
            if let (true, Some(el)) = (f.ty == "record", f.element.as_deref()) {
                self.record_tree(el, out);
            }
        }
    }

    /// The record of the target list `list` of rule `r`: the record of the counted region of the target format that
    /// holds the fields the rule writes into `list[]`. `None`: no such region, or more than one.
    pub fn conversion_list_record(&self, r: &ConversionRule, list: &str) -> Option<&str> {
        let prefix = format!("{list}[]");
        let paths = r
            .fields
            .iter()
            .map(|m| (&m.to, &m.to_path))
            .chain(r.calculated.iter().map(|c| (&c.to, &c.to_path)))
            .chain(r.constants.iter().map(|c| (&c.to, &c.to_path)))
            .filter(|(_, p)| p.starts_with(&prefix));
        let mut found: Vec<&str> = Vec::new();
        for (to, _) in paths {
            let Some(f) = self.field(to) else { continue };
            for g in self
                .regions
                .iter()
                .filter(|g| g.format == r.target && g.count.is_some())
            {
                let Some(rec) = g.record.as_deref() else {
                    continue;
                };
                let mut tree = Vec::new();
                self.record_tree(rec, &mut tree);
                if tree.contains(&f.record.as_str()) && !found.contains(&rec) {
                    found.push(rec);
                }
            }
        }
        (found.len() == 1).then(|| found[0])
    }

    /// The fields of the record of the target list `list` of rule `r`, and of its sub-records (derived fields
    /// included). When no counted region names the record, the records of the fields that the rule writes into the
    /// list stand for it. They never come from another list.
    pub fn conversion_list_fields<'a>(
        &'a self,
        r: &'a ConversionRule,
        list: &str,
    ) -> Vec<&'a Field> {
        let mut tree = Vec::new();
        match self.conversion_list_record(r, list) {
            Some(rec) => self.record_tree(rec, &mut tree),
            None => {
                let prefix = format!("{list}[]");
                let lines = r
                    .fields
                    .iter()
                    .map(|m| (&m.to, &m.to_path))
                    .chain(r.calculated.iter().map(|c| (&c.to, &c.to_path)))
                    .chain(r.constants.iter().map(|c| (&c.to, &c.to_path)))
                    .filter(|(_, p)| p.starts_with(&prefix));
                for (to, _) in lines {
                    if let Some(f) = self.field(to) {
                        self.record_tree(&f.record, &mut tree);
                    }
                }
            }
        }
        tree.into_iter()
            .flat_map(|rec| self.fields_of(rec))
            .collect()
    }

    /// The new parts of a conversion rule (schema 1.1.0) are consistent. A message names the rule and the property,
    /// never a value of the rule.
    fn check_conversion_parts(&self, r: &ConversionRule) -> Result<()> {
        let bad = |m: String| Err(Error::Spec(format!("conversion.json: rule {}: {m}", r.key)));
        let doc_key_known =
            |k: &str| k == "index" || self.fields.iter().any(|f| f.doc_key.as_deref() == Some(k));
        let target_field = |to: &str, to_path: &str, what: &str| -> Result<&Field> {
            let Some(f) = self.field(to) else {
                return Err(Error::Spec(format!(
                    "conversion.json: rule {}: {what}: unknown target field {to}",
                    r.key
                )));
            };
            let last = to_path.rsplit('.').next().unwrap_or_default();
            if f.doc_key.as_deref().is_none_or(|k| k != last) {
                return Err(Error::Spec(format!(
                    "conversion.json: rule {}: {what}: target path {to_path} does not end in the doc_key of field {to}",
                    r.key
                )));
            }
            Ok(f)
        };
        for (i, f) in r.filters.iter().enumerate() {
            let kinds = usize::from(f.equals.is_some())
                + usize::from(f.accept.is_some())
                + usize::from(f.min.is_some() || f.max.is_some());
            if kinds != 1 {
                return bad(format!(
                    "filters[{i}]: exactly one of equals, in, or min and max"
                ));
            }
            if f.min.zip(f.max).is_some_and(|(a, b)| a > b) {
                return bad(format!("filters[{i}]: min is greater than max"));
            }
        }
        for m in &r.fields {
            let f = self.field(&m.to);
            if let Some(fb) = &m.enum_fallback {
                let ok = f
                    .and_then(|f| f.enum_key.as_deref())
                    .is_some_and(|e| self.enum_code(e, fb).is_some());
                if !ok {
                    return bad(format!(
                        "mapping to {}: enum_fallback is not a value of the target enum",
                        m.to
                    ));
                }
            }
            if let Some(t) = &m.text {
                if t.charset.as_deref().is_some_and(str::is_empty) {
                    return bad(format!("mapping to {}: text.charset is empty", m.to));
                }
                let text = f.is_some_and(|f| {
                    f.enum_key.is_none()
                        && matches!(f.ty.as_str(), "ascii" | "utf8" | "utf16le" | "utf16be")
                });
                if !text {
                    return bad(format!(
                        "mapping to {}: text applies to a text field only",
                        m.to
                    ));
                }
            }
        }
        let mut lists: Vec<&str> = Vec::new();
        for n in &r.number_map {
            if lists.contains(&n.list.as_str()) {
                return bad(format!("number_map: two maps for the list {}", n.list));
            }
            lists.push(&n.list);
            if self.conversion_target_list(r, &n.list).is_none() {
                return bad(format!(
                    "number_map {}: no rule line, or lines of several target lists, write from this list",
                    n.list
                ));
            }
            if !doc_key_known(&n.target_key) {
                return bad(format!(
                    "number_map {}: target_key {} is no key of a target field",
                    n.list, n.target_key
                ));
            }
            if n.ranges.iter().any(|g| g.count < 1) {
                return bad(format!(
                    "number_map {}: a range has a count below 1",
                    n.list
                ));
            }
            let fits = |a: i64, c: i64| i128::from(a) + i128::from(c) <= i128::from(i64::MAX);
            if n.ranges
                .iter()
                .any(|g| !fits(g.from, g.count) || !fits(g.to, g.count))
            {
                return bad(format!(
                    "number_map {}: a range ends beyond the 64-bit integers",
                    n.list
                ));
            }
            let span = |a: i64, c: i64| (i128::from(a), i128::from(a) + i128::from(c));
            for (i, a) in n.ranges.iter().enumerate() {
                for b in &n.ranges[..i] {
                    let (sa, sb) = (span(a.from, a.count), span(b.from, b.count));
                    if sa.0 < sb.1 && sb.0 < sa.1 {
                        return bad(format!(
                            "number_map {}: ranges overlap in the source numbers",
                            n.list
                        ));
                    }
                    let (ta, tb) = (span(a.to, a.count), span(b.to, b.count));
                    if ta.0 < tb.1 && tb.0 < ta.1 {
                        return bad(format!(
                            "number_map {}: ranges overlap in the target numbers",
                            n.list
                        ));
                    }
                }
            }
        }
        for c in &r.constants {
            let f = target_field(&c.to, &c.to_path, "constants")?;
            if !self.accepts(f, &c.value) {
                return bad(format!(
                    "constants: the value at {} is not accepted by field {}",
                    c.to_path, c.to
                ));
            }
        }
        for c in &r.calculated {
            let f = target_field(&c.to, &c.to_path, "calculated")?;
            let numeric = f.enum_key.is_none()
                && !matches!(
                    f.ty.as_str(),
                    "ascii"
                        | "utf8"
                        | "utf16le"
                        | "utf16be"
                        | "flag"
                        | "bitmap"
                        | "bytes"
                        | "record"
                );
            if !numeric {
                return bad(format!("calculated: field {} is not an integer", c.to));
            }
            let mut paths: Vec<&str> = Vec::new();
            for s in &c.sources {
                paths.push(&s.from);
                paths.extend(s.sign_by.as_deref());
                for o in [&s.plus, &s.minus].into_iter().flatten() {
                    if let Operand::Path(p) = o {
                        paths.push(p);
                    }
                }
            }
            let lists: BTreeSet<&str> = paths
                .iter()
                .filter_map(|p| p.split_once("[]").map(|(l, _)| l))
                .collect();
            if lists.len() > 1 {
                return bad(format!(
                    "calculated: the list operands of {} are not all in the same list",
                    c.to
                ));
            }
            if let Some(list) = lists.iter().next() {
                let first_in = c
                    .sources
                    .first()
                    .is_some_and(|s| s.from.split_once("[]").is_some_and(|(l, _)| l == *list));
                if !first_in {
                    return bad(format!(
                        "calculated: the first source of {} is not in the list of its other operands",
                        c.to
                    ));
                }
            }
            if !lists.is_empty() && !c.to_path.contains("[]") {
                return bad(format!(
                    "calculated: {} has a list source and a target path outside a list",
                    c.to
                ));
            }
        }
        for (i, e) in r.fixed_entries.iter().enumerate() {
            let key = r
                .number_map
                .iter()
                .find(|n| {
                    self.conversion_target_list(r, &n.list).as_deref() == Some(e.list.as_str())
                })
                .map(|n| n.target_key.as_str());
            let Some(key) = key else {
                return bad(format!(
                    "fixed_entries: the list {} has no number map that writes to it",
                    e.list
                ));
            };
            if e.entry.get(key).and_then(Value::as_i64).is_none() {
                return bad(format!(
                    "fixed_entries {}: the entry has no integer at {key}",
                    e.list
                ));
            }
            let fields = self.conversion_list_fields(r, &e.list);
            if let Some(obj) = e.entry.as_object() {
                for (k, v) in obj {
                    if k == "index" {
                        if v.as_i64().is_none() {
                            return bad(format!(
                                "fixed_entries {}: the value at {k} is not an integer",
                                e.list
                            ));
                        }
                        continue;
                    }
                    // A key without a spec field goes to the pack's import: the pack may add keys of its own.
                    // The fields of a named sub-record have their keys inside it: a top-level key is not theirs.
                    let named: Vec<&str> = fields
                        .iter()
                        .filter(|f| f.ty == "record" && f.doc_key.is_some())
                        .filter_map(|f| f.element.as_deref())
                        .collect();
                    let mut own = fields
                        .iter()
                        .filter(|f| f.doc_key.as_deref() == Some(k))
                        .filter(|f| !named.contains(&f.record.as_str()))
                        .peekable();
                    let Some(first) = own.peek().copied() else {
                        continue;
                    };
                    // the parts of one text share the key: a text is the value of all parts
                    let parts =
                        own.clone().count() > 1 && own.clone().all(|f| f.doc_part.is_some());
                    if parts && v.is_string() {
                        continue;
                    }
                    if !own.any(|f| self.accepts(f, v)) {
                        return bad(format!(
                            "fixed_entries {}: the value at {k} is not accepted by field {}",
                            e.list, first.key
                        ));
                    }
                }
            }
            let number = e.entry.get(key).and_then(Value::as_i64);
            if r.fixed_entries
                .iter()
                .take(i)
                .any(|o| o.list == e.list && o.entry.get(key).and_then(Value::as_i64) == number)
            {
                return bad(format!(
                    "fixed_entries {}: two entries have the same number",
                    e.list
                ));
            }
        }
        Ok(())
    }

    fn build_plans(&mut self) -> Result<()> {
        let mut plan: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, f) in self.fields.iter().enumerate().filter(|(_, f)| !f.derived) {
            plan.entry(f.record.clone()).or_default().push(i);
        }
        for list in plan.values_mut() {
            list.sort_by_key(|&i| {
                let f = &self.fields[i];
                (
                    f.offset,
                    std::cmp::Reverse(mask_of(f).ok().flatten().unwrap_or(0xFF)),
                )
            });
        }
        // masks must parse before the residual is built
        for f in &self.fields {
            mask_of(f)?;
        }
        self.plan_ix = plan;
        let mut residual = HashMap::new();
        for r in &self.records {
            let mut covered = vec![0u8; r.size];
            self.cover(&r.key, 0, &mut covered)?;
            residual.insert(r.key.clone(), covered.iter().map(|m| !m).collect());
        }
        self.residual = residual;
        Ok(())
    }

    /// Mark the bits that decoded fields of `record` (sub-records included) cover, at `base`. A union field is
    /// covered as a whole: it keeps its own undecoded bits (the codec writes them into the value).
    fn cover(&self, record: &str, base: usize, covered: &mut [u8]) -> Result<()> {
        for f in self.record_fields(record) {
            if f.ty == "record" {
                let el = f.element.as_deref().unwrap_or_default();
                let size = self.record(el).map_or(0, |r| r.size);
                for i in 0..f.count.unwrap_or(1) {
                    self.cover(el, base + f.offset + i * size, covered)?;
                }
            } else if f.kind == "decoded" {
                let at = base + f.offset;
                match (mask_of(f)?, f.ty == "union") {
                    (Some(m), false) => {
                        if let Some(b) = covered.get_mut(at) {
                            *b |= (m & 0xFF) as u8;
                        }
                    }
                    _ => {
                        for b in covered.iter_mut().skip(at).take(f.size) {
                            *b = 0xFF;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// The regions of every fixed-size layout tile it without a gap or an overlap (top-level regions only); a layout
    /// that is `variable` must not be listed with a region that ends beyond nothing, so only the start is checked.
    fn check_tiling(&self) -> Result<()> {
        for fmt in &self.formats {
            for lay in &fmt.layouts {
                let mut top: Vec<&Region> = self
                    .regions_of(&fmt.key, &lay.name)
                    .filter(|r| r.parent.is_none())
                    .collect();
                if top.is_empty() {
                    if lay.variable {
                        continue;
                    }
                    return Err(Error::Spec(format!(
                        "format {} layout {} has no regions (only a variable layout may have none: the pack supplies them)",
                        fmt.key, lay.name
                    )));
                }
                top.sort_by_key(|r| r.offset);
                let mut at = 0;
                for r in top {
                    if r.offset != at {
                        return Err(Error::Spec(format!(
                            "format {} layout {}: the regions have a gap or overlap before {} (offset {}, expected {at})",
                            fmt.key, lay.name, r.key, r.offset
                        )));
                    }
                    at += r.size;
                }
                if !lay.variable && at != lay.size {
                    return Err(Error::Spec(format!(
                        "format {} layout {}: the regions end at {at}, the layout has {} bytes",
                        fmt.key, lay.name, lay.size
                    )));
                }
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------------------------------------ lookups

    pub fn format(&self, key: &str) -> Option<&FormatDef> {
        self.format_ix.get(key).map(|&i| &self.formats[i])
    }

    pub fn region(&self, key: &str) -> Option<&Region> {
        self.region_ix.get(key).map(|&i| &self.regions[i])
    }

    pub fn record(&self, key: &str) -> Option<&Record> {
        self.record_ix.get(key).map(|&i| &self.records[i])
    }

    pub fn field(&self, key: &str) -> Option<&Field> {
        self.field_ix.get(key).map(|&i| &self.fields[i])
    }

    pub fn enumeration(&self, key: &str) -> Option<&Enum> {
        self.enum_ix.get(key).map(|&i| &self.enums[i])
    }

    /// The `fill` byte of a region and its `0xNN` text (`None` for a region without one), for a build from defaults.
    pub fn region_fill(&self, key: &str) -> Option<(u8, &str)> {
        let text = self.fills.get(key)?;
        let byte = u8::from_str_radix(text.trim_start_matches("0x"), 16).ok()?;
        Some((byte, text.as_str()))
    }

    pub fn conversion(&self, key: &str) -> Option<&ConversionRule> {
        self.conversions.iter().find(|r| r.key == key)
    }

    pub fn check_rule(&self, key: &str) -> Option<&CheckRule> {
        self.rule_ix.get(key).map(|&i| &self.check_rules[i])
    }

    /// A dictionary file of the pack as JSON, by file name (`fields.json`, or a file of the pack's own).
    pub fn dictionary(&self, name: &str) -> Result<&Value> {
        self.raw
            .get(name)
            .ok_or_else(|| Error::Request(format!("no dictionary file {name:?}")))
    }

    /// The names of the dictionary files of the spec.
    pub fn dictionary_names(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.raw.keys().copied()
    }

    /// Regions of `format` valid in `layout`, in spec order.
    pub fn regions_of<'a>(
        &'a self,
        format: &'a str,
        layout: &'a str,
    ) -> impl Iterator<Item = &'a Region> {
        self.regions
            .iter()
            .filter(move |r| r.format == format && r.layouts.iter().any(|l| l == layout))
    }

    /// The non-derived fields of a record, ordered by offset (empty for an unknown record).
    pub fn record_fields(&self, record: &str) -> Vec<&Field> {
        self.plan_ix
            .get(record)
            .map_or_else(Vec::new, |v| v.iter().map(|&i| &self.fields[i]).collect())
    }

    /// Fields of a record in spec order, derived ones included.
    pub fn fields_of<'a>(&'a self, record: &'a str) -> impl Iterator<Item = &'a Field> {
        self.fields.iter().filter(move |f| f.record == record)
    }

    /// The code of the value `name` of enum `key`.
    pub fn enum_code(&self, key: &str, name: &str) -> Option<i64> {
        self.enum_by_name.get(key)?.get(name).copied()
    }

    /// The name of the value `code` of enum `key`.
    pub fn enum_name(&self, key: &str, code: i64) -> Option<&str> {
        self.enum_by_value.get(key)?.get(&code).map(String::as_str)
    }

    /// Per byte of the record, the bits that no decoded field covers.
    pub fn residual_mask(&self, record: &str) -> Option<&[u8]> {
        self.residual.get(record).map(Vec::as_slice)
    }

    /// A rule of `normalisation.json` by key.
    pub fn normalisation_rule(&self, key: &str) -> Option<&Value> {
        self.normalisation
            .get("rules")?
            .as_array()?
            .iter()
            .find(|r| r.get("key").and_then(Value::as_str) == Some(key))
    }

    /// All rules of `normalisation.json` whose `rule` kind is `kind`.
    pub fn normalisation_rules_of_kind<'a>(
        &'a self,
        kind: &'a str,
    ) -> impl Iterator<Item = &'a Value> {
        self.normalisation
            .get("rules")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(move |r| r.get("rule").and_then(Value::as_str) == Some(kind))
    }

    /// The status of a model code: verified, unverified (listed without `verified`) or unknown (not listed).
    pub fn model_status(&self, code: &str) -> ModelStatus {
        match self.info.models.iter().find(|m| m.code == code) {
            Some(m) if m.verified => ModelStatus::Verified,
            Some(_) => ModelStatus::Unverified,
            None => ModelStatus::Unknown,
        }
    }

    /// The names of the field types the spec uses that are not in `known` (the codec's built-in types plus the
    /// types a pack registers), sorted and without repeats. The kit's spec check fails when this is not empty.
    pub fn unknown_field_types(&self, known: impl Fn(&str) -> bool) -> Vec<&str> {
        let mut v: Vec<&str> = self
            .fields
            .iter()
            .map(|f| f.ty.as_str())
            .filter(|t| !known(t))
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    }
}

/// Build a [`Spec`] from files that `include_str!` embeds at compile time. The result is a `Result<Spec>`; a pack
/// keeps the value in a `OnceLock`.
///
/// The directory is any expression that the compiler evaluates to a string while it expands macros. Two forms:
///
/// * A literal, relative to the file that calls the macro:
///   `embed_spec!("path/to/dir", ["fields.json", "version.json"])`.
/// * `env!` and `concat!` of these, for files that the pack's build script wrote, for example into a folder of
///   `OUT_DIR` (an absolute path), or a path the build script passed on with `cargo:rustc-env`:
///   `embed_spec!(concat!(env!("OUT_DIR"), "/spec"), ["fields.json", "version.json"])`. `env!` is resolved for the
///   crate that calls the macro.
///
/// A missing file stops the build. A value known only at run time is no directory; it does not compile:
///
/// ```compile_fail
/// let dir = String::from("spec");
/// let _ = rigpack_spec::embed_spec!(dir, ["fields.json", "version.json"]);
/// ```
#[macro_export]
macro_rules! embed_spec {
    ($dir:expr, [$($file:literal),+ $(,)?]) => {{
        const FILES: &[(&str, &str)] = &[$(($file, include_str!(concat!($dir, "/", $file)))),+];
        $crate::Spec::new(FILES)
    }};
}
