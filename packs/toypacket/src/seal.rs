//! The container of the made-up TP-1 (`.tpc`): a plain header, then the image compressed with a made-up
//! run-length scheme and obfuscated by XOR with a repeating key.
//!
//! The scheme has exactly one valid *encoding* of any image (the canonical one, [`compress`]); [`decompress`] accepts
//! every stream, so a stream that is not canonical is still read, and the document keeps its bytes (the stream) so a
//! build gives the file back. The key is a fact of the spec (`params.xor_key_hex` of the format `tp_container`).
//!
//! Stream: a control byte `c` followed by data. `c < 0x80`: `c + 1` literal bytes follow. `0x80 <= c < 0xFF`:
//! `c - 0x80 + 3` copies of the next byte. `0xFF` is invalid.

use rigpack_codec::format::container::{apply_checksums, verify_checksums};
use rigpack_codec::format::walker::{put_stored_at, stored_int};
use rigpack_spec::{Error, Result, Spec};

/// Format key of the container.
pub const CONTAINER: &str = "tp_container";
/// The magic of the container.
pub const MAGIC: &[u8] = b"TPKC";
const LAYOUT: &str = "main";
const HEADER: &str = "tp_container.header";
const BODY: &str = "tp_container.body";
const MAX_LITERAL: usize = 128;
const MAX_REPEAT: usize = 129;
const MIN_REPEAT: usize = 3;

/// The obfuscation key of the container.
pub fn key(spec: &Spec) -> Result<Vec<u8>> {
    let text = spec
        .format(CONTAINER)
        .and_then(|f| f.params.get("xor_key_hex"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| Error::Spec("tp_container: params.xor_key_hex is missing".into()))?;
    rigpack_codec::format::walker::from_hex(text)
        .filter(|k| !k.is_empty())
        .ok_or_else(|| Error::Spec("tp_container: params.xor_key_hex is not hex".into()))
}

/// XOR `data` with the repeating key. Applying it twice is the identity.
pub fn xor(data: &[u8], key: &[u8]) -> Vec<u8> {
    data.iter()
        .zip(key.iter().cycle())
        .map(|(d, k)| d ^ k)
        .collect()
}

/// The canonical stream of `data`: greedy from the left, a run of at least three equal bytes (at most 129) is a
/// repeat, everything else is literal (at most 128 bytes per token).
pub fn compress(data: &[u8]) -> Vec<u8> {
    fn flush(out: &mut Vec<u8>, lit: &mut Vec<u8>) {
        if !lit.is_empty() {
            out.push((lit.len() - 1) as u8);
            out.append(lit);
        }
    }
    let (mut out, mut lit, mut i) = (Vec::new(), Vec::new(), 0);
    while i < data.len() {
        let run = data[i..]
            .iter()
            .take(MAX_REPEAT)
            .take_while(|&&b| b == data[i])
            .count();
        if run >= MIN_REPEAT {
            flush(&mut out, &mut lit);
            out.push((0x80 + run - MIN_REPEAT) as u8);
            out.push(data[i]);
            i += run;
        } else {
            lit.push(data[i]);
            i += 1;
            if lit.len() == MAX_LITERAL {
                flush(&mut out, &mut lit);
            }
        }
    }
    flush(&mut out, &mut lit);
    out
}

/// The bytes of a stream, which must decode to exactly `want` bytes. An error names the offset (in the stream) of the
/// token that is wrong.
pub fn decompress(stream: &[u8], want: usize) -> std::result::Result<Vec<u8>, (usize, String)> {
    let mut out = Vec::with_capacity(want);
    let mut i = 0;
    while i < stream.len() {
        let c = stream[i];
        let (n, data): (usize, &[u8]) = if c < 0x80 {
            let n = usize::from(c) + 1;
            let lit = stream.get(i + 1..i + 1 + n).ok_or((
                i,
                format!("a literal of {n} bytes runs past the end of the stream"),
            ))?;
            (n, lit)
        } else if c == 0xFF {
            return Err((i, "the control byte 0xFF is not valid".into()));
        } else {
            let n = usize::from(c) - 0x80 + MIN_REPEAT;
            let b = stream
                .get(i + 1..i + 2)
                .ok_or((i, "a repeat has no byte to repeat".into()))?;
            out.resize(out.len() + n, b[0]);
            if out.len() > want {
                return Err((i, format!("the stream decodes to more than {want} bytes")));
            }
            i += 2;
            continue;
        };
        out.extend_from_slice(data);
        if out.len() > want {
            return Err((i, format!("the stream decodes to more than {want} bytes")));
        }
        i += 1 + n;
    }
    if out.len() != want {
        return Err((
            stream.len(),
            format!(
                "the stream decodes to {} bytes, the header says {want}",
                out.len()
            ),
        ));
    }
    Ok(out)
}

fn field<'a>(spec: &'a Spec, key: &str) -> Result<&'a rigpack_spec::Field> {
    spec.field(key)
        .ok_or_else(|| Error::Spec(format!("unknown field {key}")))
}

