//! `toyexample`: a made-up pack for the worked example of a product outside the kit (SPEC R7.10). The radio "TX-1"
//! is invented: its file layout, its protocol and every value in them describe no real radio.
//!
//! The pack holds one file format, `ex_plan` (`.exp`): a 12-byte header and four channel records. Its protocol
//! dictionary has a read allowlist, a write set, one opt-in and one deny rule. See `docs/PACKS.md` of the kit.

use std::sync::OnceLock;

use rigpack_codec::check::accounting::ByteAccounting;
use rigpack_codec::doc_schema::SchemaCtx;
use rigpack_codec::format::walker::{At, Codec};
use rigpack_codec::format::{decoded_parse, Format};
use rigpack_codec::secrets::{self, Secrets};
use rigpack_codec::{
    embed_spec, CheckRule, Detected, Document, EncodeOptions, FieldType, FieldTypes, ImportOptions,
    Pack, Parsed, Spec,
};
use rigpack_proto::GatePack;
use rigpack_spec::{Error, Result};
use serde_json::{Map, Value};

/// The id of the pack.
pub const PACK_ID: &str = "toyexample";
/// The radio the pack describes (made up).
pub const RADIO: &str = "TX-1";
/// The format key of the plan file.
pub const PLAN: &str = "ex_plan";
const LAYOUT: &str = "main";
const MAGIC: &[u8] = b"EXP1";
const MODEL_AT: usize = 4;
const HEADER: (&str, &str, &str) = ("ex.header", "header", "ex_plan.header");
const CHANNELS: (&str, &str, &str) = ("ex.channel", "channels", "ex_plan.channels");

/// The spec of the pack: the dictionaries are embedded at compile time, nothing is read at run time.
pub fn example_spec() -> &'static Spec {
    static SPEC: OnceLock<Spec> = OnceLock::new();
    SPEC.get_or_init(|| {
        embed_spec!(
            "../spec",
            [
                "fields.json",
                "enums.json",
                "check.json",
                "version.json",
                "protocol.json"
            ]
        )
        .expect("the toyexample spec is valid")
    })
}

static TYPES: [&dyn FieldType; 0] = [];
static FORMATS: [&dyn Format; 1] = [&ExPlan];
static RULES: [&dyn CheckRule; 1] = [&ByteAccounting];

/// The codec of the pack: its spec, no pack field types.
pub fn example_codec() -> Codec<'static> {
    Codec::new(example_spec(), FieldTypes::new(&TYPES))
}

/// The gate pack type of the pack: its rules are the allowlist, write set, deny rules and opt-ins of
/// `spec/protocol.json`. The id comes only from here.
pub struct ExampleGate;

impl GatePack for ExampleGate {
    const ID: &'static str = PACK_ID;
    const PROTOCOL: &'static str = include_str!("../spec/protocol.json");
    const REFINEMENTS: &'static [rigpack_proto::Refinement] = &[];
    const RESOLVERS: &'static [rigpack_proto::Resolver] = &[];
}

/// The pack.
pub struct ToyExample;

/// The pack as a static value, for `Kit::new(&[&TOYEXAMPLE])`.
pub static TOYEXAMPLE: ToyExample = ToyExample;

impl Pack for ToyExample {
    fn id(&self) -> &'static str {
        PACK_ID
    }

    fn display_name(&self) -> &'static str {
        "TX-1 (toyexample, synthetic)"
    }

    fn spec(&self) -> &'static Spec {
        example_spec()
    }

    fn formats(&self) -> &'static [&'static dyn Format] {
        &FORMATS
    }

    fn field_types(&self) -> &'static [&'static dyn FieldType] {
        &TYPES
    }

    fn check_rules(&self) -> &'static [&'static dyn CheckRule] {
        &RULES
    }
}

/// The plan file `ex_plan`: every offset, size and type comes from `spec/fields.json`.
pub struct ExPlan;

fn model_of(bytes: &[u8]) -> Option<&str> {
    let s = bytes.get(MODEL_AT..MODEL_AT + 4)?;
    s.iter()
        .all(|b| (0x21..0x7F).contains(b))
        .then(|| std::str::from_utf8(s).ok())
        .flatten()
}

