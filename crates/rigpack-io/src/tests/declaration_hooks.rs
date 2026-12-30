//! The declaration check of the write driver (R10.16, R10.17): every declaration hook of a pack must return the
//! declaration of its protocol dictionary, in both directions. Data-free, over the toyclone fake radio.
//!
//! One double type, [`Dev`], follows toyclone's hooks except for the one that its const parameter names. The cases
//! are the trait default where the dictionary declares something, and a declaration that the dictionary does not
//! have. The run is refused with a `pack` error that names the section, before any line opens, in a dry run and in
//! a live run, for a write, a restore's write step and a live set.

use std::path::PathBuf;

use rigpack_pack_toyclone::fake_radio::FakeRadio;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toypacket::proto::protocol as tp_protocol;
use rigpack_proto::{
    ApprovedImage, CompatSet, DriverPack, GatePack, GeneratedValues, Identity, LinkItem,
    LiveSetOptions, Machine, Mask, ModelPosition, OperatorSlot, ProtoError, Readback, Refinement,
    RequestWrite, Resolver, Restore, Session, VariantSet,
};
use rigpack_spec::Region;
use serde_json::json;

use super::bench::{edited, held, image, Bench, SIZE_A};
use crate::{Driver, DriverError, DriverOptions, Report};

/// What the double changes. Every name is the section of the protocol dictionary that the check names.
mod case {
    pub const SAME: u8 = 0;
    pub const MIN_OMIT: u8 = 1;
    pub const MIN_EXTRA: u8 = 2;
    pub const READBACK_OMIT: u8 = 3;
    pub const READBACK_EXTRA: u8 = 4;
    pub const VARIANT_OMIT: u8 = 5;
    pub const VARIANT_EXTRA: u8 = 6;
    pub const COMPAT_OMIT: u8 = 7;
    pub const COMPAT_EXTRA: u8 = 8;
    pub const LIVE_OMIT: u8 = 9;
    pub const LIVE_EXTRA: u8 = 10;
    pub const LIVE_LINK_DROPPED: u8 = 11;
    pub const RESTORE_OMIT: u8 = 12;
    pub const RESTORE_EXTRA: u8 = 13;
    pub const GENERATED_EXTRA: u8 = 14;
    pub const REQUEST_WRITE_EXTRA: u8 = 15;
    pub const OPERATOR_EXTRA: u8 = 16;
    /// The readback hook leaves its declaration out for the identity of model TC1D only.
    pub const READBACK_OMIT_FOR_TC1D: u8 = 17;
}
use case::*;

/// A made-up toypacket identity of `model` and `firmware`: the "extra" cases borrow its declarations.
fn tp(model: &str, firmware: &str) -> Identity {
    Identity {
        model: model.to_string(),
        firmware: firmware.to_string(),
        size: 0,
    }
}

pub struct Dev<const S: u8>;

impl<const S: u8> GatePack for Dev<S> {
    const ID: &'static str = TcGate::ID;
    const PROTOCOL: &'static str = TcGate::PROTOCOL;
    const REFINEMENTS: &'static [Refinement] = TcGate::REFINEMENTS;
    const RESOLVERS: &'static [Resolver] = TcGate::RESOLVERS;
}

