//! Unit tier of the image-level write policy (SPEC R9, R10, ADR 0012) on the testkit demo policy: writable 2..10,
//! the static preserved header 0..2 and the resolved part `marked` (every `ff` byte of the backup).

// resolvers return a list of ranges, often of one
#![allow(clippy::single_range_in_vec_init)]

use std::ops::Range;

use crate::gate::rules::{PartDef, PolicyDef};
use crate::testkit::{demo_protocol, DemoHooks, DemoPack};
use crate::write_policy::{approve, OUTSIDE};
use crate::{BlockClone, ImagePolicy, Machine, PolicyRefusal, ProtoError, Resolver};

const BACKUP: [u8; 10] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];

fn policy() -> ImagePolicy<DemoPack> {
    ImagePolicy::<DemoPack>::load().unwrap()
}

fn with(at: usize, value: u8) -> Vec<u8> {
    let mut v = BACKUP.to_vec();
    v[at] = value;
    v
}

fn changed(offset: usize, region: &str) -> PolicyRefusal {
    PolicyRefusal::Changed {
        offset,
        region: region.to_string(),
    }
}

#[test]
fn an_unchanged_image_and_a_change_inside_the_writable_range_are_approved() {
    let a = policy().approve(&BACKUP, BACKUP.to_vec()).unwrap();
    assert_eq!((a.image(), a.backup()), (&BACKUP[..], &BACKUP[..]));
    let a = policy().approve(&BACKUP, with(9, 0x77)).unwrap();
    assert_eq!(a.image()[9], 0x77);
    assert!(policy().approve(&BACKUP, with(2, 0)).is_ok());
}

#[test]
fn a_change_in_a_preserved_part_or_outside_every_writable_range_is_refused_at_its_first_byte() {
    assert_eq!(
        policy().approve(&BACKUP, with(1, 0)).unwrap_err(),
        changed(1, "head")
    );
    let mut marked = BACKUP.to_vec();
    marked[6] = 0xff;
    let mut image = marked.clone();
    image[4] = 0;
    image[6] = 0;
    image[8] = 0;
    // 4 may change, 6 is preserved by the resolver: the refusal names 6, the first offending byte
    assert_eq!(
        policy().approve(&marked, image).unwrap_err(),
        changed(6, "marked")
    );
    let def = PolicyDef {
        writable: vec![("w".into(), 4, 6)],
        preserved: vec![],
    };
    assert_eq!(
        approve(&def, &[], &BACKUP, with(7, 0)).unwrap_err(),
        changed(7, OUTSIDE)
    );
    assert_eq!(
        approve(&def, &[], &BACKUP, with(3, 0)).unwrap_err(),
        changed(3, OUTSIDE)
    );
    assert!(approve(&def, &[], &BACKUP, with(5, 0)).is_ok());
}

#[test]
fn a_size_mismatch_is_refused() {
    assert_eq!(
        policy().approve(&BACKUP, vec![0; 9]).unwrap_err(),
        PolicyRefusal::Size {
            backup: 10,
            image: 9
        }
    );
    assert_eq!(
        PolicyRefusal::Size {
            backup: 10,
            image: 9
        }
        .to_string(),
        "the image has 9 bytes, the backup 10"
    );
}

fn outside(_: &[u8]) -> Vec<Range<usize>> {
    vec![8..12]
}

fn reversed(_: &[u8]) -> Vec<Range<usize>> {
    #[allow(clippy::reversed_empty_ranges)]
    let r = 5..3;
    vec![r]
}

fn everything_writable(backup: &[u8]) -> Vec<Range<usize>> {
    // a resolver cannot mark bytes writable: whatever it returns is preserved
    vec![0..backup.len()]
}

fn def(resolver: &str) -> PolicyDef {
    PolicyDef {
        writable: vec![("body".into(), 2, 10)],
        preserved: vec![("part".into(), PartDef::Resolver(resolver.into()))],
    }
}

#[test]
fn a_resolver_cannot_widen_the_writable_set() {
    let rs = [
        Resolver {
            name: "outside",
            resolve: outside,
        },
        Resolver {
            name: "reversed",
            resolve: reversed,
        },
        Resolver {
            name: "all",
            resolve: everything_writable,
        },
    ];
    let e = approve(&def("outside"), &rs, &BACKUP, BACKUP.to_vec()).unwrap_err();
    assert_eq!(
        e,
        PolicyRefusal::Resolver {
            part: "part".into(),
            start: 8,
            end: 12,
            size: 10
        }
    );
    assert_eq!(
        e.to_string(),
        "the resolver of part returned 8..12, outside the 10-byte image"
    );
    assert!(approve(&def("reversed"), &rs, &BACKUP, BACKUP.to_vec()).is_err());
    // marking "everything" only preserves more: a change in the writable range is now refused
    assert_eq!(
        approve(&def("all"), &rs, &BACKUP, with(5, 0)).unwrap_err(),
        changed(5, "part")
    );
    assert!(approve(&def("all"), &rs, &BACKUP, BACKUP.to_vec()).is_ok());
}

#[test]
fn a_refused_image_never_reaches_a_machine_and_no_action_is_produced() {
    let r = policy().approve(&BACKUP, with(0, 0));
    let e: ProtoError = r.unwrap_err().into();
    assert_eq!(e.to_string(), "image policy: byte 0x0000 changed in head");
    // the only write constructor takes an approved image; an approved one runs
    let mut m = BlockClone::write(
        &demo_protocol(),
        "demo_write",
        DemoHooks,
        policy().approve(&BACKUP, with(3, 0)).unwrap(),
    )
    .unwrap();
    assert!(!m.start(0).is_empty());
}

#[test]
fn a_pack_without_an_image_policy_writes_nothing() {
    let mut v = crate::testkit::demo_json();
    v.as_object_mut().unwrap().remove("image_policy");
    let rules = crate::gate::rules::Rules::load(&v).unwrap();
    assert!(rules.policy.is_none());
    let e = crate::write_policy::policy_of(rules).err().unwrap();
    assert_eq!(
        e.to_string(),
        "image_policy: the pack declares no image policy, so nothing can be written"
    );
}

#[test]
fn the_all_blocks_marker_changes_neither_the_approved_bytes_nor_the_backup() {
    let fresh = policy().approve(&BACKUP, with(5, 0x55)).unwrap();
    assert!(!fresh.is_all_blocks());
    let marked = policy()
        .approve(&BACKUP, with(5, 0x55))
        .unwrap()
        .all_blocks();
    assert!(marked.is_all_blocks());
    assert_eq!(
        (marked.image(), marked.backup()),
        (fresh.image(), fresh.backup())
    );
    // marking twice is the same as once
    assert!(marked.all_blocks().is_all_blocks());
}
