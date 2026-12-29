//! The declaration check of the write driver over the toypacket pack (R10.16): the hooks of `generated`,
//! `request_write` and `operator_values`, left at their default while the dictionary declares the section. The double
//! follows toypacket's hooks except for the one that its const parameter names.

use rigpack_pack_toypacket::fake_radio::FakeRadio;
use rigpack_pack_toypacket::{image as tp_image, tp_codec, TpGate};
use rigpack_proto::{
    ApprovedImage, DriverPack, GatePack, GeneratedValues, Identity, Machine, OperatorSlot,
    OperatorValues, ProtoError, Readback, Refinement, RequestWrite, Resolver, Restore, Session,
    UnlockEntry,
};
use rigpack_spec::Region;
use serde_json::json;

use super::driver::backup_dir;
use crate::tests::bench::PacketBench;
use crate::{Driver, DriverError, DriverOptions, Report};

const GENERATED_OMIT: u8 = 1;
const REQUEST_WRITE_OMIT: u8 = 2;
const OPERATOR_OMIT: u8 = 3;
const SAME: u8 = 0;

struct Dev<const S: u8>;

impl<const S: u8> GatePack for Dev<S> {
    const ID: &'static str = <TpGate as GatePack>::ID;
    const PROTOCOL: &'static str = <TpGate as GatePack>::PROTOCOL;
    const REFINEMENTS: &'static [Refinement] = <TpGate as GatePack>::REFINEMENTS;
    const RESOLVERS: &'static [Resolver] = <TpGate as GatePack>::RESOLVERS;
}

impl<const S: u8> DriverPack for Dev<S> {
    fn identity(image: &[u8]) -> Option<Identity> {
        TpGate::identity(image)
    }
    fn model_access(model: &str) -> rigpack_proto::ModelAccess {
        TpGate::model_access(model)
    }
    fn spec() -> &'static rigpack_spec::Spec {
        <TpGate as DriverPack>::spec()
    }
    fn event_defs() -> Vec<rigpack_proto::EventDef> {
        TpGate::event_defs()
    }
    fn readback(identity: &Identity) -> Readback {
        TpGate::readback(identity)
    }
    fn generated(identity: &Identity) -> GeneratedValues {
        match S {
            GENERATED_OMIT => GeneratedValues::default(),
            _ => TpGate::generated(identity),
        }
    }
    fn request_write(identity: &Identity) -> Option<RequestWrite> {
        match S {
            REQUEST_WRITE_OMIT => None,
            _ => TpGate::request_write(identity),
        }
    }
    fn operator_slots(identity: &Identity) -> Vec<OperatorSlot> {
        match S {
            OPERATOR_OMIT => Vec::new(),
            _ => TpGate::operator_slots(identity),
        }
    }
    fn restore(identity: &Identity) -> Option<Restore> {
        TpGate::restore(identity)
    }
    fn read_machine(identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
        TpGate::read_machine(identity)
    }
    fn write_machine_with(
        identity: &Identity,
        image: ApprovedImage,
        values: &OperatorValues,
    ) -> Result<Box<dyn Machine>, ProtoError> {
        TpGate::write_machine_with(identity, image, values)
    }
    fn write_machine(
        identity: &Identity,
        image: ApprovedImage,
    ) -> Result<Box<dyn Machine>, ProtoError> {
        TpGate::write_machine(identity, image)
    }
    fn session(identity: &Identity) -> Session<'_> {
        TpGate::session(identity)
    }
    fn regions(identity: &Identity) -> &'static [Region] {
        TpGate::regions(identity)
    }
    fn announced(frame: &[u8]) -> Option<(&'static str, u64)> {
        TpGate::announced(frame)
    }
    fn identify_machine() -> Result<Box<dyn Machine>, ProtoError> {
        TpGate::identify_machine()
    }
    fn unlock_frame(identity: &Identity, entry: &UnlockEntry) -> Option<Vec<u8>> {
        TpGate::unlock_frame(identity, entry)
    }
    fn relock_frame(identity: &Identity, entry: &UnlockEntry) -> Option<Vec<u8>> {
        TpGate::relock_frame(identity, entry)
    }
    fn accepts_unlock_answer(entry: &UnlockEntry, answer: &[u8]) -> bool {
        TpGate::accepts_unlock_answer(entry, answer)
    }
    fn accepts_relock_answer(entry: &UnlockEntry, answer: &[u8]) -> bool {
        TpGate::accepts_relock_answer(entry, answer)
    }
}