fn region(key: &str) -> Result<&'static rigpack_spec::Region> {
    example_spec()
        .region(key)
        .ok_or_else(|| Error::Spec(format!("unknown region {key}")))
}

impl Format for ExPlan {
    fn key(&self) -> &'static str {
        PLAN
    }

    fn document_schema(&self, ctx: &SchemaCtx, layout: &str) -> Result<Value> {
        rigpack_codec::doc_schema::generic_document(ctx, self.key(), layout)
    }

    fn detect(&self, bytes: &[u8]) -> Option<Detected> {
        let spec = example_spec();
        if !bytes.starts_with(MAGIC) {
            return None;
        }
        let model = model_of(bytes)?;
        let size = spec.format(PLAN)?.layout(LAYOUT)?.size;
        (size == bytes.len()).then(|| {
            Detected::new(PLAN, LAYOUT, RADIO, bytes.len()).with_model(spec, model, MODEL_AT)
        })
    }

    fn identify_loose(&self, bytes: &[u8]) -> bool {
        bytes.starts_with(MAGIC)
    }

    fn parse(&self, d: Detected, bytes: &[u8]) -> Result<Parsed> {
        let codec = example_codec();
        let mut sections = Map::new();
        for (rec, sec, key) in [HEADER, CHANNELS] {
            let r = region(key)?;
            let size = codec.spec.record(rec).map_or(0, |x| x.size);
            let mut items = Vec::new();
            for i in 0..r.count.unwrap_or(1) {
                let start = r.offset + i * size;
                let chunk = bytes
                    .get(start..start + size)
                    .ok_or_else(|| Error::parse(start, key, "the file ends inside the region"))?;
                let mut m = Map::new();
                let raw = codec.decode_record(rec, chunk, At::new(start, key), &mut m)?;
                if let Some(f) = raw.first() {
                    return Err(Error::parse(
                        f.offset,
                        key,
                        format!("{}: the bytes are not a value of the field's type", f.field),
                    ));
                }
                if r.count.is_some() {
                    m.insert("index".into(), i.into());
                }
                items.push(Value::Object(m));
            }
            let value = if r.count.is_some() {
                Value::Array(items)
            } else {
                items.pop().unwrap_or(Value::Null)
            };
            sections.insert(sec.to_owned(), value);
        }
        // the pin is a secret: the document holds a redaction marker, the secrets document the value
        let mut secrets = Secrets::new();
        if let Some(h) = sections.get_mut("header") {
            secrets::redact_record(codec.spec, HEADER.0, h, HEADER.1, false, &mut secrets);
        }
        Ok(decoded_parse(
            d,
            bytes,
            PACK_ID,
            sections,
            Vec::new(),
            secrets,
        ))
    }

    fn import(&self, doc: &Document, _options: &ImportOptions) -> Result<Vec<u8>> {
        let codec = example_codec();
        let layout = codec
            .spec
            .format(PLAN)
            .and_then(|f| f.layout(LAYOUT))
            .ok_or_else(|| Error::Spec("no layout of ex_plan".into()))?;
        let mut buf = vec![0u8; layout.size];
        for (rec, sec, key) in [HEADER, CHANNELS] {
            let r = region(key)?;
            let size = codec.spec.record(rec).map_or(0, |x| x.size);
            let node = doc
                .get(sec)
                .ok_or_else(|| Error::Document(format!("the document has no section {sec}")))?;
            let entries: Vec<&Value> = match r.count {
                None => vec![node],
                Some(n) => node
                    .as_array()
                    .filter(|a| a.len() == n)
                    .ok_or_else(|| {
                        Error::Document(format!("{sec}: expected a list of {n} entries"))
                    })?
                    .iter()
                    .collect(),
            };
            for (i, entry) in entries.into_iter().enumerate() {
                codec.encode_record(
                    rec,
                    entry,
                    &mut buf,
                    r.offset + i * size,
                    EncodeOptions::STRICT,
                )?;
            }
        }
        Ok(buf)
    }
}
