//! The generated document schema of a pack's format (ADR 0033 WP6, capability F38) and the validation of an export
//! against it.
//!
//! The schema is JSON Schema draft 2020-12, built at run time from the dictionaries the pack has loaded. It is never
//! committed. Every `$ref` of it points into itself. Two calls with the same pack, format, mode and layout give the same
//! bytes. The helpers here ([`record_obj`], [`region_sections`], [`document`], [`merge_layouts`]) are public so that a
//! pack's [`Format::document_schema`] can put its document together from its own dictionary entries; none of them
//! takes a hand-written field, type or enum.
//!
//! A violation names the path, the keyword and facts of the schema. It never repeats a value of the validated
//! document (SPEC R20), so a secret cannot leak through it.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Map, Value};

use rigpack_spec::validate::{unsupported_keywords, violations_of};
use rigpack_spec::{Error, Field, Region, Result, Scale, Spec};

use crate::field_type::FieldTypes;
use crate::format::walker::int_shape;
use crate::format::Format;
use crate::pack::{Kit, Pack};

/// The most violations a validation reports.
pub const MAX_VIOLATIONS: usize = 200;

/// What a schema is generated from: a pack's spec and field types, and the export mode.
#[derive(Clone, Copy)]
pub struct SchemaCtx<'a> {
    pub spec: &'a Spec,
    pub types: FieldTypes<'a>,
    pub pack: &'a str,
    pub lossless: bool,
}

// ---------------------------------------------------------------------------------------------- small schemas

/// A string of hex digit pairs.
pub fn hex_string() -> Value {
    json!({"type": "string", "pattern": "^([0-9a-fA-F]{2})*$"})
}

/// A non-negative integer.
pub fn count_schema() -> Value {
    json!({"type": "integer", "minimum": 0})
}

/// A string of any content.
pub fn text_any() -> Value {
    json!({"type": "string"})
}

/// A boolean.
pub fn flag_schema() -> Value {
    json!({"type": "boolean"})
}

/// The marker of a redacted value.
pub fn redacted_schema() -> Value {
    json!({"type": "object", "properties": {"redacted": {"const": true}}, "required": ["redacted"], "additionalProperties": false})
}

/// An array of at most `max` entries of `items`.
pub fn array_of(items: Value, max: usize) -> Value {
    json!({"type": "array", "items": items, "maxItems": max})
}

fn any_of(mut alts: Vec<Value>) -> Value {
    let mut flat = Vec::new();
    for a in alts.drain(..) {
        match a.get("anyOf").and_then(Value::as_array) {
            Some(inner) if a.as_object().is_some_and(|m| m.len() == 1) => {
                flat.extend(inner.clone())
            }
            _ => flat.push(a),
        }
    }
    let mut uniq: Vec<Value> = Vec::new();
    for a in flat {
        if !uniq.contains(&a) {
            uniq.push(a);
        }
    }
    if uniq.len() == 1 {
        uniq.pop().unwrap_or(Value::Null)
    } else {
        json!({ "anyOf": uniq })
    }
}

fn with_secret(f: &Field, schema: Value) -> Value {
    if f.secret {
        any_of(vec![schema, redacted_schema()])
    } else {
        schema
    }
}

/// `schema` with the annotation `key` set (a schema that is not an object stays as it is).
fn annotate(schema: &mut Value, key: &str, value: Value) {
    if let Value::Object(m) = schema {
        m.insert(key.to_owned(), value);
    }
}

// ---------------------------------------------------------------------------------------------- objects

enum Node {
    Leaf { schema: Value, required: bool },
    Branch(Obj),
}

/// The properties of one object of a document, built up key by key. A dotted key (`a.b`) nests, as the codec's
/// `set_path` does.
#[derive(Default)]
pub struct Obj {
    nodes: BTreeMap<String, Node>,
}

impl Obj {
    pub fn new() -> Self {
        Obj::default()
    }

    /// Add the property at the dotted `path`.
    pub fn insert(&mut self, path: &str, schema: Value, required: bool) {
        match path.split_once('.') {
            None => {
                self.nodes
                    .insert(path.to_owned(), Node::Leaf { schema, required });
            }
            Some((head, rest)) => {
                let node = self
                    .nodes
                    .entry(head.to_owned())
                    .or_insert_with(|| Node::Branch(Obj::new()));
                if let Node::Branch(b) = node {
                    b.insert(rest, schema, required);
                }
            }
        }
    }

