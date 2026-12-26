//! The radio-owned declaration check of the write driver (SPEC G3, R10.16) over the toyclone fake radio, through the
//! public driver entries. The doubles of `src/tests/doubles.rs` carry toyclone's dictionary and a hook that differs from
//! it in one way each. A refused write opens no line, saves no backup and sends no frame, in a dry run and live; a hook
//! that equals the dictionary (marker positions aside) writes as toyclone does.

use std::fs;
use std::path::PathBuf;

use rigpack_io::{Driver, DriverError, DriverOptions, FakeOpener, Report, Transcript};
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_proto::DriverPack;

use super::doubles::{
    TcNoOwnedHook, TcOwnedChangedMask, TcOwnedExtraSet, TcOwnedNoKind, TcOwnedUnresolved,
};
use super::driver::{all_scenarios, Counted};
use super::root;

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rigpack-owned-it-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write<P: DriverPack + 'static>(
    name: &str,
    live: bool,
) -> (Result<Report, DriverError>, FakeOpener, PathBuf) {
    let files = all_scenarios().remove("success").unwrap();
    let image = fs::read(root().join(files[0].1["driver"]["image"].as_str().unwrap())).unwrap();
    let transcripts: Vec<Transcript> = files
        .iter()
        .map(|(_, d)| Transcript::from_json(d).unwrap())
        .collect();
    let mut opener = FakeOpener::new(transcripts);
    let d = dir(name);
    let options = DriverOptions {
        live,
        backup_dir: Some(d.clone()),
        sources: Some(rigpack_proto::Snapshot::fixed()),
        ..DriverOptions::default()
    };
    let r = Driver::<P>::new(options).write(image, &mut opener, &mut Counted(0));
    (r, opener, d)
}

fn refused<P: DriverPack + 'static>(name: &str) {
    for live in [false, true] {
        let (r, opener, d) = write::<P>(&format!("{name}-{live}"), live);
        let e = r.expect_err("the write must be refused");
        assert!(matches!(e, DriverError::Pack(_)), "{e:?}");
        assert!(e.to_string().contains("radio_owned"), "{e}");
        assert_eq!(opener.attempts(), 0, "{name} {live}");
        assert_eq!(fs::read_dir(&d).unwrap().count(), 0, "no backup");
    }
}

#[test]
fn a_pack_whose_hook_differs_from_its_dictionary_is_refused_before_any_line_opens() {
    refused::<TcNoOwnedHook>("no-hook");
    refused::<TcOwnedExtraSet>("extra-set");
    refused::<TcOwnedChangedMask>("mask");
    refused::<TcOwnedNoKind>("no-kind");
}

#[test]
fn a_hook_that_equals_the_dictionary_writes_as_toyclone_does() {
    let (own, ..) = write::<TcGate>("own", true);
    let (same, opener, _) = write::<TcOwnedUnresolved>("same", true);
    let (Ok(Report::Written(a)), Ok(Report::Written(b))) = (own, same) else {
        panic!("expected two live writes");
    };
    assert!(opener.attempts() > 0);
    assert_eq!(a.preserve, b.preserve);
    let (Ok(Report::DryRun(a)), Ok(Report::DryRun(b))) = (
        write::<TcGate>("own-dry", false).0,
        write::<TcOwnedUnresolved>("same-dry", false).0,
    ) else {
        panic!("expected two plans");
    };
    assert_eq!(rigpack_io::plan_digest(&a), rigpack_io::plan_digest(&b));
}