impl<const S: u8> DriverPack for Dev<S> {
    fn model_access(model: &str) -> rigpack_proto::ModelAccess {
        TcGate::model_access(model)
    }
    fn spec() -> &'static rigpack_spec::Spec {
        <TcGate as DriverPack>::spec()
    }
    fn identity(image: &[u8]) -> Option<Identity> {
        TcGate::identity(image)
    }
    fn compat() -> CompatSet {
        match S {
            COMPAT_OMIT => CompatSet::default(),
            COMPAT_EXTRA => CompatSet::new(vec![ModelPosition { offset: 0, size: 4 }], Vec::new()),
            _ => TcGate::compat(),
        }
    }
    fn radio_owned() -> rigpack_proto::RadioOwned {
        TcGate::radio_owned()
    }
    fn minimum_firmware() -> Option<String> {
        match S {
            MIN_OMIT => None,
            MIN_EXTRA => Some("9.99".to_string()),
            _ => TcGate::minimum_firmware(),
        }
    }
    fn variants() -> VariantSet {
        match S {
            VARIANT_OMIT => VariantSet::default(),
            VARIANT_EXTRA => VariantSet::new(vec!["zz".to_string()], Vec::new()),
            _ => TcGate::variants(),
        }
    }
    fn readback(identity: &Identity) -> Readback {
        match S {
            READBACK_OMIT => Readback::default(),
            READBACK_OMIT_FOR_TC1D if identity.model == "TC1D" => Readback::default(),
            READBACK_EXTRA => Readback::new(
                vec![Mask {
                    key: "extra".to_string(),
                    offset: 1,
                    mask: vec![1],
                }],
                Vec::new(),
                None,
                None,
            ),
            _ => TcGate::readback(identity),
        }
    }
    fn generated(identity: &Identity) -> GeneratedValues {
        match S {
            GENERATED_EXTRA => tp_protocol().generated().for_model("TP1B"),
            _ => TcGate::generated(identity),
        }
    }
    fn request_write(identity: &Identity) -> Option<RequestWrite> {
        match S {
            REQUEST_WRITE_EXTRA => tp_protocol()
                .request_write()
                .for_identity(&tp("TP1A", "RQ-1.0")),
            _ => TcGate::request_write(identity),
        }
    }
    fn operator_slots(identity: &Identity) -> Vec<OperatorSlot> {
        match S {
            OPERATOR_EXTRA => tp_protocol()
                .operator_values()
                .for_identity(&tp("TP1A", "ID-1.0")),
            _ => TcGate::operator_slots(identity),
        }
    }
    fn live_set_options(identity: &Identity) -> LiveSetOptions {
        match S {
            LIVE_OMIT => LiveSetOptions::default(),
            LIVE_EXTRA => LiveSetOptions::new(vec!["extra".to_string()], Vec::new()),
            LIVE_LINK_DROPPED => {
                let o = TcGate::live_set_options(identity);
                LiveSetOptions::new(o.temporary().to_vec(), Vec::<LinkItem>::new())
            }
            _ => TcGate::live_set_options(identity),
        }
    }
    fn restore(identity: &Identity) -> Option<Restore> {
        match S {
            RESTORE_OMIT => None,
            RESTORE_EXTRA => Some(Restore {
                key: "extra".to_string(),
                items: vec!["squelch".to_string()],
                limit_ms: 1,
                poll_ms: 1,
            }),
            _ => TcGate::restore(identity),
        }
    }
    fn read_machine(identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
        TcGate::read_machine(identity)
    }
    fn write_machine(
        identity: &Identity,
        image: ApprovedImage,
    ) -> Result<Box<dyn Machine>, ProtoError> {
        TcGate::write_machine(identity, image)
    }
    fn session(identity: &Identity) -> Session<'_> {
        TcGate::session(identity)
    }
    fn regions(identity: &Identity) -> &'static [Region] {
        TcGate::regions(identity)
    }
    fn live_get_machine(
        identity: &Identity,
        keys: &[&str],
    ) -> Result<Box<dyn Machine>, ProtoError> {
        TcGate::live_get_machine(identity, keys)
    }
    fn live_set_machine(
        identity: &Identity,
        pairs: &[(&str, serde_json::Value)],
    ) -> Result<Box<dyn Machine>, ProtoError> {
        TcGate::live_set_machine(identity, pairs)
    }
    fn identify_machine() -> Result<Box<dyn Machine>, ProtoError> {
        TcGate::identify_machine()
    }
}

fn dir(name: &str) -> PathBuf {
    // One folder per call: tests that run in parallel never share or remove one.
    static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    super::driver::backup_dir(&format!("decl-{n}-{name}"))
}

