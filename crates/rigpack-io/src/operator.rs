//! The operator values of a write run (schema 0.3.27, capability P52, ADR 0033 WP20): the check that maps a refusal of
//! [`rigpack_proto::operator_value::check`] to a driver error, and the records that the dry-run plan and the written
//! report list.
//!
//! Nothing here remembers a value across runs: a run's values come only from its own explicit option, and the records
//! are built from that run's slots and values.

use std::collections::BTreeMap;

use rigpack_proto::{OperatorSlot, OperatorValues};

use crate::error::DriverError;

/// A slot of the run's identity in the dry-run plan: what the operator may or must supply, with the supplied value or
/// `None`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedOperatorValue {
    /// The slot key.
    pub key: String,
    /// The type name (`uint`).
    pub kind: &'static str,
    /// The smallest value.
    pub min: u64,
    /// The largest value.
    pub max: u64,
    /// Whether the value is required.
    pub required: bool,
    /// The declared default of an optional slot.
    pub default: Option<u64>,
    /// The protocol step that sends the frame.
    pub step: String,
    /// The write-set rule that admits the frame.
    pub rule: String,
    /// The target field.
    pub field: String,
    /// The value the operator supplied, or `None`.
    pub supplied: Option<u64>,
}

/// A slot of a written run with the value that the run used (the supplied value, or the declared default of an optional
/// slot that was not supplied).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsedOperatorValue {
    /// The slot key.
    pub key: String,
    /// The value used.
    pub value: u64,
}

/// Check the values `supplied` (key to decimal text) against the `slots` of an identity. A refusal is
/// `operator-value-missing`, `operator-value-invalid` or `operator-value-unknown`; it comes before anything is opened.
pub fn check(
    slots: &[OperatorSlot],
    supplied: &BTreeMap<String, String>,
) -> Result<OperatorValues, DriverError> {
    rigpack_proto::operator_value::check(slots, supplied).map_err(|r| DriverError::OperatorValue {
        code: r.code,
        key: r.key,
        message: r.message,
    })
}

/// The slots of the dry-run plan: every slot of the identity with the supplied value or `None`.
pub fn planned(
    slots: &[OperatorSlot],
    supplied: &BTreeMap<String, String>,
) -> Vec<PlannedOperatorValue> {
    slots
        .iter()
        .map(|s| PlannedOperatorValue {
            key: s.key.clone(),
            kind: s.type_name(),
            min: s.min,
            max: s.max,
            required: s.required,
            default: s.default,
            step: s.step.clone(),
            rule: s.rule.clone(),
            field: s.field.clone(),
            supplied: supplied
                .get(&s.key)
                .and_then(|t| rigpack_proto::operator_value::parse_decimal(t)),
        })
        .collect()
}

/// The values a run used, in key order.
pub fn used(values: &OperatorValues) -> Vec<UsedOperatorValue> {
    values
        .iter()
        .map(|(k, v)| UsedOperatorValue {
            key: k.to_string(),
            value: v,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::{planned_operator_values_json, used_operator_values_json};
    use rigpack_proto::Identity;
    use serde_json::json;

    fn slots() -> Vec<OperatorSlot> {
        let id = Identity {
            model: "TP1A".into(),
            firmware: "ID-1.0".into(),
            size: 172,
        };
        <rigpack_pack_toypacket::TpGate as rigpack_proto::DriverPack>::operator_slots(&id)
    }

    fn supplied(v: &[(&str, &str)]) -> BTreeMap<String, String> {
        v.iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn the_check_maps_each_refusal_to_a_driver_error_with_its_code() {
        let s = slots();
        for (given, code) in [
            (supplied(&[]), "operator-value-missing"),
            (supplied(&[("tp_unit_id", "0")]), "operator-value-invalid"),
            (
                supplied(&[("tp_unit_id", "5"), ("x", "1")]),
                "operator-value-unknown",
            ),
        ] {
            let e = check(&s, &given).unwrap_err();
            assert_eq!(e.code(), code);
            assert!(e.to_string().starts_with(code));
        }
        assert_eq!(
            used(&check(&s, &supplied(&[("tp_unit_id", "42")])).unwrap()),
            vec![UsedOperatorValue {
                key: "tp_unit_id".into(),
                value: 42
            }]
        );
    }

    #[test]
    fn the_plan_lists_every_slot_with_the_supplied_value_or_null() {
        let s = slots();
        let json = planned_operator_values_json(&planned(&s, &supplied(&[("tp_unit_id", "7")])));
        assert_eq!(json[0]["value"], json!(7));
        assert_eq!(json[0]["type"], "uint");
        assert_eq!(
            (json[0]["min"].clone(), json[0]["max"].clone()),
            (json!(1), json!(9999))
        );
        let none = planned_operator_values_json(&planned(&s, &supplied(&[])));
        assert_eq!(none[0]["value"], json!(null));
        assert_eq!(planned_operator_values_json(&[]), json!([]));
        let used = used_operator_values_json(&[UsedOperatorValue {
            key: "k".into(),
            value: 3,
        }]);
        assert_eq!(used, json!([{"key": "k", "value": 3}]));
    }
}
