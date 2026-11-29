//! Keyed masking (schema 0.1.13, ADR 0033 WP5): the two masking functions, the seed source and the helpers a format
//! uses around a record with masked fields. The codec is sans-IO: randomness comes from a [`SeedSource`] that the
//! product or the shell injects through the [`crate::Kit`]; there is no fallback to a fixed or weak value.
//!
//! * [`Codec::decode_field`](crate::format::walker::Codec::decode_field) unmasks a masked field with the seed stored in
//!   the same record, so every reader sees the plain value.
//! * [`Codec::encode_fields`](crate::format::walker::Codec::encode_fields) masks the field after the record is written.
//! * A format calls [`prepare_record`] before it encodes a record (a seed that the document lacks is drawn from the
//!   source) and [`take_seeds`] after it decodes one (the plain document leaves the seed out; the lossless document
//!   keeps it as hex).
//!
//! No error here contains a seed or a value.

use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Map, Value};

use rigpack_spec::{Error, Field, MaskDef, MaskFunction, Result, Spec};

use crate::format::walker::{from_hex, get_path, hex};

/// A source of fresh seeds. A shell supplies the platform's secure random source; tests use [`DeterministicSeeds`].
pub trait SeedSource: Send + Sync + std::fmt::Debug {
    /// Fill `out` with a fresh seed. An error (the platform's source failed) refuses the build; there is no fallback.
    fn fill(&self, out: &mut [u8]) -> std::result::Result<(), String>;
}

/// A deterministic seed source for tests and fixtures: the same start value gives the same sequence, and each draw
/// differs from the one before. It is **not** random and must never serve a product.
#[derive(Debug)]
pub struct DeterministicSeeds {
    state: AtomicU64,
}

/// An odd step: the low `8 * w` bits of the counter take every value before they repeat.
const STEP: u64 = 0x9E37_79B9_7F4A_7C15;

impl DeterministicSeeds {
    pub const fn new(start: u64) -> Self {
        DeterministicSeeds {
            state: AtomicU64::new(start),
        }
    }

    /// A source that lives for the whole program, for `Kit::with_seed_source`.
    pub fn leaked(start: u64) -> &'static DeterministicSeeds {
        Box::leak(Box::new(DeterministicSeeds::new(start)))
    }
}

impl SeedSource for DeterministicSeeds {
    fn fill(&self, out: &mut [u8]) -> std::result::Result<(), String> {
        let mut x = self.state.fetch_add(STEP, Ordering::SeqCst);
        let first = x.to_le_bytes();
        for (i, b) in out.iter_mut().enumerate() {
            if i < 8 {
                *b = first[i];
            } else {
                // beyond 8 bytes: a splitmix64 step per 8 bytes
                if i % 8 == 0 {
                    x = x.wrapping_add(STEP);
                    let mut z = x;
                    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
                    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
                    x = z ^ (z >> 31);
                }
                *b = x.to_le_bytes()[i % 8];
            }
        }
        Ok(())
    }
}

/// The key stream of `function` for `seed`, `len` bytes. The seed width is the caller's (the loader checks it).
pub fn key_stream(function: MaskFunction, seed: &[u8], len: usize) -> Vec<u8> {
    match function {
        MaskFunction::XorRepeat => (0..len).map(|i| seed[i % seed.len().max(1)]).collect(),
        MaskFunction::XorLcg32 => {
            let mut s = [0u8; 4];
            for (d, x) in s.iter_mut().zip(seed) {
                *d = *x;
            }
            let mut state = u32::from_le_bytes(s);
            (0..len)
                .map(|_| {
                    state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (state >> 24) as u8
                })
                .collect()
        }
    }
}

/// XOR `bytes` with the key stream of `function` for `seed`. Masking twice with the same seed gives the input back.
pub fn apply(function: MaskFunction, seed: &[u8], bytes: &mut [u8]) {
    if seed.is_empty() {
        return;
    }
    let key = key_stream(function, seed, bytes.len());
    for (b, k) in bytes.iter_mut().zip(key) {
        *b ^= k;
    }
}

fn span<'a>(rec: &'a [u8], f: &Field) -> Option<&'a [u8]> {
    rec.get(f.offset..f.offset + f.size)
}

/// For a masked field `f`: a copy of the record `rec` with the field unmasked by the seed in the same record. `None`
/// for a field that is not masked, or when the record is too short for the field or its seed.
pub fn unmasked_record(spec: &Spec, f: &Field, rec: &[u8]) -> Option<Vec<u8>> {
    let m = spec.mask_of_field(&f.key)?;
    let s = spec.field(&m.seed)?;
    let seed = span(rec, s)?.to_vec();
    span(rec, f)?;
    let mut out = rec.to_vec();
    apply(m.function, &seed, &mut out[f.offset..f.offset + f.size]);
    Some(out)
}