fn image(channel: &str, model: &str, firmware: &str) -> Vec<u8> {
    let doc = json!({
        "header": {"magic": "TPKT", "model_code": model, "firmware": firmware},
        "directory": [
            {"table": "channels", "flags": 0, "record_size": 16},
            {"table": "zones", "flags": 0, "record_size": 20},
            {"table": "settings", "flags": 0, "record_size": 12}],
        "channels": [
            {"freq_khz": 446006, "name": "Home", "mode": "NFM", "power": 2, "dwell_ms": 300},
            {"freq_khz": 145500, "name": "Rel", "mode": "FM", "power": 1, "dwell_ms": 0},
            {"freq_khz": 433500, "name": channel, "mode": 7, "power": 3, "dwell_ms": 5000},
            {"freq_khz": 118250, "name": "Air", "mode": "AM", "power": 0, "dwell_ms": 120}],
        "zones": [
            {"name": "Local", "members": 3, "first_channel": 0, "locked": false, "depth": 2},
            {"name": "Far", "members": 1, "first_channel": 3, "locked": true, "depth": 8}],
        "settings": {"pin": 7316, "volume": 11, "language": "de", "label": "Base"},
    });
    tp_image::encode(&tp_codec(), &doc).unwrap()
}

fn write<P: DriverPack + 'static>(
    model: &str,
    firmware: &str,
    live: bool,
) -> (Result<Report, DriverError>, PacketBench, usize) {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = backup_dir(&format!("decl-packets-{model}-{live}-{n}"));
    let bench = PacketBench::new(FakeRadio::new(
        image("Dor1", model, firmware),
        rigpack_pack_toypacket::fake_radio::Who::Normal,
    ));
    let options = DriverOptions {
        live,
        backup_dir: Some(dir.clone()),
        reconnect_attempts: 2,
        reconnect_delay_ms: 10,
        ..DriverOptions::default()
    };
    let r = Driver::<P>::new(options).write_packets(
        image("Dor2", model, firmware),
        &mut bench.clone(),
        &mut bench.clock(),
    );
    let stored = std::fs::read_dir(&dir).map_or(0, |d| d.count());
    std::fs::remove_dir_all(&dir).unwrap();
    (r, bench, stored)
}

fn refused<P: DriverPack + 'static>(model: &str, firmware: &str, section: &str) {
    for live in [false, true] {
        let (r, bench, stored) = write::<P>(model, firmware, live);
        let e = r.expect_err("the write is refused");
        assert!(matches!(e, DriverError::Pack(_)), "{e:?}");
        assert!(e.to_string().contains(section), "{section}: {e}");
        assert_eq!(stored, 0, "no backup");
        assert!(bench.frames().is_empty(), "no frame");
    }
}

#[test]
fn a_hook_left_at_its_default_is_refused_where_toypacket_declares_the_section() {
    refused::<Dev<GENERATED_OMIT>>("TP1B", "1.01", "generated");
    refused::<Dev<REQUEST_WRITE_OMIT>>("TP1A", "RQ-1.0", "request_write");
    refused::<Dev<OPERATOR_OMIT>>("TP1A", "ID-1.0", "operator_values");
}

#[test]
fn the_double_that_follows_every_hook_passes_the_check() {
    for (model, firmware) in [("TP1B", "1.01"), ("TP1A", "RQ-1.0")] {
        let (r, ..) = write::<Dev<SAME>>(model, firmware, false);
        assert!(matches!(r, Ok(Report::DryRun(_))), "{model}: {r:?}");
    }
}
