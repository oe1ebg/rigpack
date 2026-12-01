//! The model-compatibility decision of a write (SPEC G3, R10; schema 0.3.25, capability P45, ADR 0033 approval (e)).
//!
//! One pure function compares the image's model with the radio's (its backup's), with the pack's compiled-in
//! compatibility set ([`crate::compat::CompatSet`]) and variant set ([`crate::VariantSet`]):
//!
//! 1. `model-string-mismatch`: when the pack declares model-string positions, the text of each position (trailing NUL
//!    and space bytes trimmed) must equal the identity model of its image, first in the image, then in the radio's
//!    backup. The refusal names the side, the position and both values. Without declared positions no text is read.
//! 2. Equal models: the same model.
//! 3. A declared variant pair (P34): the variant path, whose confirmation rule the driver applies unchanged.
//! 4. A declared directed `write_as_is` pair: write as is.
//! 5. A declared directed `convert` pair: convert, with the rule key and its fixed parameters.
//! 6. Every other difference, the reverse of a declared pair included: `model-mismatch`, naming both models.
//!
//! The function has no I/O and no run-time input: the sets are compile-time pack data, and nothing a caller passes
//! adds a pair, changes an outcome or selects a conversion.

use std::collections::BTreeMap;

use thiserror::Error;

use crate::compat::{CompatKind, CompatOutcome, CompatSet};
use crate::variant::VariantSet;

/// One side of the comparison: an identity model and the texts of its image at the declared positions
/// ([`CompatSet::texts`]).
#[derive(Debug, Clone, Copy)]
pub struct ModelTexts<'a> {
    /// The identity model of the image.
    pub model: &'a str,
    /// The texts at the declared positions, in declaration order.
    pub texts: &'a [Vec<u8>],
}

/// How the model difference of a write is settled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompatDecision {
    /// The models are equal.
    SameModel,
    /// A declared variant pair, with its variant fields: the write needs the operator's confirmation (P34).
    Variant(Vec<String>),
    /// A declared write-as-is pair.
    WriteAsIs,
    /// A declared convert pair: the rule key and its fixed parameters.
    Convert {
        /// The key of the conversion rule.
        conversion: String,
        /// The fixed values of its parameters.
        params: BTreeMap<String, i64>,
    },
}

impl CompatDecision {
    /// The kind a report names.
    pub fn kind(&self) -> CompatKind {
        match self {
            CompatDecision::SameModel => CompatKind::SameModel,
            CompatDecision::Variant(_) => CompatKind::Variant,
            CompatDecision::WriteAsIs => CompatKind::WriteAsIs,
            CompatDecision::Convert { .. } => CompatKind::Convert,
        }
    }

    /// The conversion key of a convert decision.
    pub fn conversion(&self) -> Option<&str> {
        match self {
            CompatDecision::Convert { conversion, .. } => Some(conversion),
            _ => None,
        }
    }
}

/// Why the model comparison refused a write.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CompatRefusal {
    /// A text at a declared position differs from its image's identity model.
    #[error("model-string-mismatch: the {side} has the text {text:?} at offset {offset} (size {size}), but its model is {model}")]
    ModelString {
        /// `image` or `radio`.
        side: &'static str,
        /// The identity model of that image.
        model: String,
        /// The offset of the position.
        offset: usize,
        /// The size of the position.
        size: usize,
        /// The text found (lossy UTF-8).
        text: String,
    },
    /// The models differ and form no declared pair in this direction.
    #[error("model-mismatch: the radio holds model {radio}, the image is for model {image}")]
    ModelMismatch {
        /// The image's model.
        image: String,
        /// The radio's model.
        radio: String,
    },
}

/// The texts of one side against its model: the first position whose text differs.
fn check_texts(
    compat: &CompatSet,
    side: &'static str,
    m: ModelTexts<'_>,
) -> Result<(), CompatRefusal> {
    match compat
        .positions()
        .iter()
        .zip(m.texts)
        .find(|(_, t)| t.as_slice() != m.model.as_bytes())
    {
        None => Ok(()),
        Some((p, t)) => Err(CompatRefusal::ModelString {
            side,
            model: m.model.to_string(),
            offset: p.offset,
            size: p.size,
            text: String::from_utf8_lossy(t).into_owned(),
        }),
    }
}

