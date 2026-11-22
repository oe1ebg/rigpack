//! The two file formats of toypacket: `tp_image` (the raw image) and `tp_container` (`.tpc`: a plain header and the
//! image, compressed and obfuscated). Detection is by content only: a magic, then structural sanity.

use std::borrow::Cow;

use serde_json::{json, Value};

use rigpack_codec::dump::View;
use rigpack_codec::format::walker::{from_hex, sha256_hex, At};
use rigpack_codec::format::Format;
use rigpack_codec::secrets::{self, SecretsSource};
use rigpack_codec::{
    Decoded, Detected, Document, ExportMode, ExportOptions, ImportOptions, Parsed,
};
use rigpack_spec::{Error, Region, Result, Spec};

use crate::image::{self, Part, IMAGE, LAYOUT};
use crate::seal::{self, CONTAINER};
use crate::{tp_codec, tp_spec, PACK_ID, RADIO};

/// The magic of the image.
pub const IMAGE_MAGIC: &[u8] = b"TPKT";

/// The printable-ASCII model code of the image header, and its offset.
fn model_of(spec: &Spec, bytes: &[u8]) -> Option<(String, usize)> {
    let f = spec.field("tp.header.model_code")?;
    let s = bytes.get(f.offset..f.offset + f.size)?;
    s.iter()
        .all(|b| (0x21..0x7F).contains(b))
        .then(|| (String::from_utf8_lossy(s).into_owned(), f.offset))
}

fn detect_image(bytes: &[u8]) -> Option<Detected> {
    let spec = tp_spec();
    if !bytes.starts_with(IMAGE_MAGIC) {
        return None;
    }
    let (model, at) = model_of(spec, bytes)?;
    let l = image::read_layout(spec, bytes).ok()?;
    (l.total == bytes.len())
        .then(|| Detected::new(IMAGE, LAYOUT, RADIO, bytes.len()).with_model(spec, model, at))
}

fn detect_container(bytes: &[u8]) -> Option<Detected> {
    let spec = tp_spec();
    (bytes.starts_with(seal::MAGIC) && seal::sane(spec, bytes))
        .then(|| Detected::new(CONTAINER, LAYOUT, RADIO, bytes.len()))
}

fn finish(
    d: Detected,
    bytes: &[u8],
    part: Part,
    container: Option<(Value, Option<String>)>,
) -> Parsed {
    let mut doc = serde_json::Map::new();
    doc.insert("radio".into(), RADIO.into());
    doc.insert("pack".into(), PACK_ID.into());
    doc.insert("layout".into(), d.layout.clone().into());
    doc.insert(
        "source".into(),
        json!({"format": d.format, "file": {"size": bytes.len(), "sha256": sha256_hex(bytes)}}),
    );
    let mut extra = part.extra;
    if let Some((head, stream)) = container {
        doc.insert("container".into(), head);
        if let Some(s) = stream {
            // a stream that is not the canonical encoding: the lossless document keeps it
            extra.push(("container.stream_hex".into(), s.into()));
        }
    }
    doc.extend(part.doc);
    let info = json!({
        "format": d.format, "layout": d.layout,
        "model_code": d.model, "model_status": d.model_status,
    });
    let mut d = d;
    d.pack = PACK_ID.into();
    Parsed::new(d, bytes.to_vec()).with_decoded(Decoded {
        plain: Value::Object(doc),
        lossless_extra: extra,
        info,
        context: Value::Null,
        secrets: part.secrets,
    })
}

/// The lossless document of a parsed file with the secrets put back, ready to encode.
fn complete_doc(parsed: &Parsed) -> Result<Value> {
    let d = parsed
        .decoded()
        .ok_or(Error::Unsupported("build without a decoded document"))?;
    let mut doc = parsed.export(ExportOptions {
        mode: ExportMode::Lossless,
        ..ExportOptions::default()
    })?;
    secrets::fill(&mut doc, &SecretsSource::Original(d.secrets.clone()))?;
    Ok(doc)
}

// ---------------------------------------------------------------------------------------------- the image

/// The raw image `tp_image`.
pub struct TpImage;