fn options(dir: &std::path::Path, live: bool) -> DriverOptions {
    DriverOptions {
        live,
        backup_dir: Some(dir.to_path_buf()),
        all_blocks: true,
        ..DriverOptions::default()
    }
}

fn refused(e: &DriverError, section: &str) {
    assert!(matches!(e, DriverError::Pack(_)), "{e:?}");
    assert_eq!(e.code(), "pack");
    assert!(e.to_string().contains(section), "{section}: {e}");
}

fn nothing_happened(b: &Bench, dir: &std::path::Path, what: &str) {
    assert!(
        b.events.borrow().is_empty(),
        "{what}: {:?}",
        b.events.borrow()
    );
    assert_eq!(
        std::fs::read_dir(dir).unwrap().count(),
        0,
        "{what}: no backup"
    );
}

/// A write of toyclone's TC1A image through the double `P`, in a dry run and in a live run.
fn write_refused<P: DriverPack + 'static>(section: &str) {
    for live in [false, true] {
        let name = format!("{section}-{live}-{}", std::any::type_name::<P>().len());
        let d = dir(&name);
        let b = Bench::new(FakeRadio::new(held()));
        let r = Driver::<P>::new(options(&d, live)).write(edited(), &mut b.clone(), &mut b.clock());
        let e = r.expect_err("the write is refused");
        refused(&e, section);
        nothing_happened(&b, &d, &format!("{section} live {live}"));
    }
}

/// A live set on a TC1F radio through the double `P`, in a dry run and in a live run.
fn live_set_refused<P: DriverPack + 'static>(section: &str) {
    for live in [false, true] {
        let name = format!("ls-{section}-{live}-{}", std::any::type_name::<P>().len());
        let d = dir(&name);
        let b = Bench::new(FakeRadio::new(image("TC1F", "1.01", SIZE_A)));
        let id = Identity {
            model: "TC1F".to_string(),
            firmware: "1.01".to_string(),
            size: SIZE_A,
        };
        let r = Driver::<P>::new(options(&d, live)).live_set(
            &id,
            &[("squelch", json!(3))],
            &mut b.clone(),
            &mut b.clock(),
        );
        let e = r.expect_err("the live set is refused");
        refused(&e, section);
        nothing_happened(&b, &d, &format!("{section} live set {live}"));
    }
}

/// A restore of a TC1F backup through the double `P`: refused at the write step, with nothing sent.
fn restore_refused<P: DriverPack + 'static>(section: &str) {
    for live in [false, true] {
        let name = format!("rs-{section}-{live}-{}", std::any::type_name::<P>().len());
        let d = dir(&name);
        let held = image("TC1F", "1.01", SIZE_A);
        let mut backup = held.clone();
        backup[200] = 0x5a;
        let b = Bench::new(FakeRadio::new(held));
        let mut flag = b.radio.borrow().interrupt_flag();
        let e = Driver::<P>::new(options(&d, live))
            .restore(
                &backup,
                &[("squelch", json!(4))],
                &mut b.clone(),
                &mut b.clock(),
                &mut flag,
            )
            .expect_err("the restore is refused");
        assert_eq!(e.code(), "pack", "{e}");
        assert!(e.to_string().contains(section), "{section}: {e}");
        nothing_happened(&b, &d, &format!("{section} restore {live}"));
    }
}

#[test]
fn a_hook_left_at_its_default_is_refused_for_each_section_the_dictionary_declares() {
    write_refused::<Dev<MIN_OMIT>>("minimum_firmware");
    write_refused::<Dev<READBACK_OMIT>>("readback");
    write_refused::<Dev<VARIANT_OMIT>>("variant_set");
    write_refused::<Dev<COMPAT_OMIT>>("model_compatibility");
}