    /// Add an object that is built already.
    pub fn insert_obj(&mut self, key: &str, obj: Obj) {
        self.nodes.insert(key.to_owned(), Node::Branch(obj));
    }

    /// Merge the properties of `other` in (two records of one section): a key of both is replaced by `other`'s, two
    /// objects are merged.
    pub fn merge(&mut self, other: Obj) {
        for (k, n) in other.nodes {
            match (self.nodes.get_mut(&k), n) {
                (Some(Node::Branch(a)), Node::Branch(b)) => a.merge(b),
                (_, n) => {
                    self.nodes.insert(k, n);
                }
            }
        }
    }

    /// Make every key optional: a record whose size is found at run time may be shorter than its spec, and then holds
    /// only the fields that fit.
    pub fn relax(&mut self) {
        for n in self.nodes.values_mut() {
            match n {
                Node::Leaf { required, .. } => *required = false,
                Node::Branch(b) => b.relax(),
            }
        }
    }

    /// Does the object have a required key?
    pub fn has_required(&self) -> bool {
        self.nodes.values().any(|n| match n {
            Node::Leaf { required, .. } => *required,
            Node::Branch(b) => b.has_required(),
        })
    }

    /// Is there a property at the first segment of `key`?
    pub fn has(&self, key: &str) -> bool {
        self.nodes.contains_key(key)
    }

    /// The object schema: closed (`additionalProperties: false`) because the dictionaries describe it completely.
    pub fn schema(&self) -> Value {
        let mut props = Map::new();
        let mut required = Vec::new();
        for (k, n) in &self.nodes {
            match n {
                Node::Leaf {
                    schema,
                    required: r,
                } => {
                    props.insert(k.clone(), schema.clone());
                    if *r {
                        required.push(Value::String(k.clone()));
                    }
                }
                Node::Branch(b) => {
                    props.insert(k.clone(), b.schema());
                    if b.has_required() {
                        required.push(Value::String(k.clone()));
                    }
                }
            }
        }
        let mut m = Map::new();
        m.insert("type".into(), "object".into());
        m.insert("properties".into(), Value::Object(props));
        if !required.is_empty() {
            m.insert("required".into(), Value::Array(required));
        }
        m.insert("additionalProperties".into(), Value::Bool(false));
        Value::Object(m)
    }
}

// ---------------------------------------------------------------------------------------------- field values

