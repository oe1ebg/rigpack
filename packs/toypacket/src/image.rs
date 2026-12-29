//! The image of the made-up TP-1: a header, a directory of tables and the tables. The directory is read at run time:
//! the offset, record size and record count of every table come from the file, so the regions of the image
//! ([`regions`]) and the sizes of the records are known only after the directory has been read. Records are decoded
//! with `Codec::decode_record_sized` and written with `Codec::encode_record_sized`: only the fields that fit the
//! size found in the directory are decoded, the other bytes of a record stay in `unknown_hex`.
//!
//! Every fact (record layouts, table names, table ids) comes from the spec (`fields.json`, `enums.json`); this code
//! only says which section of the document a table goes to.

use serde_json::{json, Map, Value};

use rigpack_codec::doc_schema::{self, SchemaCtx};

use rigpack_codec::format::walker::{
    from_hex, hex, put_stored_at, stored_int, At, Codec, EncodeOptions,
};
use rigpack_codec::secrets::{self, Secrets};
use rigpack_spec::{Error, Region, Result, Spec};

/// Format key of the raw image.
pub const IMAGE: &str = "tp_image";
/// The one layout of both formats.
pub const LAYOUT: &str = "main";
const HEADER: &str = "tp_image.header";
const DIRECTORY: &str = "tp_image.directory";

/// One entry of the directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Offset of the entry in the file.
    pub at: usize,
    /// The id of the table.
    pub id: i64,
    /// The name of the table in `enums.json` (`None` for an id the spec does not name).
    pub table: Option<String>,
    pub offset: usize,
    pub record_size: usize,
    pub count: usize,
}

