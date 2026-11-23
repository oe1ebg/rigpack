//! The two file formats of toypacket: `tp_image` (the raw image) and `tp_container` (`.tpc`: a plain header and the
//! image, compressed and obfuscated). Detection is by content only: a magic, then structural sanity.

use std::borrow::Cow;

use serde_json::Value;

use rigpack_codec::dump::View;
use rigpack_codec::format::walker::{from_hex, At};
use rigpack_codec::format::{decoded_parse, Format};
use rigpack_codec::{Detected, Document, ImportOptions, Parsed};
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

fn parsed_part(
    d: Detected,
    bytes: &[u8],
    part: Part,
    container: Option<(Value, Option<String>)>,
) -> Parsed {
    let mut sections = serde_json::Map::new();
    let mut extra = part.extra;
    if let Some((head, stream)) = container {
        sections.insert("container".into(), head);
        if let Some(s) = stream {
            // a stream that is not the canonical encoding: the lossless document keeps it
            extra.push(("container.stream_hex".into(), s.into()));
        }
    }
    sections.extend(part.doc);
    decoded_parse(d, bytes, PACK_ID, sections, extra, part.secrets)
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

    fn parse(&self, d: Detected, bytes: &[u8]) -> Result<Parsed> {
        let part = image::decode(&tp_codec(), bytes)?;
        Ok(parsed_part(d, bytes, part, None))
    }

    /// The regions found at run time from the directory of the file.
    fn regions(&self, spec: &Spec, bytes: &[u8]) -> Result<Vec<Region>> {
        image::regions(spec, bytes)
    }

    fn import(&self, doc: &Document, _options: &ImportOptions) -> Result<Vec<u8>> {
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

    fn parse(&self, d: Detected, bytes: &[u8]) -> Result<Parsed> {
        let spec = tp_spec();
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
        Ok(parsed_part(
            d,
            bytes,
            part,
            Some((Value::Object(head), stream)),
        ))
    }

    fn import(&self, doc: &Document, _options: &ImportOptions) -> Result<Vec<u8>> {
        let spec = tp_spec();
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