/// The schema of a number: `(min, max)` of the raw value to the document value (scale and bias), with the field's
/// `range` (when it has one) taking the place of the bounds of the storage.
fn number_schema(ctx: &SchemaCtx, f: &Field) -> Result<Value> {
    let bad = |m: &str| Error::Spec(format!("{}: {m}", f.key));
    // the raw bounds of the stored value
    let mask = rigpack_spec::mask_of(f)?;
    let (lo, hi): (i128, i128) = if let Some(m) = mask {
        (0, i128::from(m >> m.trailing_zeros()))
    } else if f.ty == "bcd_le" || f.ty == "bcd_be" {
        (
            0,
            10i128.pow(u32::try_from(f.size * 2).map_err(|_| bad("too wide"))?) - 1,
        )
    } else if let Some(s) = int_shape(&f.ty) {
        let bits = s.width * 8;
        if s.signed {
            (-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1)
        } else {
            (0, (1i128 << bits) - 1)
        }
    } else {
        (0, i128::from(u32::MAX))
    };
    let half = f.scale == Some(Scale::Half);
    let scale = match f.scale {
        Some(Scale::Int(n)) => i128::from(n),
        _ => 1,
    };
    let bias = i128::from(f.bias.unwrap_or(0));
    let mut alts: Vec<Value> = Vec::new();
    if let Some(key) = &f.enum_key {
        if let Some(e) = ctx.spec.enumeration(key) {
            let names: Vec<Value> = e.values.iter().map(|v| json!(v.name)).collect();
            if !names.is_empty() {
                alts.push(json!({ "enum": names }));
            }
        }
    }
    // value_select: the names of every case's enum, and the stored range shifted by every case's offset
    let (mut shift_lo, mut shift_hi) = (0i128, 0i128);
    if let Some(vs) = &f.value_select {
        let mut names: Vec<Value> = Vec::new();
        for (i, c) in vs.cases.iter().enumerate() {
            let off = i128::from(c.offset.unwrap_or(0));
            (shift_lo, shift_hi) = if i == 0 {
                (off, off)
            } else {
                (shift_lo.min(off), shift_hi.max(off))
            };
            if let Some(e) = c.enum_key.as_deref().and_then(|k| ctx.spec.enumeration(k)) {
                for v in &e.values {
                    let n = json!(v.name);
                    if !names.contains(&n) {
                        names.push(n);
                    }
                }
            }
        }
        if !names.is_empty() {
            alts.push(json!({ "enum": names }));
        }
    }
    let range_bound = |k: &str| {
        f.range
            .as_ref()
            .and_then(|r| r.get(k))
            .and_then(Value::as_f64)
    };
    let mut num = Map::new();
    if half {
        num.insert("type".into(), "number".into());
        let min = range_bound("min").unwrap_or(lo as f64 / 2.0);
        let max = range_bound("max").unwrap_or(hi as f64 / 2.0);
        num.insert("minimum".into(), json!(min));
        num.insert("maximum".into(), json!(max));
    } else {
        num.insert("type".into(), "integer".into());
        let (a, b) = (lo * scale + bias, hi * scale + bias);
        let (a, b) = (a.min(b) + shift_lo, a.max(b) + shift_hi);
        match range_bound("min") {
            Some(m) => num.insert("minimum".into(), json!(m)),
            None => num.insert(
                "minimum".into(),
                json!(i64::try_from(a).map_err(|_| bad("range"))?),
            ),
        };
        match range_bound("max") {
            Some(m) => num.insert("maximum".into(), json!(m)),
            None => num.insert(
                "maximum".into(),
                json!(i64::try_from(b).unwrap_or(i64::MAX)),
            ),
        };
    }
    alts.push(Value::Object(num));
    if let Some(z) = &f.zero_value {
        alts.push(json!({ "const": z }));
    }
    // the one value outside the range that means not set (ADR 0052)
    if let Some(u) = f.unset_value {
        alts.push(json!({ "const": u }));
    }
    Ok(any_of(alts))
}

fn text_schema(f: &Field) -> Value {
    let width = if f.ty == "utf16le" || f.ty == "utf16be" {
        2
    } else {
        1
    };
    let each = f.count.filter(|n| *n >= 1).map_or(f.size, |n| f.size / n);
    let chars = f.chars.unwrap_or(each / width);
    let mut alts = vec![
        json!({"type": "string", "maxLength": chars}),
        json!({"type": "object", "properties": {"hex": hex_string()}, "required": ["hex"], "additionalProperties": false}),
    ];
    if f.empty_text.is_some() {
        alts.push(json!({"type": "null"}));
    }
    any_of(alts)
}

/// The schema of one element of a field of a built-in or registered type. A field of the types `record` and `union`
/// is described by [`record_obj`].
fn element_schema(ctx: &SchemaCtx, f: &Field) -> Result<Value> {
    Ok(match f.ty.as_str() {
        "flag" => flag_schema(),
        "bitmap" => {
            let bits = f.size * 8;
            json!({"type": "array", "items": {"type": "integer", "minimum": 0, "maximum": bits.saturating_sub(1)}, "maxItems": bits, "uniqueItems": true})
        }
        "bytes" => {
            let mut s = hex_string();
            annotate(&mut s, "maxLength", json!(f.size * 2));
            s
        }
        "ascii" | "utf8" | "utf16le" | "utf16be" => text_schema(f),
        "record" | "union" => json!({}),
        t if t == "bits" || t == "bcd_le" || t == "bcd_be" || int_shape(t).is_some() => {
            number_schema(ctx, f)?
        }
        other => match ctx.types.get(other) {
            Some(t) => t.value_schema(f),
            None => return Err(Error::Spec(format!("{}: unsupported type {other}", f.key))),
        },
    })
}

/// The schema of the document value of field `f`: one element, or an array for a counted field. A secret field also
/// accepts the redaction marker.
pub fn field_value(ctx: &SchemaCtx, f: &Field) -> Result<Value> {
    let mut one = element_schema(ctx, f)?;
    match f.count {
        Some(n) if n >= 1 && f.ty != "bitmap" && f.ty != "bytes" => {
            one = array_of(one, n);
        }
        _ => {}
    }
    Ok(with_secret(f, one))
}

