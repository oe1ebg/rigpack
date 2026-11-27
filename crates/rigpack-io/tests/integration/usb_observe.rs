//! The USB refusal on a held interface and the observed second IN endpoint (SPEC R10, R16, capability rows P35 and
//! P36): toypacket sessions through the packet driver over the fake USB backend.
//! Run with `cargo test -p rigpack-io --features integration,usb`.

#![cfg(feature = "usb")]

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

use rigpack_io::usb::fake::{FakeUsb, InStep};
use rigpack_io::usb::Observation;
use rigpack_io::{
    Clock, Control, Driver, DriverError, DriverOptions, DynPacket, IoError, Kind, PacketOpener,
    PacketTransport, Recorder, Transcript,
};
use rigpack_pack_toypacket::fake_radio::{FakeRadio, Reply, Who};
use rigpack_pack_toypacket::proto::protocol;
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::{
    DriverPack, GatedFrame, GatedVendorRequest, Millis, UsbSettings, VendorRequest,
};

use super::root;

struct Idle;

impl Clock for Idle {
    fn sleep(&mut self, _ms: Millis) {}
}

fn settings() -> UsbSettings {
    protocol().usb().unwrap().clone()
}

/// The image of the toypacket `success` scenario.
fn image() -> Vec<u8> {
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(root().join("MANIFEST.json")).unwrap()).unwrap();
    let key = manifest["files"]
        .as_object()
        .unwrap()
        .keys()
        .find(|k| k.starts_with("toypacket/driver/success/"))
        .unwrap();
    let doc: serde_json::Value =
        serde_json::from_slice(&fs::read(root().join(key)).unwrap()).unwrap();
    fs::read(root().join(doc["driver"]["image"].as_str().unwrap())).unwrap()
}

