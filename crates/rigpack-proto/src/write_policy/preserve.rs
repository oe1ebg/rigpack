//! The image to write with the radio-owned parts laid in (SPEC G3, R9, R10; schema 0.3.26, capability P44, ADR 0033
//! approval (d)).
//!
//! One pure function takes the user's image, the radio's backup, the pack's compiled-in declaration
//! ([`crate::preserve::RadioOwned`]) and the run's write kind:
//!
//! 1. The image and the backup must have the same length.
//! 2. The chosen set is the first set, in declared order, whose markers all hold. A marker reads its field's bytes from
//!    the image or from the backup, as declared, and compares them with its raw value. A marker-less last set is the
//!    default. When no set holds, no set is chosen.
//! 3. The parts applied are the chosen set's ranges, then its merges, then the write kind's ranges, then its merges. A
//!    whole range takes the backup's bytes; a merge sets each byte to `(image & !mask) | (backup & mask)`. No other byte
//!    changes.
//!
//! Every output byte is built only from the image's and the backup's bytes at the same offset, so the merge only moves
//! bytes toward the radio: it never widens what the image policy lets a write change, and the merged image still goes
//! through that policy, the gate and the write set. A part or a marker that leaves the image refuses the image, naming
//! the part or marker.

use thiserror::Error;

use crate::preserve::{
    AppliedPart, Marker, MarkerSource, OwnedMerge, OwnedRange, PartKind, PreserveRecord,
    RadioOwned, WriteKind,
};

/// Why the merge refused an image.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PreserveRefusal {
    /// The image and the backup differ in length.
    #[error("the image has {image} bytes, the backup {backup}")]
    Size {
        /// Length of the image.
        image: usize,
        /// Length of the backup.
        backup: usize,
    },
    /// A range or a merge leaves the image.
    #[error("the {kind} {id} (start {start}, length {length}) leaves the {size}-byte image")]
    Part {
        /// `range` or `merge`.
        kind: &'static str,
        /// The id of the part.
        id: String,
        /// Its first byte.
        start: usize,
        /// Its length.
        length: usize,
        /// The size of the image.
        size: usize,
    },
    /// A marker's field is not placed, or leaves the image.
    #[error("the marker {item} on the field {field} does not lie inside the {size}-byte image")]
    Marker {
        /// `set <id> marker <n>` (1-based).
        item: String,
        /// The field the marker reads.
        field: String,
        /// The size of the image.
        size: usize,
    },
}

impl PreserveRefusal {
    /// The item the refusal names: `image`, the part's id or the marker.
    pub fn item(&self) -> String {
        match self {
            PreserveRefusal::Size { .. } => "image".to_string(),
            PreserveRefusal::Part { kind, id, .. } => format!("{kind} {id}"),
            PreserveRefusal::Marker { item, .. } => item.clone(),
        }
    }
}

/// The bytes of `len` at `start`, when they lie inside `bytes`.
fn slice(bytes: &[u8], start: usize, len: usize) -> Option<&[u8]> {
    bytes.get(start..start.checked_add(len)?)
}

/// Whether marker `n` (0-based) of set `set` holds.
fn holds(
    set: &str,
    n: usize,
    m: &Marker,
    image: &[u8],
    backup: &[u8],
) -> Result<bool, PreserveRefusal> {
    let bytes = match m.source {
        MarkerSource::Image => image,
        MarkerSource::Radio => backup,
    };
    m.at.and_then(|(at, size)| slice(bytes, at, size))
        .map(|got| got == m.value.as_slice())
        .ok_or_else(|| PreserveRefusal::Marker {
            item: format!("set {set} marker {}", n + 1),
            field: m.field.clone(),
            size: image.len(),
        })
}

/// One part laid into `out`: each byte becomes `(out & !mask) | (backup & mask)` (a whole range has an all-ones mask).
fn apply(
    out: &mut [u8],
    backup: &[u8],
    kind: PartKind,
    (id, start, length): (&str, usize, usize),
    mask: &[u8],
) -> Result<AppliedPart, PreserveRefusal> {
    let size = out.len();
    let part = slice(backup, start, length).ok_or_else(|| PreserveRefusal::Part {
        kind: kind.name(),
        id: id.to_string(),
        start,
        length,
        size,
    })?;
    let mut changed = 0;
    for (i, (b, keep)) in part.iter().zip(mask).enumerate() {
        let o = &mut out[start + i];
        let new = (*o & !keep) | (b & keep);
        changed += usize::from(new != *o);
        *o = new;
    }
    Ok(AppliedPart {
        id: id.to_string(),
        kind,
        start,
        length,
        changed,
    })
}