/// The dependency rules and the name reference of the field, as `x-` annotations: they are editability rules and
/// cross-references, not structure.
fn field_notes(ctx: &SchemaCtx, f: &Field, schema: &mut Value) {
    let deps: Vec<Value> = ctx
        .spec
        .dependencies
        .iter()
        .filter(|d| d.field == f.key || d.effects.iter().any(|e| e.target == f.key))
        .map(|d| json!(d.key))
        .collect();
    if !deps.is_empty() {
        annotate(schema, "x-dependencies", Value::Array(deps));
    }
    let refs: Vec<_> = ctx
        .spec
        .references
        .iter()
        .filter(|r| r.field == f.key)
        .collect();
    if refs.iter().any(|r| r.tag.is_some()) {
        let all = refs
            .iter()
            .filter_map(|r| {
                let tag = r.tag.as_ref()?;
                let key = ctx.spec.field(&tag.field)?.doc_key.as_ref()?;
                Some(json!({"key": r.key, "table": r.table, "base": r.base,
                    "tag": {"field": key, "value": tag.value}}))
            })
            .collect();
        annotate(schema, "x-references", Value::Array(all));
    } else if let Some(r) = refs.first() {
        annotate(
            schema,
            "x-reference",
            json!({"key": r.key, "table": r.table, "base": r.base}),
        );
    }
}

/// The reference by name of the field, when it has one: `{index, name}` besides the bare number.
fn named_reference(ctx: &SchemaCtx, f: &Field, base: Value) -> Value {
    let named = ctx
        .spec
        .references
        .iter()
        .any(|r| r.field == f.key && r.name_field.is_some());
    if !named {
        return base;
    }
    let obj = json!({"type": "object", "properties": {"index": {"type": "integer"}, "name": {"type": ["string", "null"]}},
        "required": ["index"], "additionalProperties": false});
    // a counted reference field is an array of references
    match base.get("items") {
        Some(items) if base.get("type") == Some(&json!("array")) => {
            let mut b = base.clone();
            b["items"] = any_of(vec![items.clone(), obj]);
            b
        }
        _ => any_of(vec![base, obj]),
    }
}

/// The keys of the fields that a plain export may leave out: ring and self-index links of a model that regenerates
/// them, and first-characters fields.
fn optional_keys(spec: &Spec, lossless: bool) -> BTreeSet<&str> {
    let mut s = BTreeSet::new();
    // the plain export lists only the live entries of a slot table and leaves out its liveness list (R5.3)
    if !lossless {
        for t in spec
            .tables
            .iter()
            .filter(|t| t.identity == rigpack_spec::Identity::Slot)
        {
            let name = t.live.as_deref().and_then(|l| l.rsplit('.').next());
            for f in spec
                .fields
                .iter()
                .filter(|f| f.ty == "bitmap" && f.doc_key.as_deref() == name)
            {
                s.insert(f.key.as_str());
            }
        }
    }
    for r in &spec.regions {
        if let Some(l) = &r.links {
            if let Some(ring) = &l.ring {
                s.insert(ring.next.as_str());
                s.insert(ring.previous.as_str());
            }
            if let Some(i) = &l.self_index {
                s.insert(i.as_str());
            }
        }
    }
    for f in &spec.fields {
        if f.text_copy.is_some() {
            s.insert(f.key.as_str());
        }
    }
    s
}

fn is_seed(spec: &Spec, f: &Field) -> bool {
    spec.masks.iter().any(|m| m.seed == f.key)
}

