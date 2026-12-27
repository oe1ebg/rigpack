//! The radio-owned declaration check of the write driver (R10.16): the hook of a pack must return the declaration of
//! its dictionary. Data-free, over the toyclone fake radio; the doubles of `doubles.rs` carry toyclone's dictionary and
//! a hook that differs from it in one way each.

use rigpack_pack_toyclone::fake_radio::FakeRadio;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_proto::DriverPack;

use super::bench::{edited, held, Bench};
use super::doubles::{
    TcNoOwnedHook, TcOwnedChangedMarker, TcOwnedChangedMask, TcOwnedChangedSource,
    TcOwnedExtraPart, TcOwnedExtraSet, TcOwnedNoKind, TcOwnedNoSets, TcOwnedSame,
    TcOwnedUnresolved,
};
use crate::{Driver, DriverError, DriverOptions, Report};

fn options(dir: &std::path::Path, live: bool) -> DriverOptions {
    DriverOptions {
        live,
        backup_dir: Some(dir.to_path_buf()),
        all_blocks: true,
        ..DriverOptions::default()
    }
}

fn write<P: DriverPack + 'static>(
    name: &str,
    live: bool,
) -> (Result<Report, DriverError>, Bench, std::path::PathBuf) {
    let dir = super::driver::backup_dir(name);
    let b = Bench::new(FakeRadio::new(held()));
    let driver = Driver::<P>::new(options(&dir, live));
    let mut opener = b.clone();
    let r = driver.write(edited(), &mut opener, &mut b.clock());
    (r, b, dir)
}

fn refused_before_any_line<P: DriverPack + 'static>(name: &str) {
    for live in [false, true] {
        let (r, b, dir) = write::<P>(&format!("{name}-{live}"), live);
        let e = r.expect_err("the write must be refused");
        assert!(matches!(e, DriverError::Pack(_)), "{e:?}");
        assert_eq!(e.code(), "pack");
        assert!(e.to_string().contains("radio_owned"), "{e}");
        assert!(b.events.borrow().is_empty(), "{:?}", b.events.borrow());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "no backup");
    }
}

#[test]
fn a_pack_that_declares_the_section_and_leaves_the_hook_empty_is_refused_in_both_modes() {
    refused_before_any_line::<TcNoOwnedHook>("no-hook");
}

#[test]
fn a_hook_that_differs_from_the_dictionary_in_any_part_is_refused() {
    refused_before_any_line::<TcOwnedExtraSet>("extra-set");
    refused_before_any_line::<TcOwnedExtraPart>("extra-part");
    refused_before_any_line::<TcOwnedChangedMask>("mask");
    refused_before_any_line::<TcOwnedChangedMarker>("marker-value");
    refused_before_any_line::<TcOwnedChangedSource>("marker-source");
    refused_before_any_line::<TcOwnedNoKind>("no-kind");
    refused_before_any_line::<TcOwnedNoSets>("no-sets");
}

#[test]
fn a_hook_equal_to_the_dictionary_except_for_marker_positions_is_accepted() {
    let (r, _, _) = write::<TcOwnedUnresolved>("unresolved-dry", false);
    assert!(matches!(r, Ok(Report::DryRun(_))), "{r:?}");
    // The check accepts it. A live merge may still refuse the unplaced marker, but not as a declaration mismatch.
    let (r, _, _) = write::<TcOwnedUnresolved>("unresolved-live", true);
    if let Err(e) = r {
        assert!(!e.to_string().contains("radio_owned"), "{e}");
    }
}

#[test]
fn the_check_changes_nothing_for_a_pack_with_a_matching_hook() {
    let (own, ..) = write::<TcGate>("match-dry", false);
    let (same, ..) = write::<TcOwnedSame>("match-dry", false);
    let (Ok(Report::DryRun(a)), Ok(Report::DryRun(b))) = (own, same) else {
        panic!("expected two plans");
    };
    // The doubles carry no variant list, so compare the part that the hook decides.
    assert_eq!(
        crate::report::dry_run(&a)["preserve"],
        crate::report::dry_run(&b)["preserve"]
    );
    assert_eq!(a.image_sha256, b.image_sha256);
    let (r, ..) = write::<TcGate>("match-live", true);
    assert!(matches!(r, Ok(Report::Written(_))), "{r:?}");
}