/// Lay the ranges, then the merges, into `out`, and append what each changed to `parts`.
fn apply_all(
    out: &mut [u8],
    backup: &[u8],
    ranges: &[OwnedRange],
    merges: &[OwnedMerge],
    parts: &mut Vec<AppliedPart>,
) -> Result<(), PreserveRefusal> {
    for r in ranges {
        let full = vec![0xff; r.length];
        parts.push(apply(
            out,
            backup,
            PartKind::Range,
            (&r.id, r.start, r.length),
            &full,
        )?);
    }
    for m in merges {
        // a mask shorter than the merge is refused by the loader; here the shorter of the two bounds the bytes
        parts.push(apply(
            out,
            backup,
            PartKind::Merge,
            (&m.id, m.start, m.length),
            &m.mask,
        )?);
    }
    Ok(())
}

/// The image to write: `image` with the radio-owned parts of `owned` taken from `backup`, for a run of `kind`, and the
/// record of the chosen set, the kind and every applied part.
pub fn build(
    image: &[u8],
    backup: &[u8],
    owned: &RadioOwned,
    kind: Option<WriteKind>,
) -> Result<(Vec<u8>, PreserveRecord), PreserveRefusal> {
    if image.len() != backup.len() {
        return Err(PreserveRefusal::Size {
            image: image.len(),
            backup: backup.len(),
        });
    }
    let mut chosen = None;
    for s in owned.sets() {
        let mut all = true;
        for (n, m) in s.markers.iter().enumerate() {
            all &= holds(&s.id, n, m, image, backup)?;
        }
        if all {
            chosen = Some(s);
            break;
        }
    }
    let mut out = image.to_vec();
    let mut parts = Vec::new();
    if let Some(s) = chosen {
        apply_all(&mut out, backup, &s.ranges, &s.merges, &mut parts)?;
    }
    if let Some(k) = kind.and_then(|k| owned.kind(k)) {
        apply_all(&mut out, backup, &k.ranges, &k.merges, &mut parts)?;
    }
    let record = PreserveRecord {
        set: chosen.map(|s| s.id.clone()),
        kind,
        parts,
    };
    Ok((out, record))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preserve::{KindParts, OwnedSet};

    fn range(id: &str, start: usize, length: usize) -> OwnedRange {
        OwnedRange {
            id: id.into(),
            start,
            length,
        }
    }

    fn merge(id: &str, start: usize, mask: &[u8]) -> OwnedMerge {
        OwnedMerge {
            id: id.into(),
            start,
            length: mask.len(),
            mask: mask.to_vec(),
        }
    }

    fn marker(source: MarkerSource, at: usize, value: &[u8]) -> Marker {
        Marker {
            source,
            field: "f".into(),
            value: value.to_vec(),
            at: Some((at, value.len())),
        }
    }

    fn set(id: &str, markers: Vec<Marker>, ranges: Vec<OwnedRange>) -> OwnedSet {
        OwnedSet {
            id: id.into(),
            markers,
            ranges,
            merges: vec![],
        }
    }

    /// Sets `a` (image marker at 0 = 0x11), `b` (radio marker at 1 = 0x22), and the default `d`; each takes one byte.
    fn owned(default: bool) -> RadioOwned {
        let mut sets = vec![
            set(
                "a",
                vec![marker(MarkerSource::Image, 0, &[0x11])],
                vec![range("ra", 4, 1)],
            ),
            set(
                "b",
                vec![marker(MarkerSource::Radio, 1, &[0x22])],
                vec![range("rb", 5, 1)],
            ),
        ];
        if default {
            sets.push(set("d", vec![], vec![range("rd", 6, 1)]));
        }
        RadioOwned::new(
            sets,
            vec![KindParts {
                kind: WriteKind::Clone,
                ranges: vec![range("cr", 8, 2)],
                merges: vec![merge("cm", 10, &[0xf0])],
            }],
        )
    }

    fn ids(r: &PreserveRecord) -> Vec<(&str, PartKind, usize)> {
        r.parts
            .iter()
            .map(|p| (p.id.as_str(), p.kind, p.changed))
            .collect()
    }

    #[test]
    fn the_first_set_whose_markers_hold_is_chosen() {
        let image = [0x11u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let backup = [0u8, 0x22, 0, 0, 9, 9, 9, 0, 0, 0, 0, 0];
        // image marker of a holds: a is chosen though b's radio marker holds as well
        let (out, r) = build(&image, &backup, &owned(true), None).unwrap();
        assert_eq!(r.set.as_deref(), Some("a"));
        assert_eq!(r.kind, None);
        assert_eq!(ids(&r), [("ra", PartKind::Range, 1)]);
        assert_eq!(out[4..7], [9, 0, 0]);
        // without a's marker, b's radio marker chooses b
        let mut other = image;
        other[0] = 0;
        let (out, r) = build(&other, &backup, &owned(true), None).unwrap();
        assert_eq!(r.set.as_deref(), Some("b"));
        assert_eq!(out[4..7], [0, 9, 0]);
        // no marker holds: the default set
        let mut radio = backup;
        radio[1] = 0;
        let (out, r) = build(&other, &radio, &owned(true), None).unwrap();
        assert_eq!(r.set.as_deref(), Some("d"));
        assert_eq!(out[4..7], [0, 0, 9]);
        // no marker holds and no default: no set, the image is unchanged
        let (out, r) = build(&other, &radio, &owned(false), None).unwrap();
        assert_eq!(r, PreserveRecord::default());
        assert_eq!(out, other);
    }

    #[test]
    fn every_marker_of_a_set_must_hold() {
        let two = RadioOwned::new(
            vec![set(
                "both",
                vec![
                    marker(MarkerSource::Image, 0, &[1]),
                    marker(MarkerSource::Radio, 0, &[2]),
                ],
                vec![range("r", 1, 1)],
            )],
            vec![],
        );
        let (_, r) = build(&[1, 0], &[2, 5], &two, None).unwrap();
        assert_eq!(r.set.as_deref(), Some("both"));
        let (out, r) = build(&[1, 0], &[3, 5], &two, None).unwrap();
        assert_eq!((r.set, out), (None, vec![1, 0]));
    }

    #[test]
    fn a_merge_takes_only_the_masked_bits_and_counts_changed_bytes() {
        let owned = RadioOwned::new(
            vec![OwnedSet {
                id: "s".into(),
                markers: vec![],
                ranges: vec![range("same", 0, 2)],
                merges: vec![merge("m", 2, &[0xf0, 0x0f, 0x01])],
            }],
            vec![],
        );
        let image = [7u8, 8, 0xab, 0xcd, 0x10, 0x55];
        let backup = [7u8, 8, 0x12, 0x34, 0x10, 0x66];
        let (out, r) = build(&image, &backup, &owned, None).unwrap();
        // 0xab -> 0x1b, 0xcd -> 0xc4, 0x10 keeps its low bit (0 in both)
        assert_eq!(out, [7, 8, 0x1b, 0xc4, 0x10, 0x55]);
        assert_eq!(
            r.parts,
            [
                AppliedPart {
                    id: "same".into(),
                    kind: PartKind::Range,
                    start: 0,
                    length: 2,
                    changed: 0,
                },
                AppliedPart {
                    id: "m".into(),
                    kind: PartKind::Merge,
                    start: 2,
                    length: 3,
                    changed: 2,
                },
            ]
        );
    }

    #[test]
    fn the_clone_kind_adds_its_parts_after_the_chosen_set() {
        let image = [0x11u8, 0, 0, 0, 0, 0, 0, 0, 1, 2, 0x0f, 0];
        let backup = [0u8, 0, 0, 0, 4, 0, 0, 0, 1, 3, 0xa0, 0];
        let (out, r) = build(&image, &backup, &owned(true), Some(WriteKind::Clone)).unwrap();
        assert_eq!(r.set.as_deref(), Some("a"));
        assert_eq!(r.kind, Some(WriteKind::Clone));
        assert_eq!(
            ids(&r),
            [
                ("ra", PartKind::Range, 1),
                ("cr", PartKind::Range, 1),
                ("cm", PartKind::Merge, 1)
            ]
        );
        assert_eq!(out[8..11], [1, 3, 0xaf]);
        // with no set chosen the kind's parts still apply; a pack without the kind's entry adds nothing
        let (_, r) = build(&image, &backup, &owned(false), None).unwrap();
        assert_eq!(r.set.as_deref(), Some("a"));
        let bare = RadioOwned::new(vec![], vec![]);
        let (out, r) = build(&image, &backup, &bare, Some(WriteKind::Clone)).unwrap();
        assert_eq!(
            (out.as_slice(), r.set, r.kind),
            (&image[..], None, Some(WriteKind::Clone))
        );
        assert!(r.parts.is_empty());
        let kinds_only = RadioOwned::new(vec![], owned(false).kinds().to_vec());
        let (_, r) = build(&image, &backup, &kinds_only, Some(WriteKind::Clone)).unwrap();
        assert_eq!((r.set, r.parts.len()), (None, 2));
    }

    #[test]
    fn refusals_name_the_image_the_part_or_the_marker() {
        let e = build(&[0; 3], &[0; 4], &owned(true), None).unwrap_err();
        assert_eq!(
            e,
            PreserveRefusal::Size {
                image: 3,
                backup: 4
            }
        );
        assert_eq!(
            (e.item(), e.to_string()),
            (
                "image".to_string(),
                "the image has 3 bytes, the backup 4".to_string()
            )
        );
        // a marker outside the image
        let e = build(&[0; 1], &[0; 1], &owned(true), None).unwrap_err();
        assert_eq!(e.item(), "set b marker 1");
        assert!(e.to_string().contains("field f"), "{e}");
        // an unresolved marker
        let mut loose = marker(MarkerSource::Image, 0, &[1]);
        loose.at = None;
        let unresolved = RadioOwned::new(vec![set("u", vec![loose], vec![])], vec![]);
        let e = build(&[0; 4], &[0; 4], &unresolved, None).unwrap_err();
        assert_eq!(e.item(), "set u marker 1");
        // a range and a merge outside the image
        let e = build(&[0x11, 0, 0, 0], &[0; 4], &owned(true), None).unwrap_err();
        assert_eq!(
            e,
            PreserveRefusal::Part {
                kind: "range",
                id: "ra".into(),
                start: 4,
                length: 1,
                size: 4
            }
        );
        assert_eq!(e.item(), "range ra");
        let far = RadioOwned::new(
            vec![],
            vec![KindParts {
                kind: WriteKind::Clone,
                ranges: vec![],
                merges: vec![merge("m", usize::MAX, &[1])],
            }],
        );
        let e = build(&[0; 4], &[0; 4], &far, Some(WriteKind::Clone)).unwrap_err();
        assert_eq!(e.item(), "merge m");
        assert!(e.to_string().contains("leaves the 4-byte image"), "{e}");
    }

    /// A small deterministic generator (xorshift), so the property test needs no dependency.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }

        fn bytes(&mut self, n: usize) -> Vec<u8> {
            (0..n).map(|_| self.next() as u8).collect()
        }
    }

    /// A random declaration over an image of `size` bytes: parts inside the image (they may overlap across set and
    /// kind), radio markers, and an image marker on byte 0, which no part covers.
    fn random(rng: &mut Rng, size: usize) -> RadioOwned {
        let mut n = 0;
        let mut parts = |rng: &mut Rng| {
            let ranges = (0..rng.below(3))
                .map(|_| {
                    n += 1;
                    let start = 1 + rng.below(size - 1);
                    range(&format!("r{n}"), start, 1 + rng.below(size - start))
                })
                .collect::<Vec<_>>();
            let merges = (0..rng.below(3))
                .map(|_| {
                    n += 1;
                    let start = 1 + rng.below(size - 1);
                    let len = 1 + rng.below(size - start);
                    merge(&format!("m{n}"), start, &rng.bytes(len))
                })
                .collect::<Vec<_>>();
            (ranges, merges)
        };
        let mut sets = Vec::new();
        for i in 0..rng.below(4) {
            let (ranges, merges) = parts(rng);
            let markers = match rng.below(3) {
                0 => vec![marker(MarkerSource::Image, 0, &rng.bytes(1))],
                _ => vec![marker(
                    MarkerSource::Radio,
                    rng.below(size - 1),
                    &rng.bytes(1),
                )],
            };
            sets.push(OwnedSet {
                id: format!("s{i}"),
                markers,
                ranges,
                merges,
            });
        }
        let (ranges, merges) = parts(rng);
        if rng.below(2) == 0 {
            sets.push(OwnedSet {
                id: "default".into(),
                markers: vec![],
                ranges: ranges.clone(),
                merges: merges.clone(),
            });
        }
        RadioOwned::new(
            sets,
            vec![KindParts {
                kind: WriteKind::Clone,
                ranges,
                merges,
            }],
        )
    }

    fn covered(r: &PreserveRecord, i: usize) -> bool {
        r.parts
            .iter()
            .any(|p| (p.start..p.start + p.length).contains(&i))
    }

    #[test]
    fn the_merge_only_moves_bits_toward_the_radio_and_is_idempotent() {
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        for _ in 0..2000 {
            let size = 2 + rng.below(24);
            let owned = random(&mut rng, size);
            // bytes from a small alphabet, so markers hold often enough
            let small = |rng: &mut Rng| -> Vec<u8> {
                rng.bytes(size).into_iter().map(|b| b & 0x13).collect()
            };
            let (image, backup) = (small(&mut rng), small(&mut rng));
            let kind = [None, Some(WriteKind::Clone)][rng.below(2)];
            let (out, record) = build(&image, &backup, &owned, kind).unwrap();
            assert_eq!(out.len(), image.len());
            for i in 0..size {
                if !covered(&record, i) {
                    assert_eq!(out[i], image[i], "byte {i} outside every part");
                }
                assert_eq!(
                    (out[i] ^ backup[i]) & !(image[i] ^ backup[i]),
                    0,
                    "byte {i}"
                );
            }
            let (again, twice) = build(&out, &backup, &owned, kind).unwrap();
            assert_eq!(again, out);
            assert_eq!(twice.set, record.set);
            assert!(twice.parts.iter().all(|p| p.changed == 0));
        }
    }
}