fn number(spec: &Spec, key: &str, bytes: &[u8]) -> Result<usize> {
    let f = field(spec, key)?;
    bytes
        .get(f.offset..)
        .map(|b| stored_int(f, b))
        .transpose()?
        .flatten()
        .and_then(|v| usize::try_from(v).ok())
        .ok_or_else(|| {
            Error::parse(
                f.offset,
                HEADER,
                format!("{key}: the file ends before the field"),
            )
        })
}

/// Size of the container header.
pub fn header_size(spec: &Spec) -> usize {
    spec.record("tp.container_header").map_or(16, |r| r.size)
}

/// Offset of the body length in the header.
fn body_len_of(spec: &Spec, bytes: &[u8]) -> Result<usize> {
    number(spec, "tp.container_header.body_len", bytes)
}

/// Is the structure of the file sound enough to be a container: the header is there and names the body that follows?
pub fn sane(spec: &Spec, bytes: &[u8]) -> bool {
    bytes.len() >= header_size(spec)
        && body_len_of(spec, bytes).is_ok_and(|n| n == bytes.len() - header_size(spec))
}

/// A container taken apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sealed {
    pub version: usize,
    /// The compressed stream as stored (obfuscation removed).
    pub stream: Vec<u8>,
    pub image: Vec<u8>,
    /// True when the stream is the canonical encoding of the image, so a build can recompress.
    pub canonical: bool,
}

/// Take a container apart. A bad checksum, a stream that does not decode and an image of another length than the
/// header names are errors with an offset and a region name; nothing panics.
pub fn unseal(spec: &Spec, bytes: &[u8]) -> Result<Sealed> {
    let head = header_size(spec);
    if bytes.len() < head {
        return Err(Error::parse(
            bytes.len(),
            HEADER,
            "the file ends inside the header",
        ));
    }
    let body_len = body_len_of(spec, bytes)?;
    if body_len != bytes.len() - head {
        return Err(Error::parse(
            head.min(bytes.len()),
            BODY,
            format!(
                "the header names a body of {body_len} bytes, the file has {}",
                bytes.len() - head
            ),
        ));
    }
    let body = &bytes[head..];
    if let Some(m) = verify_checksums(spec, CONTAINER, LAYOUT, bytes)? {
        return Err(Error::parse(
            m.offset,
            &m.region,
            "the checksum does not match the body",
        ));
    }
    let stream = xor(body, &key(spec)?);
    let want = number(spec, "tp.container_header.image_len", bytes)?;
    let image =
        decompress(&stream, want).map_err(|(at, msg)| Error::parse(head + at, BODY, msg))?;
    let canonical = compress(&image) == stream;
    Ok(Sealed {
        version: number(spec, "tp.container_header.version", bytes)?,
        stream,
        image,
        canonical,
    })
}

/// Put a container together: the header, then `stream` obfuscated. `image_len` is the length the stream decodes to.
pub fn seal(spec: &Spec, version: usize, stream: &[u8], image_len: usize) -> Result<Vec<u8>> {
    let head = header_size(spec);
    let body = xor(stream, &key(spec)?);
    let mut buf = vec![0u8; head];
    buf.extend_from_slice(&body);
    let magic = field(spec, "tp.container_header.magic")?;
    buf[magic.offset..magic.offset + magic.size].copy_from_slice(MAGIC);
    for (k, v) in [
        ("tp.container_header.version", version),
        ("tp.container_header.body_len", body.len()),
        ("tp.container_header.image_len", image_len),
    ] {
        let f = field(spec, k)?;
        put_stored_at(f, &mut buf, f.offset, v as i128)?;
    }
    // the sum (and its constant suffix) is a fact of the spec: the codec writes it
    apply_checksums(spec, CONTAINER, LAYOUT, &mut buf)?;
    Ok(buf)
}