/// The decision for writing an image of `image` to a radio of `radio`, by the pack's `compat` and `variants`.
pub fn decide(
    compat: &CompatSet,
    variants: &VariantSet,
    image: ModelTexts<'_>,
    radio: ModelTexts<'_>,
) -> Result<CompatDecision, CompatRefusal> {
    check_texts(compat, "image", image)?;
    check_texts(compat, "radio", radio)?;
    if image.model == radio.model {
        return Ok(CompatDecision::SameModel);
    }
    if let Some(fields) = variants.pair_fields(image.model, radio.model) {
        return Ok(CompatDecision::Variant(fields.to_vec()));
    }
    match compat.pair(image.model, radio.model).map(|p| &p.outcome) {
        Some(CompatOutcome::WriteAsIs) => Ok(CompatDecision::WriteAsIs),
        Some(CompatOutcome::Convert { conversion, params }) => Ok(CompatDecision::Convert {
            conversion: conversion.clone(),
            params: params.clone(),
        }),
        None => Err(CompatRefusal::ModelMismatch {
            image: image.model.to_string(),
            radio: radio.model.to_string(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compat::{CompatPair, ModelPosition};

    fn pair(image: &str, radio: &str, outcome: CompatOutcome) -> CompatPair {
        CompatPair {
            image: image.into(),
            radio: radio.into(),
            outcome,
        }
    }

    fn convert() -> CompatOutcome {
        CompatOutcome::Convert {
            conversion: "rule".into(),
            params: BTreeMap::from([("k".to_string(), 2)]),
        }
    }

    fn set() -> CompatSet {
        CompatSet::new(
            vec![
                ModelPosition { offset: 4, size: 4 },
                ModelPosition {
                    offset: 16,
                    size: 6,
                },
            ],
            vec![
                pair("A", "B", CompatOutcome::WriteAsIs),
                pair("C", "B", convert()),
            ],
        )
    }

    fn variants() -> VariantSet {
        VariantSet::new(
            vec!["f".into()],
            vec![crate::variant::VariantPair {
                models: ["A".into(), "D".into()],
                fields: vec!["f".into()],
            }],
        )
    }

    fn texts(model: &str) -> Vec<Vec<u8>> {
        vec![model.as_bytes().to_vec(), model.as_bytes().to_vec()]
    }

    fn run(image: &str, radio: &str) -> Result<CompatDecision, CompatRefusal> {
        let (i, r) = (texts(image), texts(radio));
        decide(
            &set(),
            &variants(),
            ModelTexts {
                model: image,
                texts: &i,
            },
            ModelTexts {
                model: radio,
                texts: &r,
            },
        )
    }

    #[test]
    fn every_outcome_of_the_decision() {
        assert_eq!(run("A", "A"), Ok(CompatDecision::SameModel));
        assert_eq!(run("A", "D"), Ok(CompatDecision::Variant(vec!["f".into()])));
        assert_eq!(run("D", "A"), Ok(CompatDecision::Variant(vec!["f".into()])));
        assert_eq!(run("A", "B"), Ok(CompatDecision::WriteAsIs));
        let c = run("C", "B").unwrap();
        assert_eq!(
            c,
            CompatDecision::Convert {
                conversion: "rule".into(),
                params: BTreeMap::from([("k".to_string(), 2)]),
            }
        );
        assert_eq!(
            (c.kind(), c.conversion()),
            (CompatKind::Convert, Some("rule"))
        );
        let others = [
            CompatDecision::SameModel,
            CompatDecision::Variant(vec![]),
            CompatDecision::WriteAsIs,
        ];
        let kinds: Vec<_> = others.iter().map(|d| (d.kind(), d.conversion())).collect();
        assert_eq!(
            kinds,
            [
                (CompatKind::SameModel, None),
                (CompatKind::Variant, None),
                (CompatKind::WriteAsIs, None)
            ]
        );
    }

    #[test]
    fn a_reverse_or_undeclared_pair_is_a_model_mismatch_naming_both_models() {
        for (image, radio) in [("B", "A"), ("B", "C"), ("A", "C"), ("C", "D")] {
            let e = run(image, radio).unwrap_err();
            assert_eq!(
                e,
                CompatRefusal::ModelMismatch {
                    image: image.into(),
                    radio: radio.into()
                }
            );
            let text = e.to_string();
            assert!(text.starts_with("model-mismatch"));
            assert!(text.contains(image) && text.contains(radio));
        }
    }

    #[test]
    fn a_text_that_differs_from_its_model_is_refused_first_image_then_radio() {
        let good = texts("A");
        let bad = vec![b"A".to_vec(), b"X".to_vec()];
        let image_bad = decide(
            &set(),
            &variants(),
            ModelTexts {
                model: "A",
                texts: &bad,
            },
            ModelTexts {
                model: "Z",
                texts: &bad,
            },
        )
        .unwrap_err();
        assert_eq!(
            image_bad,
            CompatRefusal::ModelString {
                side: "image",
                model: "A".into(),
                offset: 16,
                size: 6,
                text: "X".into(),
            }
        );
        assert!(image_bad.to_string().starts_with("model-string-mismatch"));
        // the radio is checked even when the models are equal
        let radio_bad = decide(
            &set(),
            &variants(),
            ModelTexts {
                model: "A",
                texts: &good,
            },
            ModelTexts {
                model: "A",
                texts: &bad,
            },
        )
        .unwrap_err();
        assert!(matches!(
            radio_bad,
            CompatRefusal::ModelString {
                side: "radio",
                offset: 16,
                ..
            }
        ));
    }

    #[test]
    fn without_positions_no_text_is_read_and_only_variants_pass_a_difference() {
        let empty = CompatSet::default();
        let junk = vec![b"junk".to_vec()];
        let side = |model| ModelTexts {
            model,
            texts: &junk,
        };
        assert_eq!(
            decide(&empty, &variants(), side("A"), side("A")),
            Ok(CompatDecision::SameModel)
        );
        assert_eq!(
            decide(&empty, &variants(), side("A"), side("D")),
            Ok(CompatDecision::Variant(vec!["f".into()]))
        );
        assert!(matches!(
            decide(&empty, &VariantSet::default(), side("A"), side("B")),
            Err(CompatRefusal::ModelMismatch { .. })
        ));
    }
}
