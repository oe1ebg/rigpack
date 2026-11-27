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