impl Format for TpImage {
    fn key(&self) -> &'static str {
        IMAGE
    }

    fn detect(&self, bytes: &[u8]) -> Option<Detected> {
        detect_image(bytes)
    }

    fn identify_loose(&self, bytes: &[u8]) -> bool {
        bytes.starts_with(IMAGE_MAGIC)
    }

    fn parse(&self, _spec: &Spec, bytes: &[u8]) -> Result<Parsed> {
        let d = self
            .detect(bytes)
            .ok_or_else(|| Error::UnknownFormat("not a tp_image file".into()))?;
        let part = image::decode(&tp_codec(), bytes)?;
        Ok(finish(d, bytes, part, None))
    }

    fn build(&self, _spec: &Spec, parsed: &Parsed) -> Result<Vec<u8>> {
        image::encode(&tp_codec(), &complete_doc(parsed)?)
    }

    /// The regions found at run time from the directory of the file.
    fn regions(&self, spec: &Spec, bytes: &[u8]) -> Result<Vec<Region>> {
        image::regions(spec, bytes)
    }

    fn import(&self, _spec: &Spec, doc: &Document, _options: &ImportOptions) -> Result<Vec<u8>> {
        image::encode(&tp_codec(), doc)
    }
}

// ---------------------------------------------------------------------------------------------- the container

/// The container `tp_container`.
pub struct TpContainer;

impl Format for TpContainer {
    fn key(&self) -> &'static str {
        CONTAINER
    }

    fn detect(&self, bytes: &[u8]) -> Option<Detected> {
        detect_container(bytes)
    }

    fn identify_loose(&self, bytes: &[u8]) -> bool {
        bytes.starts_with(seal::MAGIC)
    }

    fn parse(&self, spec: &Spec, bytes: &[u8]) -> Result<Parsed> {
        let d = self
            .detect(bytes)
            .ok_or_else(|| Error::UnknownFormat("not a tp_container file".into()))?;
        let sealed = seal::unseal(spec, bytes)?;
        let codec = tp_codec();
        let part = image::decode(&codec, &sealed.image)?;
        let mut head = serde_json::Map::new();
        let size = seal::header_size(spec);
        codec.decode_record(
            "tp.container_header",
            &bytes[..size],
            At::new(0, "tp_container.header"),
            &mut head,
        )?;
        let stream =
            (!sealed.canonical).then(|| rigpack_codec::format::walker::hex(&sealed.stream));
        Ok(finish(d, bytes, part, Some((Value::Object(head), stream))))
    }

    fn build(&self, spec: &Spec, parsed: &Parsed) -> Result<Vec<u8>> {
        self.import(spec, &complete_doc(parsed)?, &ImportOptions::default())
    }

    fn import(&self, spec: &Spec, doc: &Document, _options: &ImportOptions) -> Result<Vec<u8>> {
        let image = image::encode(&tp_codec(), doc)?;
        let version = doc
            .pointer("/container/version")
            .and_then(Value::as_u64)
            .ok_or_else(|| Error::Document("the document has no container.version".into()))?;
        let stream = match doc.pointer("/container/stream_hex").and_then(Value::as_str) {
            None => seal::compress(&image),
            Some(text) => {
                let s = from_hex(text)
                    .ok_or_else(|| Error::Document("container.stream_hex is not hex".into()))?;
                if seal::decompress(&s, image.len()).ok().as_deref() != Some(image.as_slice()) {
                    return Err(Error::Document(
                        "container.stream_hex does not decode to the image of the document".into(),
                    ));
                }
                s
            }
        };
        seal::seal(spec, version as usize, &stream, image.len())
    }

    /// The container itself, and the image inside it (regions found at run time; offsets inside the image).
    fn views<'a>(&self, parsed: &'a Parsed) -> Result<Vec<rigpack_codec::dump::View<'a>>> {
        let d = parsed.detected();
        let spec = tp_spec();
        let image = seal::unseal(spec, parsed.bytes())?.image;
        let regions = image::regions(spec, &image)?;
        Ok(vec![
            View {
                format: d.format.clone(),
                layout: d.layout.clone(),
                bytes: Cow::Borrowed(parsed.bytes()),
                base: 0,
                replaces: None,
                note: None,
                derived: false,
                regions: None,
            },
            View {
                format: IMAGE.into(),
                layout: LAYOUT.into(),
                bytes: Cow::Owned(image),
                base: 0,
                replaces: Some("tp_container.body".into()),
                note: Some("offsets are relative to the decompressed image".into()),
                derived: true,
                regions: Some(regions),
            },
        ])
    }
}