impl Entry {
    /// Bytes of the table.
    pub fn len(&self) -> usize {
        self.record_size * self.count
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// The header and the directory of an image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    /// The size of the image that its header names.
    pub total: usize,
    pub entries: Vec<Entry>,
    /// Offset of the first byte behind the directory.
    pub dir_end: usize,
}

fn record_size(spec: &Spec, record: &str) -> Result<usize> {
    spec.record(record)
        .map(|r| r.size)
        .ok_or_else(|| Error::Spec(format!("unknown record {record}")))
}

/// The integer of field `key` of the record at `base` of `bytes`.
fn number(spec: &Spec, key: &str, bytes: &[u8], base: usize) -> Result<usize> {
    let f = spec
        .field(key)
        .ok_or_else(|| Error::Spec(format!("unknown field {key}")))?;
    let at = base + f.offset;
    let v = bytes
        .get(at..)
        .map(|b| stored_int(f, b))
        .transpose()?
        .flatten()
        .ok_or_else(|| {
            Error::parse(
                at,
                &f.record,
                format!("{key}: the data ends before the field"),
            )
        })?;
    usize::try_from(v).map_err(|_| Error::parse(at, &f.record, format!("{key}: negative value")))
}

fn put_number(spec: &Spec, key: &str, buf: &mut [u8], base: usize, value: usize) -> Result<()> {
    let f = spec
        .field(key)
        .ok_or_else(|| Error::Spec(format!("unknown field {key}")))?;
    put_stored_at(f, buf, base + f.offset, value as i128)
}

/// The name of table `id` in the table enum.
fn table_name(spec: &Spec, id: i64) -> Option<String> {
    spec.enumeration("tp.table")?
        .values
        .iter()
        .find(|v| v.value == id)
        .map(|v| v.name.clone())
}

/// The record of a table and whether the table is an array (else it holds one record), from the `params` of the
/// format in `fields.json`.
pub fn table_def(spec: &Spec, table: &str) -> Option<(String, bool)> {
    let t = spec.format(IMAGE)?.params.get("tables")?.get(table)?;
    Some((
        t.get("record")?.as_str()?.to_owned(),
        t.get("array")?.as_bool()?,
    ))
}

/// Read the header and the directory. An error names the offset and the region.
pub fn read_layout(spec: &Spec, bytes: &[u8]) -> Result<Layout> {
    let head = record_size(spec, "tp.header")?;
    if bytes.len() < head {
        return Err(Error::parse(
            bytes.len(),
            HEADER,
            "the file ends inside the header",
        ));
    }
    let n = number(spec, "tp.header.table_count", bytes, 0)?;
    let total = number(spec, "tp.header.total_size", bytes, 0)?;
    let esize = record_size(spec, "tp.dir_entry")?;
    let dir_end = head + n * esize;
    if dir_end > bytes.len() {
        return Err(Error::parse(
            bytes.len(),
            DIRECTORY,
            "the file ends inside the directory",
        ));
    }
    let mut entries = Vec::with_capacity(n);
    for i in 0..n {
        let at = head + i * esize;
        let id = number(spec, "tp.dir_entry.table", bytes, at)? as i64;
        entries.push(Entry {
            at,
            id,
            table: table_name(spec, id),
            offset: number(spec, "tp.dir_entry.offset", bytes, at)?,
            record_size: number(spec, "tp.dir_entry.record_size", bytes, at)?,
            count: number(spec, "tp.dir_entry.count", bytes, at)?,
        });
    }
    Ok(Layout {
        total,
        entries,
        dir_end,
    })
}

/// What is wrong with the directory, as (offset in the file, message): an id the spec does not name, a table twice,
/// a record size of zero, a table outside the image, overlapping another or leaving a gap, a table that is not an
/// array with another count than one. At most one problem per entry; when the entries are fine, the tables must
/// end where the image ends.
pub fn problems(spec: &Spec, l: &Layout) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut cursor = l.dir_end;
    let mut seen: Vec<&str> = Vec::new();
    for e in &l.entries {
        let end = e.offset.saturating_add(e.len());
        let problem = match e.table.as_deref() {
            None => Some((e.at, format!("table id {} is not known", e.id))),
            Some(t) if seen.contains(&t) => Some((e.at, format!("table {t} is listed twice"))),
            Some(t) if table_def(spec, t).is_some_and(|(_, array)| !array && e.count != 1) => {
                Some((e.at + 6, format!("table {t} must have exactly one record")))
            }
            Some(_) if e.record_size == 0 => Some((e.at + 4, "the record size is zero".into())),
            Some(_) if end > l.total => Some((e.at + 2, "the table lies outside the image".into())),
            Some(_) if e.offset < cursor => {
                Some((e.at + 2, "the table overlaps the one before".into()))
            }
            Some(_) if e.offset > cursor => Some((e.at + 2, "a gap lies before the table".into())),
            Some(_) => None,
        };
        if let Some(t) = e.table.as_deref() {
            seen.push(t);
        }
        out.extend(problem);
        cursor = cursor.max(end);
    }
    if out.is_empty() && cursor != l.total {
        out.push((
            cursor.min(l.total),
            format!(
                "the tables end at {cursor}, the image has {} bytes",
                l.total
            ),
        ));
    }
    out
}

/// The layout of a file whose directory and size are sound; the first problem is an error.
pub fn sound_layout(spec: &Spec, bytes: &[u8]) -> Result<Layout> {
    let l = read_layout(spec, bytes)?;
    if let Some((at, msg)) = problems(spec, &l).into_iter().next() {
        return Err(Error::parse(at, DIRECTORY, msg));
    }
    if bytes.len() != l.total {
        return Err(Error::parse(
            bytes.len().min(l.total),
            IMAGE,
            format!(
                "the file has {} bytes, the header names {}",
                bytes.len(),
                l.total
            ),
        ));
    }
    Ok(l)
}

fn region(
    key: String,
    offset: usize,
    size: usize,
    record: Option<&str>,
    count: Option<usize>,
    name: &str,
) -> Region {
    // the record is kept whatever its size in the file: the generic accounting, dump and diff walk it by the
    // stride of the region and decode only the fields that fit
    let record = record.map(str::to_owned);
    Region {
        key,
        format: IMAGE.into(),
        layouts: vec![LAYOUT.into()],
        offset,
        size,
        kind: if record.is_some() {
            "decoded"
        } else {
            "unknown"
        }
        .into(),
        name: name.into(),
        record,
        count,
        parent: None,
        raw_in: Vec::new(),
        size_rule: None,
        doc_name: None,
        vendor_name: None,
        copy_of: None,
        secret: false,
        doc_form: None,
        volatile: None,
        record_order: None,
        authority: None,
        copy_transform: None,
        links: None,
        in_use: None,
    }
}