/// Mask the fields of `fields` that a mask declares, in the record that starts at `base` of `buf`, after the record
/// is written. A field whose document value was absent (`written` says no) is left alone.
pub(crate) fn mask_written(
    spec: &Spec,
    fields: &[&Field],
    buf: &mut [u8],
    base: usize,
    limit: Option<usize>,
    written: impl Fn(&Field) -> bool,
) -> Result<()> {
    for f in fields {
        let Some(m) = spec.mask_of_field(&f.key) else {
            continue;
        };
        let Some(s) = spec.field(&m.seed) else {
            continue;
        };
        let end = (base + f.offset + f.size).max(base + s.offset + s.size);
        if limit.is_some_and(|l| end > l) || !written(f) {
            continue;
        }
        let seed = buf
            .get(base + s.offset..base + s.offset + s.size)
            .ok_or_else(|| Error::Document(format!("{}: the record is too short", s.key)))?
            .to_vec();
        let field = buf
            .get_mut(base + f.offset..base + f.offset + f.size)
            .ok_or_else(|| Error::Document(format!("{}: the record is too short", f.key)))?;
        apply(m.function, &seed, field);
    }
    Ok(())
}

fn seed_field<'a>(spec: &'a Spec, m: &MaskDef) -> Result<&'a Field> {
    spec.field(&m.seed).ok_or_else(|| {
        Error::Spec(format!(
            "mask of {}: unknown seed field {}",
            m.field, m.seed
        ))
    })
}

/// Before a format encodes the record `record` from `entry`: every mask of the record needs a seed in the entry. A
/// stored seed (the lossless document) is checked to be hex of exactly the seed width and kept; a missing one is drawn
/// from `seeds`. Without a source the build is refused (an error that names `format` and the masked field). The
/// seed text and the values never appear in an error.
pub fn prepare_record(
    spec: &Spec,
    format: &str,
    record: &str,
    entry: &mut Value,
    seeds: Option<&dyn SeedSource>,
) -> Result<()> {
    for m in spec.masks_of_record(record) {
        let s = seed_field(spec, m)?;
        let Some(key) = s.doc_key.as_deref() else {
            continue;
        };
        match get_path(entry, key) {
            Some(v) => {
                let ok = v
                    .as_str()
                    .and_then(from_hex)
                    .is_some_and(|b| b.len() == s.size);
                if !ok {
                    return Err(Error::Document(format!(
                        "{}: the seed is not hex of {} bytes",
                        s.key, s.size
                    )));
                }
            }
            None => {
                let src = seeds.ok_or_else(|| {
                    Error::Document(format!(
                        "{format}: the field {} is masked, the document has no seed and the kit has no seed source",
                        m.field
                    ))
                })?;
                let mut seed = vec![0u8; s.size];
                src.fill(&mut seed).map_err(|_| {
                    Error::Document(format!(
                        "{format}: the field {} is masked and the seed source failed",
                        m.field
                    ))
                })?;
                if let Value::Object(map) = entry {
                    crate::format::walker::set_path(map, key, Value::String(hex(&seed)));
                }
            }
        }
    }
    Ok(())
}

/// After a format decoded the record `record` into `entry`: move each seed out of the entry (the plain document
/// leaves it out) into `extra` (the lossless document keeps it) as `prefix.<doc_key of the seed>`.
pub fn take_seeds(
    spec: &Spec,
    record: &str,
    entry: &mut Value,
    prefix: &str,
    extra: &mut Vec<(String, Value)>,
) {
    for m in spec.masks_of_record(record) {
        let Some(s) = spec.field(&m.seed) else {
            continue;
        };
        let Some(key) = s.doc_key.as_deref() else {
            continue;
        };
        if let Some(v) = remove_path(entry, key) {
            extra.push((format!("{prefix}.{key}"), v));
        }
    }
}

fn remove_path(v: &mut Value, path: &str) -> Option<Value> {
    match path.split_once('.') {
        None => v.as_object_mut()?.remove(path),
        Some((head, rest)) => remove_path(v.get_mut(head)?, rest),
    }
}

/// Drop every stored seed from `doc`, so that the next build draws fresh ones. Only a value that is hex of exactly the
/// seed width at a seed's document key goes.
pub fn drop_seeds(spec: &Spec, doc: &mut Value) {
    if spec.masks.is_empty() {
        return;
    }
    let seeds: Vec<(&str, usize)> = spec
        .masks
        .iter()
        .filter_map(|m| {
            let s = spec.field(&m.seed)?;
            Some((s.doc_key.as_deref()?, s.size))
        })
        .collect();
    fn walk(v: &mut Value, seeds: &[(&str, usize)]) {
        match v {
            Value::Object(m) => {
                for (key, size) in seeds {
                    drop_at(m, key, *size);
                }
                for x in m.values_mut() {
                    walk(x, seeds);
                }
            }
            Value::Array(a) => a.iter_mut().for_each(|x| walk(x, seeds)),
            _ => {}
        }
    }
    fn drop_at(m: &mut Map<String, Value>, path: &str, size: usize) {
        match path.split_once('.') {
            None => {
                let hit = m
                    .get(path)
                    .and_then(Value::as_str)
                    .and_then(from_hex)
                    .is_some_and(|b| b.len() == size);
                if hit {
                    m.remove(path);
                }
            }
            Some((head, rest)) => {
                if let Some(Value::Object(c)) = m.get_mut(head) {
                    drop_at(c, rest, size);
                }
            }
        }
    }
    walk(doc, &seeds);
}