#[test]
fn a_hook_that_declares_what_the_dictionary_does_not_is_refused_for_each_section() {
    write_refused::<Dev<MIN_EXTRA>>("minimum_firmware");
    write_refused::<Dev<READBACK_EXTRA>>("readback");
    write_refused::<Dev<VARIANT_EXTRA>>("variant_set");
    write_refused::<Dev<COMPAT_EXTRA>>("model_compatibility");
    write_refused::<Dev<GENERATED_EXTRA>>("generated");
    write_refused::<Dev<REQUEST_WRITE_EXTRA>>("request_write");
    write_refused::<Dev<OPERATOR_EXTRA>>("operator_values");
}

#[test]
fn the_live_set_and_restore_hooks_are_in_the_check_of_a_write_too() {
    // the write is of a model whose dictionary declares them: the check runs for the identity of the run
    for (b, d) in [(false, "dry"), (true, "live")] {
        let dd = dir(&format!("tc1f-write-{d}"));
        let bench = Bench::new(FakeRadio::new(image("TC1F", "1.01", SIZE_A)));
        let mut img = image("TC1F", "1.01", SIZE_A);
        img[200] = 0x5a;
        for (what, section) in [
            ("omit-live", "live_set"),
            ("extra-live", "live_set"),
            ("omit-restore", "restore"),
            ("extra-restore", "restore"),
        ] {
            let r = match what {
                "omit-live" => Driver::<Dev<LIVE_OMIT>>::new(options(&dd, b)).write(
                    img.clone(),
                    &mut bench.clone(),
                    &mut bench.clock(),
                ),
                "extra-live" => Driver::<Dev<LIVE_EXTRA>>::new(options(&dd, b)).write(
                    img.clone(),
                    &mut bench.clone(),
                    &mut bench.clock(),
                ),
                "omit-restore" => Driver::<Dev<RESTORE_OMIT>>::new(options(&dd, b)).write(
                    img.clone(),
                    &mut bench.clone(),
                    &mut bench.clock(),
                ),
                _ => Driver::<Dev<RESTORE_EXTRA>>::new(options(&dd, b)).write(
                    img.clone(),
                    &mut bench.clone(),
                    &mut bench.clock(),
                ),
            };
            refused(&r.expect_err("refused"), section);
            nothing_happened(&bench, &dd, what);
        }
    }
}

#[test]
fn a_live_set_is_refused_for_a_hook_that_differs_from_the_dictionary() {
    live_set_refused::<Dev<LIVE_OMIT>>("live_set");
    live_set_refused::<Dev<LIVE_EXTRA>>("live_set");
    live_set_refused::<Dev<LIVE_LINK_DROPPED>>("live_set");
    live_set_refused::<Dev<MIN_OMIT>>("minimum_firmware");
    live_set_refused::<Dev<RESTORE_OMIT>>("restore");
}

#[test]
fn a_restore_is_refused_at_its_write_step_for_a_hook_that_differs_from_the_dictionary() {
    restore_refused::<Dev<RESTORE_EXTRA>>("restore");
    // a hook that omits the restore declaration is a `pack` error that names the section, not restore-not-declared
    restore_refused::<Dev<RESTORE_OMIT>>("restore");
    restore_refused::<Dev<LIVE_OMIT>>("live_set");
    restore_refused::<Dev<MIN_OMIT>>("minimum_firmware");
    restore_refused::<Dev<VARIANT_EXTRA>>("variant_set");
    restore_refused::<Dev<COMPAT_OMIT>>("model_compatibility");
    restore_refused::<Dev<GENERATED_EXTRA>>("generated");
    restore_refused::<Dev<REQUEST_WRITE_EXTRA>>("request_write");
    restore_refused::<Dev<OPERATOR_EXTRA>>("operator_values");
}