/// The regions of an image found at run time: the header, the directory and one region per table, in file order.
/// They tile the file without a gap or an overlap. A table of no records has no region.
pub fn regions(spec: &Spec, bytes: &[u8]) -> Result<Vec<Region>> {
    let l = sound_layout(spec, bytes)?;
    let head = record_size(spec, "tp.header")?;
    let esize = record_size(spec, "tp.dir_entry")?;
    let mut v = vec![region(
        HEADER.into(),
        0,
        head,
        Some("tp.header"),
        None,
        "Header",
    )];
    if !l.entries.is_empty() {
        let n = l.entries.len();
        let mut r = region(
            DIRECTORY.into(),
            head,
            esize * n,
            Some("tp.dir_entry"),
            Some(n),
            "Directory",
        );
        r.kind = "structure".into();
        v.push(r);
    }
    for e in l.entries.iter().filter(|e| !e.is_empty()) {
        let table = e.table.as_deref().unwrap_or_default();
        let (rec, array) = table_def(spec, table)
            .ok_or_else(|| Error::Spec(format!("table {table}: no definition")))?;
        v.push(region(
            format!("tp_image.{table}"),
            e.offset,
            e.len(),
            Some(&rec),
            array.then_some(e.count),
            table,
        ));
    }
    Ok(v)
}

// ---------------------------------------------------------------------------------------------------- records

/// Keys of the fields of `record` that do not lie completely inside `size` bytes.
pub fn skipped_fields(spec: &Spec, record: &str, size: usize) -> Vec<String> {
    spec.record_fields(record)
        .into_iter()
        .filter(|f| f.offset + f.size > size)
        .map(|f| f.key.clone())
        .collect()
}

/// The bits of a record of `size` bytes that no decoded field covers: the spec's residual mask, cut or extended with
/// 0xFF, and all bits of the fields that do not fit (their bytes are not decoded, so they are kept as they are).
pub fn residual_mask(codec: &Codec, record: &str, size: usize) -> Result<Vec<u8>> {
    let mut m = codec.residual_mask_sized(record, size)?;
    for key in skipped_fields(codec.spec, record, size) {
        if let Some(f) = codec.spec.field(&key) {
            for b in m
                .iter_mut()
                .take((f.offset + f.size).min(size))
                .skip(f.offset)
            {
                *b = 0xFF;
            }
        }
    }
    Ok(m)
}

fn residual_hex(codec: &Codec, record: &str, chunk: &[u8]) -> Result<Option<String>> {
    let mask = residual_mask(codec, record, chunk.len())?;
    let res: Vec<u8> = mask.iter().zip(chunk).map(|(m, b)| m & b).collect();
    Ok(res.iter().any(|&b| b != 0).then(|| hex(&res)))
}

