//! The verdict glue of `command_describe` (SPEC R12, ADR 0031): what the read and the write gate of a compiled pack
//! type say about a frame under the empty session (no opt-ins, no target, no bounds), in the `GateVerdict` shape of
//! the binding API. It builds the two gates of the pack type `P` and asks [`Gate::explain`]. It holds no gated
//! frame and sends nothing. It needs neither the serial nor the usb feature and compiles for wasm32.

use rigpack_proto::{Explanation, Gate, GatePack, GatePath, Refusal, Session};
use serde_json::{json, Value};

/// A [`Refusal`] or an admission as a `GateVerdict`: `verdict` (admitted or denied), `reason` (admitted, deny,
/// not_admitted, opt_in_disabled or bound_exceeded), `rule`, `opt_in` and `bound`.
pub fn verdict_json(explanation: &Explanation) -> Value {
    let (verdict, reason, rule, opt_in, bound) = match explanation {
        Explanation::Admitted { entry } => ("admitted", "admitted", Some(entry), None, None),
        Explanation::Refused(Refusal::Denied { deny }) => {
            ("denied", "deny", Some(deny), None, None)
        }
        Explanation::Refused(Refusal::NotAdmitted { .. }) => {
            ("denied", "not_admitted", None, None, None)
        }
        Explanation::Refused(Refusal::OptInDisabled { entry, opt_in }) => {
            ("denied", "opt_in_disabled", Some(entry), Some(opt_in), None)
        }
        Explanation::Refused(Refusal::BoundExceeded { entry, bound }) => {
            ("denied", "bound_exceeded", Some(entry), None, Some(bound))
        }
    };
    json!({"verdict": verdict, "reason": reason, "rule": rule, "opt_in": opt_in, "bound": bound})
}

/// The verdicts of the read gate and the write gate of the pack type `P` for `frame`, as `(read, write)`. The error
/// is the text of a gate that cannot be loaded (a `spec` error).
pub fn gate_verdicts<P: GatePack>(frame: &[u8]) -> Result<(Value, Value), String> {
    let session = Session::default();
    let one = |path: GatePath| -> Result<Value, String> {
        let gate = Gate::<P>::new(path, &session).map_err(|e| e.to_string())?;
        Ok(verdict_json(&gate.explain(frame)))
    };
    Ok((one(GatePath::Read)?, one(GatePath::Write)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rigpack_pack_toyclone::gate::TcGate;
    use rigpack_pack_toypacket::gate::TpGate;

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    /// What `Gate::check` of the empty session decides, in the shape of the verdict.
    fn by_check<P: GatePack>(path: GatePath, frame: &[u8]) -> Value {
        let gate = Gate::<P>::new(path, &Session::default()).unwrap();
        match gate.check(frame) {
            Ok(f) => json!({"verdict": "admitted", "reason": "admitted", "rule": f.entry(),
                            "opt_in": null, "bound": null}),
            Err(r) => verdict_json(&Explanation::Refused(r)),
        }
    }

    fn agree<P: GatePack>(frames: &[&str]) -> Vec<(Value, Value)> {
        frames
            .iter()
            .map(|h| {
                let frame = unhex(h);
                let (read, write) = gate_verdicts::<P>(&frame).unwrap();
                assert_eq!(read, by_check::<P>(GatePath::Read, &frame), "{h}");
                assert_eq!(write, by_check::<P>(GatePath::Write, &frame), "{h}");
                (read, write)
            })
            .collect()
    }

    #[test]
    fn the_verdicts_equal_the_decision_of_the_gates_in_toyclone() {
        let v = agree::<TcGate>(&[
            "54433f0d0a",         // admitted on both paths
            "585820370d",         // denied
            "c07a6dc1723c37b0",   // not admitted
            "5443444941473f0d0a", // needs an opt-in
            "564f4c2031360d",     // a write entry
        ]);
        assert_eq!(v[0].0["reason"], "admitted");
        assert_eq!(v[0].0["rule"], "rd_ident");
        assert_eq!(v[1].0["reason"], "deny");
        assert_eq!(v[1].0["rule"], "dn_unlisted_set");
        assert_eq!(v[2].0["reason"], "not_admitted");
        assert_eq!(v[2].0["rule"], Value::Null);
        assert_eq!(v[3].0["reason"], "opt_in_disabled");
        assert_eq!(v[3].0["opt_in"], "tc_diagnostics");
        assert_eq!(v[3].0["verdict"], "denied");
    }

    #[test]
    fn the_verdicts_equal_the_decision_of_the_gates_in_toypacket() {
        let v = agree::<TpGate>(&[
            "a5000850037a0000a000001a",
            "a5000e50017aeb0000000674702d70773198",
            "c9",
            "a5000853017a0002ea000067",
            "a5001052027a0000000008d20102030405060779",
        ]);
        assert_eq!(v[0].1["verdict"], "admitted");
        assert_eq!(v[1].1["reason"], "deny");
        assert_eq!(v[2].0["reason"], "not_admitted");
        // a write entry that names a session bound reports it under the empty session
        let bounded: Vec<&Value> = v
            .iter()
            .flat_map(|(r, w)| [r, w])
            .filter(|x| x["reason"] == "bound_exceeded")
            .collect();
        assert!(bounded
            .iter()
            .all(|x| x["bound"].is_string() && x["rule"].is_string()));
    }

    #[test]
    fn the_verdict_json_covers_every_outcome() {
        let o = verdict_json(&Explanation::Refused(Refusal::OptInDisabled {
            entry: "e".into(),
            opt_in: "o".into(),
        }));
        assert_eq!(o["opt_in"], "o");
        let b = verdict_json(&Explanation::Refused(Refusal::BoundExceeded {
            entry: "e".into(),
            bound: "b".into(),
        }));
        assert_eq!(
            (b["reason"].clone(), b["bound"].clone()),
            (json!("bound_exceeded"), json!("b"))
        );
    }
}