/// The properties of a record's fields as a document carries them. In a plain document the seed of a masked field is
/// left out; a lossless document carries it as hex. In a lossless document every record may hold `unknown_hex`.
pub fn record_obj(ctx: &SchemaCtx, record: &str) -> Result<Obj> {
    let mut obj = Obj::new();
    let optional = optional_keys(ctx.spec, ctx.lossless);
    // keys that are the parts of one string
    let mut parts: BTreeSet<String> = BTreeSet::new();
    for f in ctx.spec.record_fields(record) {
        if f.ty == "record" {
            // a record field without element is opaque: its bytes are undecoded, the document has no property
            let Some(el) = f.element.as_deref() else {
                continue;
            };
            let inner = record_obj(ctx, el)?;
            match &f.doc_key {
                None => obj.merge(inner),
                Some(k) => {
                    let one = inner.schema();
                    let v = match f.count {
                        Some(n) => array_of(one, n),
                        None => one,
                    };
                    obj.insert(k, v, true);
                    if f.count_from.is_some() {
                        obj.insert(&format!("{k}_tail_hex"), hex_string(), false);
                    }
                }
            }
            continue;
        }
        let Some(k) = &f.doc_key else { continue };
        if is_seed(ctx.spec, f) {
            if ctx.lossless {
                obj.insert(k, hex_string(), false);
            }
            continue;
        }
        if f.ty == "union" {
            let Some(u) = &f.union else { continue };
            let mut alts = vec![
                json!({"type": "object", "properties": {"unknown_hex": hex_string()}, "required": ["unknown_hex"], "additionalProperties": false}),
            ];
            for c in &u.cases {
                let mut case = record_obj(ctx, &c.record)?;
                case.insert("unknown_hex", hex_string(), false);
                alts.push(case.schema());
            }
            obj.insert(k, with_secret(f, any_of(alts)), true);
            continue;
        }
        if f.doc_part.is_some() {
            if parts.insert(k.clone()) {
                obj.insert(k, with_secret(f, text_any()), true);
            }
            continue;
        }
        let mut v = named_reference(ctx, f, field_value(ctx, f)?);
        field_notes(ctx, f, &mut v);
        obj.insert(k, v, !optional.contains(f.key.as_str()));
        if f.count_from.is_some() && f.count.is_some() {
            obj.insert(&format!("{k}_tail_hex"), hex_string(), false);
        }
    }
    if ctx.lossless {
        obj.insert("unknown_hex", hex_string(), false);
    }
    Ok(obj)
}

// ---------------------------------------------------------------------------------------------- regions

/// The default document section of a record: the part of its key after the last dot.
pub fn default_section(record: &str) -> String {
    record.rsplit('.').next().unwrap_or(record).to_owned()
}

/// The sections of a document for the regions of `format` in `layout` (and of the format it embeds): a counted region
/// is an array of at most `count` records, each with its `index`; `section` names the section of a record. A
/// secret region is a marker or its value. The lossless-only list `unknown_hex` of the regions without a record is
/// the job of [`document`].
pub fn region_sections(
    ctx: &SchemaCtx,
    format: &str,
    layout: &str,
    section: &dyn Fn(&str) -> String,
) -> Result<Obj> {
    let mut out = Obj::new();
    let mut formats = vec![format.to_owned()];
    let mut cur = ctx.spec.format(format);
    while let Some(e) = cur.and_then(|d| d.embeds.as_deref()) {
        formats.push(e.to_owned());
        cur = ctx.spec.format(e);
        if formats.len() > 8 {
            break;
        }
    }
    // the embedded format's regions first, so that the outer format's own records win a shared section
    for fmt in formats.iter().rev() {
        let mut regions: Vec<&Region> = ctx.spec.regions_of(fmt, layout).collect();
        regions.sort_by_key(|r| r.offset);
        for r in regions {
            if r.copy_of.is_some() {
                continue;
            }
            let Some(rec) = r.record.as_deref() else {
                continue;
            };
            let sec = section(rec);
            let mut inner = record_obj(ctx, rec)?;
            // a region whose every value is derived adds nothing to a plain document
            let required = inner.has_required();
            let mut value = if let Some(n) = r.count {
                inner.insert("index", count_schema(), true);
                array_of(inner.schema(), n)
            } else {
                // two records of one section merge
                if let Some(Node::Branch(have)) = out.nodes.get_mut(&sec) {
                    have.merge(inner);
                    continue;
                }
                let s = inner.schema();
                if r.secret {
                    out.insert(&sec, any_of(vec![s, redacted_schema()]), required);
                } else {
                    out.insert_obj(&sec, inner);
                }
                continue;
            };
            if r.secret {
                value = any_of(vec![value, redacted_schema()]);
            }
            out.insert(&sec, value, required);
        }
    }
    Ok(out)
}

/// The file-only attribute tables of `format` (schema 0.1.11): each is a list of `{slot, value}` under its `doc_key`,
/// the text at most `max_bytes` long.
pub fn attribute_sections(ctx: &SchemaCtx, format: &str, out: &mut Obj) {
    for a in ctx.spec.attributes.iter().filter(|a| a.format == format) {
        let entry = json!({"type": "object", "properties": {
            "slot": count_schema(), "value": {"type": "string", "maxLength": a.max_bytes}},
            "required": ["slot", "value"], "additionalProperties": false});
        out.insert(
            &a.doc_key,
            json!({"type": "array", "items": entry, "x-attribute": a.key, "x-table": a.table}),
            true,
        );
    }
}

