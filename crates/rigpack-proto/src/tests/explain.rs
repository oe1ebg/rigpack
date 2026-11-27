//! `Gate::explain` reports what `Gate::check` decides, without admitting anything.

use crate::gate::{Explanation, Gate, GatePath, Refusal, Session};
use crate::testkit::DemoPack;

#[test]
fn explain_matches_check_for_admitted_and_refused_frames() {
    let session = Session::default();
    for path in [GatePath::Read, GatePath::Write] {
        let gate = Gate::<DemoPack>::new(path, &session).unwrap();
        for frame in [&b"ID\n"[..], b"G?\n", b"G 5\n", b"END\n", b"nonsense", b""] {
            match (gate.check(frame), gate.explain(frame)) {
                (Ok(f), Explanation::Admitted { entry }) => assert_eq!(f.entry(), entry),
                (Err(r), Explanation::Refused(e)) => assert_eq!(r, e),
                (a, b) => panic!("{frame:02x?}: check {:?} vs explain {b:?}", a.is_ok()),
            }
        }
    }
    let read = Gate::<DemoPack>::new(GatePath::Read, &session).unwrap();
    assert_eq!(
        read.explain(b"ID\n"),
        Explanation::Admitted {
            entry: "r_ident".to_string()
        }
    );
    assert_eq!(
        read.explain(b"nonsense"),
        Explanation::Refused(Refusal::NotAdmitted {
            path: GatePath::Read
        })
    );
}

// ---- the unit tier of ADR 0031: the same verdict on every branch, and the pin of this module's public surface

/// `explain` and `check` agree on `frame` for `gate`; the explanation is returned.
fn same<P: crate::gate::GatePack>(gate: &Gate<P>, frame: &[u8]) -> Explanation {
    let e = gate.explain(frame);
    match gate.check(frame) {
        Ok(f) => assert_eq!(
            e,
            Explanation::Admitted {
                entry: f.entry().to_string()
            },
            "{frame:02x?}"
        ),
        Err(r) => assert_eq!(e, Explanation::Refused(r), "{frame:02x?}"),
    }
    e
}

fn demo(path: GatePath, opt_ins: &[&str]) -> Gate<DemoPack> {
    let bounds = [("image_length", 10u64)];
    Gate::new(
        path,
        &Session {
            opt_ins,
            target: None,
            bounds: &bounds,
        },
    )
    .unwrap()
}

fn admitted(entry: &str) -> Explanation {
    Explanation::Admitted {
        entry: entry.to_string(),
    }
}

#[test]
fn explain_equals_check_on_every_branch_of_the_demo_pack() {
    // admitted from the write set, and from the read path on both paths
    assert_eq!(
        same(&demo(GatePath::Write, &[]), b"M 2\n"),
        admitted("w_mode")
    );
    assert_eq!(same(&demo(GatePath::Read, &[]), b"G?\n"), admitted("r_get"));
    assert_eq!(
        same(&demo(GatePath::Write, &[]), b"G?\n"),
        admitted("r_get")
    );
    // deny, and a deny entry lifted by `except` (w_mode is excepted by d_set)
    assert_eq!(
        same(&demo(GatePath::Read, &[]), b"M?\n"),
        Explanation::Refused(Refusal::Denied {
            deny: "d_mode_query".into()
        })
    );
    assert!(matches!(
        same(&demo(GatePath::Write, &["expert"]), b"M 2\n"),
        Explanation::Refused(Refusal::Denied { .. })
    ));
    // an opt-in that is not enabled, and one that never opens on the write path
    for path in [GatePath::Read, GatePath::Write] {
        assert!(matches!(
            same(&demo(path, &[]), b"DIAG\n"),
            Explanation::Refused(Refusal::OptInDisabled { .. })
        ));
    }
    assert_eq!(
        same(&demo(GatePath::Read, &["diag"]), b"DIAG\n"),
        admitted("r_diag")
    );
    // not admitted on both paths
    for path in [GatePath::Read, GatePath::Write] {
        assert_eq!(
            same(&demo(path, &[]), b"nonsense"),
            Explanation::Refused(Refusal::NotAdmitted { path })
        );
    }
}