// ---------------------------------------------------------------------------------------------- the sealed image

/// Format key of the sealed image (`.tps`).
pub const SEALED: &str = "tp_sealed";
/// The magic of the sealed image.
pub const SEALED_MAGIC: &[u8] = b"TPKS";
const SEALED_HEADER: &str = "tp_sealed.header";

/// Size of the sealed header.
pub fn sealed_header_size(spec: &Spec) -> usize {
    spec.record("tp.sealed_header").map_or(8, |r| r.size)
}

/// The image inside a sealed file. A file that ends inside the header, or whose stored sum differs from the one the
/// spec declares (`header_sum`), is an error with the offset of the stored sum and the header's region key.
pub fn unseal_image<'a>(spec: &Spec, bytes: &'a [u8]) -> Result<&'a [u8]> {
    let head = sealed_header_size(spec);
    if bytes.len() < head {
        return Err(Error::parse(
            bytes.len(),
            SEALED_HEADER,
            "the file ends inside the header",
        ));
    }
    if let Some(m) = verify_checksums(spec, SEALED, LAYOUT, bytes)? {
        return Err(Error::parse(
            m.offset,
            &m.region,
            "the stored sum does not match the header",
        ));
    }
    Ok(&bytes[head..])
}

/// Put a sealed file together: the header (the magic, the unit and the mode of the document section `container`),
/// then `image`. The sum is written by the codec from the spec's declaration.
pub fn seal_image(
    codec: &rigpack_codec::format::walker::Codec,
    container: &serde_json::Value,
    image: &[u8],
) -> Result<Vec<u8>> {
    let spec = codec.spec;
    let head = sealed_header_size(spec);
    let mut buf = vec![0u8; head];
    buf.extend_from_slice(image);
    let magic = field(spec, "tp.sealed_header.magic")?;
    buf[magic.offset..magic.offset + magic.size].copy_from_slice(SEALED_MAGIC);
    for (k, doc_key) in [
        ("tp.sealed_header.unit", "unit"),
        ("tp.sealed_header.mode", "mode"),
    ] {
        let f = field(spec, k)?;
        let v = container
            .get(doc_key)
            .ok_or_else(|| Error::Document(format!("the document has no container.{doc_key}")))?;
        put_stored_at(f, &mut buf, f.offset, codec.to_raw(f, v)?)?;
    }
    apply_checksums(spec, SEALED, LAYOUT, &mut buf)?;
    Ok(buf)
}

/// Rule `tp_sealed`: the stored sum of the header of a sealed file (a structure finding at the stored sum).
pub struct TpSealedRule;

impl rigpack_codec::check::CheckRule for TpSealedRule {
    fn key(&self) -> &'static str {
        "tp_sealed"
    }

    fn code(&self) -> &'static str {
        rigpack_codec::check::codes::STRUCTURE
    }

    fn formats(&self) -> &'static [&'static str] {
        &[SEALED]
    }

    fn run(&self, ctx: &rigpack_codec::check::Ctx) -> Vec<rigpack_codec::check::Finding> {
        use rigpack_codec::check::{codes, Severity};
        match verify_checksums(ctx.spec, SEALED, LAYOUT, ctx.bytes) {
            Ok(Some(m)) => vec![ctx.emit(
                "tp_sealed",
                (codes::STRUCTURE, Severity::Error),
                Some(m.offset),
                &m.region,
                "the stored sum does not match the header",
            )],
            Err(e) => vec![ctx.emit(
                "tp_sealed",
                (codes::STRUCTURE, Severity::Error),
                Some(ctx.bytes.len()),
                SEALED_HEADER,
                e.to_string(),
            )],
            Ok(None) => Vec::new(),
        }
    }
}