// ---------------------------------------------------------------------------------------------- the document

/// One entry of the lossless `unknown_hex` list.
pub fn unknown_entry_schema() -> Value {
    json!({"type": "object", "properties": {
        "name": {"type": "string"}, "offset": count_schema(), "length": count_schema(),
        "zero": {"const": true}, "sha256": {"type": "string", "pattern": "^[0-9a-f]{64}$"},
        "unknown_hex": hex_string(), "b64z": {"type": "string"}},
        "required": ["name", "offset", "length"], "additionalProperties": false})
}

/// One entry of the lossless `stored_derived` list.
pub fn stored_derived_schema() -> Value {
    json!({"type": "object", "properties": {"region": {"type": "string"}, "offset": count_schema(), "hex": hex_string()},
        "required": ["region", "offset", "hex"], "additionalProperties": false})
}

/// The whole document schema of `format` in `layout`: the base keys, the `sections` (see [`region_sections`]), and in
/// lossless mode the keys only a lossless export adds. A pack that adds document keys of its own passes them as
/// `extra` (path, schema, required).
pub fn document(
    ctx: &SchemaCtx,
    format: &str,
    layout: &str,
    sections: Obj,
    extra: Vec<(String, Value, bool)>,
) -> Result<Value> {
    let mut root = Obj::new();
    root.insert("radio", text_any(), true);
    root.insert("pack", json!({"const": ctx.pack}), true);
    root.insert("layout", json!({"const": layout}), true);
    root.insert("model_code", text_any(), false);
    root.insert("source.format", json!({"const": format}), true);
    root.insert(
        "source.file",
        json!({"type": "object", "properties": {"size": count_schema(), "sha256": {"type": "string", "pattern": "^[0-9a-f]{64}$"}},
            "additionalProperties": false}),
        false,
    );
    root.merge(sections);
    if ctx.lossless {
        root.insert(
            "unknown_hex",
            array_of(unknown_entry_schema(), usize::MAX >> 16),
            false,
        );
        root.insert(
            "stored_derived",
            array_of(stored_derived_schema(), usize::MAX >> 16),
            false,
        );
    }
    for (path, schema, required) in extra {
        root.insert(&path, schema, required);
    }
    let mut s = root.schema();
    let mode = if ctx.lossless { "lossless" } else { "plain" };
    let m = s
        .as_object_mut()
        .ok_or_else(|| Error::Spec("schema".into()))?;
    m.insert(
        "$schema".into(),
        "https://json-schema.org/draft/2020-12/schema".into(),
    );
    m.insert(
        "$id".into(),
        format!(
            "https://rigpack.invalid/generated/{}/{format}/{mode}/{layout}",
            ctx.pack
        )
        .into(),
    );
    m.insert(
        "title".into(),
        format!("{format} ({mode} export, layout {layout})").into(),
    );
    m.insert(
        "x-rigpack".into(),
        json!({"pack": ctx.pack, "format": format, "mode": mode, "layout": layout,
            "spec_version": ctx.spec.info.spec_version}),
    );
    Ok(s)
}

/// The default document schema of a format: the generic generator over its regions, the sections named by
/// [`default_section`].
pub fn generic_document(ctx: &SchemaCtx, format: &str, layout: &str) -> Result<Value> {
    let sections = region_sections(ctx, format, layout, &default_section)?;
    document(ctx, format, layout, sections, Vec::new())
}

// ---------------------------------------------------------------------------------------------- merging layouts