fn sealed(mut f: Vec<u8>) -> Vec<u8> {
    let sum = f.iter().fold(0u8, |a, &x| a.wrapping_add(x));
    f.push(sum);
    f
}

fn rd(addr: u8, len: u8) -> Vec<u8> {
    sealed(vec![0x52, addr, len])
}

fn wr(addr: u8, data: &[u8]) -> Vec<u8> {
    let mut f = vec![0x57, addr, data.len() as u8];
    f.extend_from_slice(data);
    sealed(f)
}

#[test]
fn explain_equals_check_for_target_removal_and_bounds_on_both_paths() {
    let frames: Vec<Vec<u8>> = vec![
        b"ID\n".to_vec(),
        b"G?\n".to_vec(),
        b"M?\n".to_vec(),
        b"DIAG\n".to_vec(),
        b"END\n".to_vec(),
        b"M 4\n".to_vec(),
        b"NAME=A\n".to_vec(),
        rd(0, 4),
        rd(6, 4),
        rd(8, 2),
        wr(0, &[1, 2]),
        wr(6, &[1, 2, 3, 4]),
        wr(8, &[1]),
        vec![],
    ];
    let ten = [("image_length", 10u64)];
    let six = [("image_length", 6u64)];
    let (mut removed, mut exceeded, mut admits) = (0, 0, 0);
    for path in [GatePath::Read, GatePath::Write] {
        for opt_ins in [&[][..], &["diag"], &["expert"]] {
            for (target, bounds) in [
                (None, &ten[..]),
                (Some("DEMO1"), &ten[..]),
                (Some("OTHER"), &ten[..]),
                (None, &six[..]),
                (Some("OTHER"), &six[..]),
                (None, &[][..]),
            ] {
                let gate = Gate::<DemoPack>::new(
                    path,
                    &Session {
                        opt_ins,
                        target,
                        bounds,
                    },
                )
                .unwrap();
                for f in &frames {
                    match same(&gate, f) {
                        Explanation::Refused(Refusal::BoundExceeded { .. }) => exceeded += 1,
                        Explanation::Refused(Refusal::NotAdmitted { .. })
                            if target == Some("OTHER") =>
                        {
                            removed += 1
                        }
                        Explanation::Admitted { .. } => admits += 1,
                        _ => {}
                    }
                }
            }
        }
    }
    assert!(
        removed > 0 && exceeded > 0 && admits > 0,
        "{removed} {exceeded} {admits}"
    );
}

#[test]
fn explain_is_pinned_to_one_read_only_surface() {
    let src = include_str!("../gate/explain.rs");
    let public: Vec<&str> = src
        .lines()
        .map(str::trim)
        .filter(|l| {
            l.starts_with("pub fn ") || l.starts_with("pub enum ") || l.starts_with("pub struct ")
        })
        .collect();
    assert_eq!(
        public,
        [
            "pub enum Explanation {",
            "pub fn explain(&self, frame: &[u8]) -> Explanation {"
        ],
        "a public item of gate/explain.rs needs a new pin and the owner's eye"
    );
    // no signature mentions a rule, a matcher or a gated frame, and the file never builds one
    for line in src
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("pub fn "))
    {
        for word in ["Value", "Rules", "Matcher", "Refinement", "GatedFrame"] {
            assert!(!line.contains(word), "{line}");
        }
    }
    let code: String = src
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!code.contains("GatedFrame::new") && !code.contains("GatedAction"));
    assert!(!code.contains("impl From<Explanation>") && !code.contains("Into<"));
    // `explain` takes `&self` and the explanation holds no frame bytes
    assert!(src.contains("pub fn explain(&self,"));
    assert!(!src.contains("Vec<u8>") && !src.contains("&[u8]>"));
}