#[test]
fn a_model_access_hook_that_allows_more_or_less_than_the_dictionary_is_refused() {
    use super::doubles::{TcAccessLess, TcAccessMore};
    write_refused::<TcAccessMore>("model_access");
    write_refused::<TcAccessLess>("model_access");
    live_set_refused::<TcAccessMore>("model_access");
    live_set_refused::<TcAccessLess>("model_access");
    restore_refused::<TcAccessMore>("model_access");
    restore_refused::<TcAccessLess>("model_access");
    // the refusal comes before the backup folder is probed: a folder that does not exist gives the same error
    let missing = dir("access-no-folder").join("missing");
    let b = Bench::new(FakeRadio::new(held()));
    let r = Driver::<TcAccessMore>::new(options(&missing, true)).write(
        edited(),
        &mut b.clone(),
        &mut b.clock(),
    );
    refused(&r.expect_err("refused"), "model_access");
    assert!(b.events.borrow().is_empty() && !missing.exists());
}

#[test]
fn a_protocol_text_that_does_not_load_is_refused_before_any_line_opens() {
    use super::doubles::TcBadPlan;
    write_refused::<TcBadPlan>("");
    live_set_refused::<TcBadPlan>("");
    // a restore with such a pack ends before its write step and sends nothing
    let d = dir("rs-bad-plan");
    let b = Bench::new(FakeRadio::new(image("TC1F", "1.01", SIZE_A)));
    let mut flag = b.radio.borrow().interrupt_flag();
    let r = Driver::<TcBadPlan>::new(options(&d, true)).restore(
        &edited(),
        &[("squelch", json!(4))],
        &mut b.clone(),
        &mut b.clock(),
        &mut flag,
    );
    assert!(r.is_err());
    nothing_happened(&b, &d, "restore with a protocol that does not load");
}

#[test]
fn the_double_that_follows_every_hook_passes_the_check() {
    let d = dir("same");
    let b = Bench::new(FakeRadio::new(held()));
    let r = Driver::<Dev<SAME>>::new(options(&d, false)).write(
        edited(),
        &mut b.clone(),
        &mut b.clock(),
    );
    assert!(matches!(r, Ok(Report::DryRun(_))), "{r:?}");
    let b = Bench::new(FakeRadio::new(image("TC1F", "1.01", SIZE_A)));
    let id = Identity {
        model: "TC1F".to_string(),
        firmware: "1.01".to_string(),
        size: SIZE_A,
    };
    let r = Driver::<Dev<SAME>>::new(options(&d, false)).live_set(
        &id,
        &[("squelch", json!(3))],
        &mut b.clone(),
        &mut b.clock(),
    );
    assert!(r.is_ok(), "{r:?}");
}

#[test]
fn the_check_runs_again_for_the_radio_when_its_identity_differs_from_the_image() {
    // the image is a TC1A, the radio a TC1D (a declared variant pair, confirmed): the hook matches the dictionary for
    // the TC1A and leaves the TC1D's declaration out
    let d = dir("backup-identity");
    let b = Bench::new(FakeRadio::new(image("TC1D", "1.01", SIZE_A)));
    let r = Driver::<Dev<READBACK_OMIT_FOR_TC1D>>::new(options(&d, true))
        .confirm_variant(true)
        .write(edited(), &mut b.clone(), &mut b.clock());
    refused(&r.expect_err("refused after the backup read"), "readback");
    assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0, "no backup file");
    assert_eq!(b.write_frames(), 0);
    assert!(
        b.sent()
            .iter()
            .all(|f| f.path == rigpack_proto::GatePath::Read),
        "only the backup read was sent"
    );
    // with equal identities the check runs once and the run is unchanged
    let b = Bench::new(FakeRadio::new(held()));
    let d2 = dir("backup-identity-equal");
    let r = Driver::<Dev<READBACK_OMIT_FOR_TC1D>>::new(options(&d2, true)).write(
        edited(),
        &mut b.clone(),
        &mut b.clock(),
    );
    assert!(matches!(r, Ok(Report::Written(_))), "{r:?}");
}