fn temp_dir(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("rigpack-usb-observe-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// A recorder that the test keeps a handle on after the driver took the transport.
type Tapped = Rc<RefCell<Recorder<DynPacket>>>;

struct Rec(Tapped);

impl PacketTransport for Rec {
    fn send(&mut self, frame: GatedFrame) -> rigpack_io::Result<()> {
        self.0.borrow_mut().send(frame)
    }
    fn recv(&mut self, timeout: Millis, max_len: usize) -> rigpack_io::Result<Vec<u8>> {
        self.0.borrow_mut().recv(timeout, max_len)
    }
    fn now(&self) -> Millis {
        self.0.borrow().now()
    }
    fn apply(&mut self, control: Control) -> rigpack_io::Result<()> {
        self.0.borrow_mut().apply(control)
    }
    fn reset(&mut self) -> rigpack_io::Result<()> {
        self.0.borrow_mut().reset()
    }
    fn vendor_requests(&self, control: &Control) -> rigpack_io::Result<Vec<VendorRequest>> {
        self.0.borrow().vendor_requests(control)
    }
    fn vendor(&mut self, request: GatedVendorRequest) -> rigpack_io::Result<Vec<u8>> {
        self.0.borrow_mut().vendor(request)
    }
}

/// Wraps every transport of the USB opener in a recorder.
struct Recording {
    inner: rigpack_io::usb::UsbOpener,
    taps: Rc<RefCell<Vec<Tapped>>>,
}

impl PacketOpener for Recording {
    fn open(&mut self) -> rigpack_io::Result<Box<dyn PacketTransport>> {
        let t = self.inner.open()?;
        let tap = Rc::new(RefCell::new(rigpack_io::Tap::record(DynPacket(t))));
        self.taps.borrow_mut().push(Rc::clone(&tap));
        Ok(Box::new(Rec(tap)))
    }
}

struct Run {
    image: Vec<u8>,
    sha256: String,
    transcripts: Vec<Transcript>,
    outs: Vec<(u8, Vec<u8>)>,
    log: Vec<Observation>,
    in_endpoints: Vec<u8>,
}

/// A toypacket read over the fake USB; `extra` packets arrive on the observed endpoint after each OUT transfer.
fn read(extra: bool) -> Run {
    let image = image();
    let s = settings();
    let observed = s.observed_endpoint_in.unwrap();
    let fake = FakeUsb::new();
    fake.plug(s.device.vendor_id, s.device.product_id, 64);
    let mut radio = FakeRadio::new(image.clone(), Who::Normal);
    if extra {
        let mut n = 0u8;
        fake.respond_on(observed, move |_| {
            n += 1;
            vec![InStep::Packet(vec![0xEE, n])]
        });
    }
    fake.respond_with_steps(move |out| match radio.handle(out) {
        Reply::Packet(p) => vec![InStep::Packet(p)],
        Reply::Silence => vec![],
        Reply::Gone => vec![InStep::Disconnect],
    });
    let taps = Rc::new(RefCell::new(Vec::new()));
    let usb = fake.opener(s, Box::new(Idle));
    let log = usb.observation_log();
    let mut opener = Recording {
        inner: usb,
        taps: Rc::clone(&taps),
    };
    let identity = TpGate::identity(&image).unwrap();
    let dir = temp_dir(if extra { "extra" } else { "plain" });
    let got = Driver::<TpGate>::new(DriverOptions {
        backup_dir: Some(dir.clone()),
        ..DriverOptions::default()
    })
    .read_packets(&identity, &mut opener, &mut Idle)
    .unwrap();
    fs::remove_dir_all(&dir).unwrap();
    let transcripts = taps
        .borrow()
        .iter()
        .map(|t| t.borrow().transcript(Kind::Packet))
        .collect();
    let log = log.borrow().clone();
    Run {
        image: got.image,
        sha256: got.sha256,
        transcripts,
        outs: fake.outs(),
        log,
        in_endpoints: fake.in_transfers(),
    }
}

#[test]
fn a_toypacket_read_and_identify_end_with_the_interface_held_refusal() {
    let s = settings();
    let image = image();
    let fake = FakeUsb::new();
    fake.plug(s.device.vendor_id, s.device.product_id, 64);
    fake.hold_interface(s.interface);
    let mut opener = fake.opener(s.clone(), Box::new(Idle));
    let identity = TpGate::identity(&image).unwrap();
    let dir = temp_dir("held");

    let e = Driver::<TpGate>::new(DriverOptions {
        backup_dir: Some(dir.clone()),
        ..DriverOptions::default()
    })
    .read_packets(&identity, &mut opener, &mut Idle)
    .unwrap_err();
    let text = e.to_string();
    assert!(
        text.contains("interface-held") && text.contains(&format!("interface {}", s.interface)),
        "{text}"
    );
    assert!(
        matches!(e, DriverError::Io(IoError::InterfaceHeld { .. })),
        "{e:?}"
    );

    let e = Driver::<TpGate>::new(DriverOptions::default())
        .identify_packets(&mut opener, &mut Idle)
        .unwrap_err();
    assert!(e.to_string().contains("interface-held"), "{e}");
    fs::remove_dir_all(&dir).unwrap();

    assert!(fake.outs().is_empty());
    assert!(fake.claimed().is_empty());
    assert!(fake.in_transfers().is_empty());
    assert!(fake.is_held(s.interface), "nothing was detached");
}

#[test]
fn extra_packets_on_the_observed_endpoint_change_nothing_but_the_log() {
    let plain = read(false);
    let extra = read(true);
    assert_eq!(plain.image, extra.image);
    assert_eq!(plain.sha256, extra.sha256);
    assert_eq!(plain.transcripts, extra.transcripts);
    assert!(!plain.transcripts.is_empty());
    assert_eq!(plain.outs, extra.outs);
    assert!(plain.log.is_empty());
    assert!(!extra.log.is_empty());
    assert!(extra.log.iter().all(|o| o.endpoint == 0x83));
    // arrival order: the counter of the extra packets runs 1, 2, 3, ...
    let counters: Vec<u8> = extra.log.iter().map(|o| o.bytes[1]).collect();
    let mut sorted = counters.clone();
    sorted.sort_unstable();
    assert_eq!(counters, sorted);
    assert_eq!(usize::from(*counters.last().unwrap()), extra.outs.len());
    assert!(plain.in_endpoints.iter().all(|e| *e == 0x82 || *e == 0x83));
}