/// The union of two schemas of one place in two layouts: objects merge their properties and keep the keys that both
/// require, arrays take the larger limit, enums and alternatives are united.
pub fn merge_schema(a: &Value, b: &Value) -> Value {
    if a == b {
        return a.clone();
    }
    let (Some(x), Some(y)) = (a.as_object(), b.as_object()) else {
        return any_of(vec![a.clone(), b.clone()]);
    };
    let ty = (x.get("type"), y.get("type"));
    if ty == (Some(&json!("object")), Some(&json!("object")))
        && x.contains_key("properties")
        && y.contains_key("properties")
    {
        let mut out = x.clone();
        let (px, py) = (&x["properties"], &y["properties"]);
        let mut props = Map::new();
        for (k, v) in px.as_object().into_iter().flatten() {
            props.insert(
                k.clone(),
                match py.get(k) {
                    Some(w) => merge_schema(v, w),
                    None => v.clone(),
                },
            );
        }
        for (k, w) in py.as_object().into_iter().flatten() {
            props.entry(k.clone()).or_insert_with(|| w.clone());
        }
        out.insert("properties".into(), Value::Object(props));
        let req = |m: &Map<String, Value>| -> BTreeSet<String> {
            m.get("required")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        };
        let both: Vec<Value> = req(x).intersection(&req(y)).map(|k| json!(k)).collect();
        if both.is_empty() {
            out.remove("required");
        } else {
            out.insert("required".into(), Value::Array(both));
        }
        if x.get("additionalProperties") != y.get("additionalProperties") {
            out.remove("additionalProperties");
        }
        return Value::Object(out);
    }
    if ty == (Some(&json!("array")), Some(&json!("array"))) {
        let mut out = x.clone();
        if let (Some(i), Some(j)) = (x.get("items"), y.get("items")) {
            out.insert("items".into(), merge_schema(i, j));
        }
        match (
            x.get("maxItems").and_then(Value::as_u64),
            y.get("maxItems").and_then(Value::as_u64),
        ) {
            (Some(p), Some(q)) => {
                out.insert("maxItems".into(), json!(p.max(q)));
            }
            _ => {
                out.remove("maxItems");
            }
        }
        return Value::Object(out);
    }
    if x.len() == 1 && y.len() == 1 {
        if let (Some(p), Some(q)) = (
            x.get("enum").and_then(Value::as_array),
            y.get("enum").and_then(Value::as_array),
        ) {
            let mut all = p.clone();
            for v in q {
                if !all.contains(v) {
                    all.push(v.clone());
                }
            }
            return json!({ "enum": all });
        }
        if let (Some(p), Some(q)) = (x.get("const"), y.get("const")) {
            return json!({ "enum": [p, q] });
        }
    }
    if ty.0 == ty.1 && ty.0 == Some(&json!("integer")) {
        let mut out = x.clone();
        for (k, pick_max) in [("minimum", false), ("maximum", true)] {
            if let (Some(p), Some(q)) = (
                x.get(k).and_then(Value::as_f64),
                y.get(k).and_then(Value::as_f64),
            ) {
                let v = if pick_max { p.max(q) } else { p.min(q) };
                out.insert(k.into(), json!(v as i64));
            }
        }
        return Value::Object(out);
    }
    any_of(vec![a.clone(), b.clone()])
}

/// The merged schema of several layouts: its `x-rigpack.layout` names them all.
pub fn merge_layouts(schemas: Vec<(String, Value)>) -> Result<Value> {
    let names: Vec<Value> = schemas.iter().map(|(n, _)| json!(n)).collect();
    let mut it = schemas.into_iter().map(|(_, s)| s);
    let mut acc = it
        .next()
        .ok_or_else(|| Error::Spec("a format without layouts".into()))?;
    for s in it {
        acc = merge_schema(&acc, &s);
    }
    if let Some(m) = acc.as_object_mut() {
        if let Some(Value::Object(x)) = m.get_mut("x-rigpack") {
            x.insert("layout".into(), Value::Array(names.clone()));
        }
        if let Some(id) = m.get("$id").and_then(Value::as_str) {
            let id = id.rsplit_once('/').map_or(id, |(h, _)| h).to_owned();
            m.insert("$id".into(), format!("{id}/all").into());
        }
        if let Some(t) = m.get("title").and_then(Value::as_str) {
            let t = t.split(", layout").next().unwrap_or(t).to_owned();
            m.insert("title".into(), format!("{t}, all layouts)").into());
        }
    }
    Ok(acc)
}

// ---------------------------------------------------------------------------------------------- the kit

/// What [`Kit::validate_document`] is told besides the document.
#[derive(Debug, Clone, Default)]
pub struct ValidateOptions {
    pub pack: Option<String>,
    pub format: Option<String>,
    pub lossless: bool,
}