fn apply_residual(
    codec: &Codec,
    record: &str,
    chunk: &mut [u8],
    unknown: Option<&str>,
) -> Result<()> {
    let Some(text) = unknown else {
        return Ok(());
    };
    let bytes = from_hex(text)
        .filter(|b| b.len() == chunk.len())
        .ok_or_else(|| {
            Error::Document(format!(
                "{record}: unknown_hex is not {} bytes of hex",
                chunk.len()
            ))
        })?;
    let mask = residual_mask(codec, record, chunk.len())?;
    for ((c, m), u) in chunk.iter_mut().zip(mask).zip(bytes) {
        *c = (*c & !m) | (u & m);
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------------- decode

/// What decoding an image produced.
#[derive(Default)]
pub struct Part {
    pub doc: Map<String, Value>,
    pub secrets: Secrets,
    /// Keys only a lossless export holds (dotted path, value).
    pub extra: Vec<(String, Value)>,
}

fn decode_one(
    codec: &Codec,
    record: &str,
    chunk: &[u8],
    at: At,
    size: usize,
) -> Result<Map<String, Value>> {
    let mut m = Map::new();
    let d = codec.decode_record_sized(record, chunk, size, at, &mut m)?;
    if let Some(f) = d.raw.first() {
        return Err(Error::parse(
            f.offset,
            at.region,
            format!("{}: the bytes are not a value of the field's type", f.field),
        ));
    }
    Ok(m)
}

/// The document section a record belongs to in the schema.
fn schema_section(record: &str) -> String {
    match record {
        "tp.header" | "tp.named_header" | "tp.masked_header" => "header".to_owned(),
        "tp.container_header" | "tp.sealed_header" => "container".to_owned(),
        "tp.group" => "groups".to_owned(),
        "tp.member" => "members".to_owned(),
        "tp.masked_settings" => "settings".to_owned(),
        other => doc_schema::default_section(other),
    }
}

/// The document schema of `format` in `layout`: the sections of its regions, and when the format is or embeds the image
/// the directory and the tables that the format's `params` declare. Every fact comes from the dictionaries.
pub fn document_schema(ctx: &SchemaCtx, format: &str, layout: &str) -> Result<Value> {
    let spec = ctx.spec;
    let mut sections = doc_schema::region_sections(ctx, format, layout, &schema_section)?;
    let mut has_image = format == IMAGE;
    let mut cur = spec.format(format);
    while let Some(e) = cur.and_then(|d| d.embeds.as_deref()) {
        has_image |= e == IMAGE;
        cur = spec.format(e);
    }
    if has_image {
        let entry = doc_schema::record_obj(ctx, "tp.dir_entry")?;
        sections.insert(
            "directory",
            json!({"type": "array", "items": entry.schema()}),
            true,
        );
        if let Some(Value::Object(tables)) = spec.format(IMAGE).map(|f| &f.params["tables"]) {
            for (name, t) in tables {
                let (Some(rec), Some(array)) = (t["record"].as_str(), t["array"].as_bool()) else {
                    continue;
                };
                let mut obj = doc_schema::record_obj(ctx, rec)?;
                // the size of a record is found at run time: a short record holds only the fields that fit
                obj.relax();
                if array {
                    obj.insert("index", doc_schema::count_schema(), true);
                    sections.insert(name, json!({"type": "array", "items": obj.schema()}), false);
                } else {
                    sections.insert(name, obj.schema(), false);
                }
            }
        }
    }
    let mut extra = Vec::new();
    if ctx.lossless && format != IMAGE && has_image {
        extra.push((
            "container.stream_hex".to_owned(),
            doc_schema::hex_string(),
            false,
        ));
    }
    doc_schema::document(ctx, format, layout, sections, extra)
}

/// Decode an image into the sections of a radio document.
pub fn decode(codec: &Codec, bytes: &[u8]) -> Result<Part> {
    let spec = codec.spec;
    let l = sound_layout(spec, bytes)?;
    let head = record_size(spec, "tp.header")?;
    let esize = record_size(spec, "tp.dir_entry")?;
    let mut out = Part::default();
    let header = decode_one(codec, "tp.header", &bytes[..head], At::new(0, HEADER), head)?;
    if let Some(h) = residual_hex(codec, "tp.header", &bytes[..head])? {
        out.extra.push(("header.unknown_hex".into(), h.into()));
    }
    out.doc.insert("header".into(), Value::Object(header));
    let mut dir = Vec::new();
    for e in &l.entries {
        let m = decode_one(
            codec,
            "tp.dir_entry",
            &bytes[e.at..e.at + esize],
            At::new(e.at, DIRECTORY),
            esize,
        )?;
        dir.push(Value::Object(m));
    }
    out.doc.insert("directory".into(), Value::Array(dir));
    for e in &l.entries {
        let table = e.table.as_deref().unwrap_or_default();
        let (rec, array) = table_def(spec, table)
            .ok_or_else(|| Error::Spec(format!("table {table}: no definition")))?;
        let key = format!("tp_image.{table}");
        let mut items = Vec::new();
        for i in 0..e.count {
            let start = e.offset + i * e.record_size;
            let chunk = &bytes[start..start + e.record_size];
            let mut m = decode_one(codec, &rec, chunk, At::new(start, &key), e.record_size)?;
            let path = if array {
                format!("{table}.{i}")
            } else {
                table.to_owned()
            };
            if let Some(h) = residual_hex(codec, &rec, chunk)? {
                out.extra.push((format!("{path}.unknown_hex"), h.into()));
            }
            if array {
                m.insert("index".into(), i.into());
            }
            let mut entry = Value::Object(m);
            if !array {
                secrets::redact_record(spec, &rec, &mut entry, table, false, &mut out.secrets);
            }
            items.push(entry);
        }
        let value = if array {
            Value::Array(items)
        } else {
            items.pop().unwrap_or(Value::Null)
        };
        out.doc.insert(table.to_owned(), value);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------------- encode

fn section<'a>(doc: &'a Value, key: &str) -> Result<&'a Value> {
    doc.get(key)
        .ok_or_else(|| Error::Document(format!("the document has no section {key}")))
}

/// Build the bytes of an image from a complete document (secrets filled). The offsets and counts of the directory,
/// the table count and the total size are derived: tables follow the directory in the order of the document's
/// `directory`, each with the record size that entry names.
pub fn encode(codec: &Codec, doc: &Value) -> Result<Vec<u8>> {
    let spec = codec.spec;
    let head = record_size(spec, "tp.header")?;
    let esize = record_size(spec, "tp.dir_entry")?;
    let dir = section(doc, "directory")?
        .as_array()
        .ok_or_else(|| Error::Document("directory: expected a list".into()))?;
    struct Plan<'a> {
        rec: String,
        table: String,
        array: bool,
        size: usize,
        items: Vec<&'a Value>,
    }
    let mut plans = Vec::new();
    for (k, entry) in dir.iter().enumerate() {
        let table = entry.get("table").and_then(Value::as_str).ok_or_else(|| {
            Error::Document(format!("directory[{k}].table: the entry names no table"))
        })?;
        let (rec, array) = table_def(spec, table).ok_or_else(|| {
            Error::Document(format!(
                "directory[{k}].table: the table is not one of the tables of the pack"
            ))
        })?;
        let size = entry
            .get("record_size")
            .and_then(Value::as_u64)
            .filter(|&n| n > 0 && n <= u64::from(u16::MAX))
            .ok_or_else(|| {
                Error::Document(format!("directory[{k}].record_size: not a record size"))
            })? as usize;
        let node = section(doc, table)?;
        let items: Vec<&Value> = if array {
            node.as_array()
                .ok_or_else(|| Error::Document(format!("{table}: expected a list")))?
                .iter()
                .collect()
        } else {
            vec![node]
        };
        plans.push(Plan {
            rec,
            table: table.to_owned(),
            array,
            size,
            items,
        });
    }
    let dir_end = head + esize * plans.len();
    let total = dir_end + plans.iter().map(|p| p.size * p.items.len()).sum::<usize>();
    let mut buf = vec![0u8; total];
    let header = section(doc, "header")?;
    codec.encode_record("tp.header", header, &mut buf, 0, EncodeOptions::STRICT)?;
    apply_residual(
        codec,
        "tp.header",
        &mut buf[..head],
        header.get("unknown_hex").and_then(Value::as_str),
    )?;
    put_number(spec, "tp.header.table_count", &mut buf, 0, plans.len())?;
    put_number(spec, "tp.header.total_size", &mut buf, 0, total)?;
    let mut offset = dir_end;
    for (i, (p, entry)) in plans.iter().zip(dir).enumerate() {
        let at = head + i * esize;
        codec.encode_entry(
            "tp.dir_entry",
            "directory",
            i,
            entry,
            &mut buf,
            at,
            EncodeOptions::STRICT,
        )?;
        put_number(spec, "tp.dir_entry.offset", &mut buf, at, offset)?;
        put_number(spec, "tp.dir_entry.count", &mut buf, at, p.items.len())?;
        for (k, item) in p.items.iter().enumerate() {
            let start = offset + k * p.size;
            let name = p.table.as_str();
            let entry = |e: Error| match (e, p.array) {
                (Error::Document(m), true) => Error::Document(format!("{name}[{k}].{m}")),
                (e, _) => e,
            };
            if p.array {
                codec.encode_entry_sized(
                    &p.rec,
                    name,
                    k,
                    item,
                    &mut buf,
                    start,
                    p.size,
                    EncodeOptions::STRICT,
                )?;
            } else {
                codec.encode_record_sized(
                    &p.rec,
                    item,
                    &mut buf,
                    start,
                    p.size,
                    EncodeOptions::STRICT,
                )?;
            }
            let unknown = item.get("unknown_hex").and_then(Value::as_str);
            apply_residual(codec, &p.rec, &mut buf[start..start + p.size], unknown)
                .map_err(entry)?;
        }
        offset += p.size * p.items.len();
    }
    Ok(buf)
}