impl Kit {
    fn pack_for_format(
        &self,
        pack: Option<&str>,
        format: &str,
    ) -> Result<(&'static dyn Pack, &'static dyn Format)> {
        if let Some(id) = pack {
            if self.pack(id).is_none() {
                return Err(Error::Request(format!("no pack {id:?}")));
            }
        }
        let mut found: Vec<(&'static dyn Pack, &'static dyn Format)> = Vec::new();
        let mut known = false;
        for p in self.packs() {
            if pack.is_some_and(|id| id != p.id()) {
                continue;
            }
            if p.spec().format(format).is_some() {
                known = true;
            }
            for f in p.formats() {
                if f.key() == format {
                    found.push((*p, *f));
                }
            }
        }
        match found.as_slice() {
            [one] => {
                if one.0.spec().format(format).is_some_and(|d| !d.file) {
                    return Err(Error::Unsupported("a document schema of this format"));
                }
                Ok(*one)
            }
            [] if known => Err(Error::Unsupported("a document schema of this format")),
            [] => Err(Error::Request(format!("no format {format:?}"))),
            _ => Err(Error::Request(format!(
                "more than one pack has a format {format}; name the pack"
            ))),
        }
    }

    /// The generated JSON Schema of the documents that `format` exports, in plain or lossless mode. Without `layout`
    /// the schema merges every layout of the format; with one it is the exact schema of that layout.
    pub fn document_schema(
        &self,
        pack: Option<&str>,
        format: &str,
        lossless: bool,
        layout: Option<&str>,
    ) -> Result<Value> {
        let (p, f) = self.pack_for_format(pack, format)?;
        let spec = p.spec();
        let ctx = SchemaCtx {
            spec,
            types: FieldTypes::new(p.field_types()),
            pack: p.id(),
            lossless,
        };
        let def = spec
            .format(format)
            .ok_or_else(|| Error::Request(format!("no format {format:?}")))?;
        let names: Vec<&str> = match layout {
            Some(l) => {
                if def.layout(l).is_none() {
                    return Err(Error::Request(format!(
                        "format {format} has no layout {l:?}"
                    )));
                }
                vec![l]
            }
            None => def.layouts.iter().map(|l| l.name.as_str()).collect(),
        };
        let mut all = Vec::new();
        for l in names {
            all.push((l.to_owned(), f.document_schema(&ctx, l)?));
        }
        if layout.is_some() {
            return Ok(all.remove(0).1);
        }
        merge_layouts(all)
    }

    /// Check a document against the generated schema of its pack and format. The format is `options.format` or
    /// `source.format`, the pack `options.pack` or the document's `pack`, the layout the document's own when the format
    /// declares it. The result is `{valid, pack, format, mode, layout, violations, truncated}`; a violation is `{path,
    /// keyword, message}`, sorted by path and keyword. No message repeats a value of the document.
    pub fn validate_document(&self, doc: &Value, options: &ValidateOptions) -> Result<Value> {
        let format = options
            .format
            .clone()
            .or_else(|| {
                doc.pointer("/source/format")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
            .ok_or_else(|| {
                Error::Document("the document has no source.format and no format was given".into())
            })?;
        let pack = options
            .pack
            .clone()
            .or_else(|| doc.get("pack").and_then(Value::as_str).map(str::to_owned));
        let (p, _) = self.pack_for_format(pack.as_deref(), &format)?;
        let layout = doc
            .get("layout")
            .and_then(Value::as_str)
            .filter(|l| {
                p.spec()
                    .format(&format)
                    .is_some_and(|d| d.layout(l).is_some())
            })
            .map(str::to_owned);
        let schema =
            self.document_schema(Some(p.id()), &format, options.lossless, layout.as_deref())?;
        let mut v = violations_of(&schema, doc);
        v.sort_by(|a, b| (&a.path, a.keyword).cmp(&(&b.path, b.keyword)));
        let truncated = v.len() > MAX_VIOLATIONS;
        v.truncate(MAX_VIOLATIONS);
        Ok(json!({
            "valid": v.is_empty(),
            "pack": p.id(),
            "format": format,
            "mode": if options.lossless { "lossless" } else { "plain" },
            "layout": layout,
            "violations": v.iter().map(|x| json!({"path": x.path, "keyword": x.keyword, "message": x.message})).collect::<Vec<_>>(),
            "truncated": truncated,
        }))
    }
}

/// The keywords of `schema` that the evaluator does not evaluate (empty for every generated schema).
pub fn unevaluated_keywords(schema: &Value) -> Vec<String> {
    unsupported_keywords(schema)
}
