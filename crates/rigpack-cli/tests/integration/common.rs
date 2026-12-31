//! The test product, the runner and the fixture lists.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde_json::{json, Value};

use rigpack_cli::{Extension, Product, RadioEntry, RadioIo};
use rigpack_codec::Kit;
use rigpack_conformance::fixtures;
use rigpack_io::{
    Clock, FakeOpener, FakePacketOpener, IoError, Opener, PacketOpener, PacketTransport,
    StreamTransport, Transcript,
};
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toyclone::TOYCLONE;
use rigpack_pack_toypacket::{TpGate, TOYPACKET};
use rigpack_spec::validate::Schemas;

pub static KIT: Kit = Kit::new(&[&TOYCLONE, &TOYPACKET]);

pub static PRODUCT: Product = Product {
    name: "toykit",
    version: "0.0.1",
    about: "The integration test product",
    kit: &KIT,
    extensions: &[
        &crate::extension::HELLO as &dyn Extension,
        &crate::extension::HELLO_READ as &dyn Extension,
    ],
    radios: &RADIOS,
};

pub static RADIOS: [RadioEntry; 2] = [
    RadioEntry::of::<TcGate>(rigpack_pack_toyclone::driver::expected_identity),
    RadioEntry::of::<TpGate>(rigpack_pack_toypacket::driver::expected_identity),
];

/// The two packs: the directory of their fixtures and the extensions of their byte files.
pub const PACKS: [(&str, &[&str]); 2] = [
    ("toyclone", &["tcimg", "tcx", "tcb", "tcl", "tcn"]),
    ("toypacket", &["tpimg", "tpc", "tps", "tpn", "tpk", "tpq"]),
];

pub struct Out {
    pub code: u8,
    pub out: String,
    pub err: String,
}

impl Out {
    /// Stdout as one JSON value (the `schema` subcommand prints one pretty-printed value).
    pub fn json_lines_pretty(&self) -> Value {
        serde_json::from_str(&self.out).unwrap_or_else(|e| panic!("{:?}: {e}", self.out))
    }

    /// The lines of stdout, each one a JSON value.
    pub fn json_lines(&self) -> Vec<Value> {
        self.out
            .lines()
            .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("{l:?}: {e}")))
            .collect()
    }
}

pub fn cli(args: &[&str]) -> Out {
    let mut full = vec!["toykit".to_owned()];
    full.extend(args.iter().map(|s| (*s).to_owned()));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = rigpack_cli::run(&PRODUCT, &full, &mut out, &mut err);
    Out {
        code,
        out: String::from_utf8(out).unwrap(),
        err: String::from_utf8(err).unwrap(),
    }
}

pub fn root(pack: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../conformance")
        .join(pack)
}

/// The file fixtures of a pack: (name, path).
pub fn files(pack: &str, exts: &[&str]) -> Vec<(String, PathBuf)> {
    fixtures(&root(pack).join("files"), exts)
}

pub fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// A temporary directory, removed at the end.
pub struct Dir(pub PathBuf);

impl Dir {
    pub fn new(name: &str) -> Dir {
        let p = std::env::temp_dir().join(format!("rigpack-cli-it-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Dir(p)
    }
    pub fn path(&self, name: &str) -> String {
        s(&self.0.join(name))
    }
    pub fn get(&self, name: &str) -> Vec<u8> {
        std::fs::read(self.0.join(name)).unwrap()
    }
    pub fn has(&self, name: &str) -> bool {
        self.0.join(name).exists()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Check `value` against `$defs/<def>` of the CLI result schema. The schema file is read from `spec/schema/`.
pub fn assert_cli(def: &str, value: &Value) {
    let mut set: HashMap<&'static str, Value> = HashMap::new();
    let text = include_str!("../../../../spec/schema/cli_results.schema.json");
    set.insert(
        "cli_results.schema.json",
        serde_json::from_str(text).unwrap(),
    );
    set.insert(
        "$probe.schema.json",
        json!({"$ref": format!("cli_results.schema.json#/$defs/{def}")}),
    );
    let errors = Schemas::new(&set).validate("$probe.schema.json", value, 6);
    assert!(errors.is_empty(), "{def}: {value}: {errors:?}");
}

/// A virtual clock: nothing waits.
struct NoClock;

impl Clock for NoClock {
    fn sleep(&mut self, _ms: u64) {}
}

/// A fake opener the test keeps a handle on.
struct SharedStream(Rc<RefCell<FakeOpener>>);

impl Opener for SharedStream {
    fn open(&mut self) -> Result<Box<dyn StreamTransport>, IoError> {
        self.0.borrow_mut().open()
    }
}

struct SharedPacket(Rc<RefCell<FakePacketOpener>>);

impl PacketOpener for SharedPacket {
    fn open(&mut self) -> Result<Box<dyn PacketTransport>, IoError> {
        self.0.borrow_mut().open()
    }
}

/// The fake radios behind a run: the transcripts of a scenario for the serial line and for the USB device, and the
/// serial ports the lister reports. Nothing here opens a real port.
pub struct Rig {
    pub stream: Rc<RefCell<FakeOpener>>,
    pub packet: Rc<RefCell<FakePacketOpener>>,
    pub ports: Vec<Value>,
    /// When set, the port lister fails with this text.
    pub list_error: Option<String>,
    pub usb: bool,
    /// The serial line paths the shell asked an opener for.
    pub asked: Rc<RefCell<Vec<String>>>,
    /// The flow control each serial opener was asked for, in order.
    pub flows: Rc<RefCell<Vec<rigpack_proto::FlowControl>>>,
    pub listed: Rc<Cell<usize>>,
    /// The data base the run reports (ADR 0022): a folder of the rig's own, or an error a test sets.
    pub data_base: Rc<RefCell<Result<PathBuf, String>>>,
    base_dir: Rc<Dir>,
    /// When set, the packet radio is on the fake GATT peer instead of the USB fake.
    pub gatt: Option<Rc<RefCell<rigpack_io::GattFakeOpener>>>,
}

struct SharedGatt(Rc<RefCell<rigpack_io::GattFakeOpener>>);

impl PacketOpener for SharedGatt {
    fn open(&mut self) -> Result<Box<dyn rigpack_io::PacketTransport>, rigpack_io::IoError> {
        self.0.borrow_mut().open()
    }
}

impl Rig {
    /// The folder the product's default backups go to under the rig's data base: `<base>/toykit/backups`.
    pub fn default_backups(&self) -> PathBuf {
        self.base().join("toykit").join("backups")
    }

    /// The rig's data base.
    pub fn base(&self) -> PathBuf {
        self.base_dir.0.join("base")
    }

    /// The run finds no data folder: it reports this error.
    pub fn no_data_base(&self, message: &str) {
        *self.data_base.borrow_mut() = Err(message.to_owned());
    }

    /// The run's data base is `path`.
    pub fn set_data_base(&self, path: PathBuf) {
        *self.data_base.borrow_mut() = Ok(path);
    }

    pub fn new(stream: Vec<Transcript>, packet: Vec<Transcript>) -> Rig {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let base_dir = Rc::new(Dir::new(&format!("rig-base-{n}")));
        Rig {
            data_base: Rc::new(RefCell::new(Ok(base_dir.0.join("base")))),
            base_dir,
            stream: Rc::new(RefCell::new(FakeOpener::new(stream))),
            packet: Rc::new(RefCell::new(FakePacketOpener::new(packet))),
            ports: Vec::new(),
            list_error: None,
            usb: true,
            asked: Rc::default(),
            flows: Rc::default(),
            listed: Rc::default(),
            gatt: None,
        }
    }

    pub fn none() -> Rig {
        Rig::new(Vec::new(), Vec::new())
    }

    /// Opens of either fake so far.
    pub fn opens(&self) -> usize {
        self.stream.borrow().attempts() + self.packet.borrow().attempts()
    }

    /// The frames the fakes were sent: (stream, packet), over every line they handed out.
    pub fn sent(&self) -> Vec<(rigpack_proto::GatePath, Vec<u8>)> {
        let mut all = Vec::new();
        for l in self.stream.borrow().links() {
            all.extend(l.borrow().sent().iter().map(|f| (f.path, f.bytes.clone())));
        }
        for l in self.packet.borrow().links() {
            all.extend(l.borrow().sent().iter().map(|f| (f.path, f.bytes.clone())));
        }
        all
    }

    pub fn io(&self) -> RadioIo {
        let (stream, asked, listed) =
            (self.stream.clone(), self.asked.clone(), self.listed.clone());
        let flows = self.flows.clone();
        let ports = self.ports.clone();
        let list_error = self.list_error.clone();
        let packet = self.packet.clone();
        let data_base = self.data_base.clone();
        let gatt = self.gatt.clone();
        let maker: rigpack_cli::PacketMaker = if let Some(gatt) = gatt {
            Some(Box::new(move |_| {
                Box::new(SharedGatt(gatt.clone())) as Box<dyn PacketOpener>
            }))
        } else if self.usb {
            Some(Box::new(move |_| {
                Box::new(SharedPacket(packet.clone())) as Box<dyn PacketOpener>
            }))
        } else {
            None
        };
        RadioIo {
            list_ports: Box::new(move || {
                listed.set(listed.get() + 1);
                match &list_error {
                    Some(e) => Err(e.clone()),
                    None => Ok(ports.clone()),
                }
            }),
            stream: Box::new(move |port, _, flow| {
                asked.borrow_mut().push(port.to_owned());
                flows.borrow_mut().push(flow);
                Box::new(SharedStream(stream.clone()))
            }),
            packet: maker,
            clock: Box::new(NoClock),
            progress_out: None,
            progress_terminal: false,
            data_base: Box::new(move || data_base.borrow().clone()),
            sources: Box::new(|h, a| rigpack_io::sources::fixed().with_host(h, a)),
            interrupt: None,
            secrets: rigpack_cli::SecretIo::none(),
        }
    }

    /// [`Rig::run`] with the caller's interrupt handle, raised from the `ask`-th progress point on (`None`: no handle at
    /// all, as the CLI binary and the MCP server run).
    pub fn run_interrupted(&self, args: &[&str], ask: Option<usize>) -> Out {
        let mut full = vec!["toykit".to_owned()];
        full.extend(args.iter().map(|s| (*s).to_owned()));
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let mut io = self.io();
        if let Some(at) = ask {
            let mut asks = 0usize;
            io.set_interrupt(Box::new(move || {
                asks += 1;
                asks >= at
            }));
        }
        let code = rigpack_cli::run_with(&PRODUCT, &full, &mut io, &mut out, &mut err);
        Out {
            code,
            out: String::from_utf8(out).unwrap(),
            err: String::from_utf8(err).unwrap(),
        }
    }

    /// [`Rig::run`] with the given secret sources (ADR 0040 WP-A4): the run reads them only when it names one.
    pub fn run_secrets(&self, args: &[&str], secrets: rigpack_cli::SecretIo) -> Out {
        let mut full = vec!["toykit".to_owned()];
        full.extend(args.iter().map(|s| (*s).to_owned()));
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let mut io = self.io();
        io.secrets = secrets;
        let code = rigpack_cli::run_with(&PRODUCT, &full, &mut io, &mut out, &mut err);
        Out {
            code,
            out: String::from_utf8(out).unwrap(),
            err: String::from_utf8(err).unwrap(),
        }
    }

    pub fn run(&self, args: &[&str]) -> Out {
        let mut full = vec!["toykit".to_owned()];
        full.extend(args.iter().map(|s| (*s).to_owned()));
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = rigpack_cli::run_with(&PRODUCT, &full, &mut self.io(), &mut out, &mut err);
        Out {
            code,
            out: String::from_utf8(out).unwrap(),
            err: String::from_utf8(err).unwrap(),
        }
    }
}

/// The recorded sessions of `<pack>/driver/<scenario>/`, in file order, as the document and the transcript.
pub fn scenario(pack: &str, name: &str) -> Vec<(Value, Transcript)> {
    let dir = root(pack).join("driver").join(name);
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    files
        .iter()
        .map(|p| {
            let v: Value = serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap();
            let t = Transcript::from_json(&v).unwrap();
            (v, t)
        })
        .collect()
}

/// The recorded sessions of `<pack>/leave/<scenario>/` (ADR 0033 WP14), in file order, as the document and the transcript.
pub fn leave_scenario(pack: &str, name: &str) -> Vec<(Value, Transcript)> {
    let dir = root(pack).join("leave").join(name);
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    files
        .iter()
        .map(|p| {
            let v: Value = serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap();
            let t = Transcript::from_json(&v).unwrap();
            (v, t)
        })
        .collect()
}

/// The transcripts of a scenario.
pub fn transcripts(pack: &str, name: &str) -> Vec<Transcript> {
    scenario(pack, name).into_iter().map(|(_, t)| t).collect()
}

/// The device transcripts of a packet restore scenario, in order (none for a scenario that opens no device).
pub fn packet_restore(name: &str) -> Vec<Transcript> {
    let dir = root("toypacket").join("restore").join(name);
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.file_name().unwrap().as_encoded_bytes()[0].is_ascii_digit())
        .collect();
    files.sort();
    files
        .iter()
        .map(|p| {
            let v: Value = serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap();
            Transcript::from_json(&v).unwrap()
        })
        .collect()
}

/// A file of the conformance directory, by its path below `conformance/`.
pub fn conformance(rel: &str) -> PathBuf {
    root("toyclone").join("..").join(rel)
}

/// A fake port description that toyclone's rule classes as programming (made-up ids).
pub fn programming_port(name: &str) -> Value {
    json!({"name": name, "kind": "usb", "usb_vendor": "f00d", "usb_product": "beef"})
}

/// A fake port description that toypacket's rule classes as excluded.
pub fn excluded_port(name: &str) -> Value {
    json!({"name": name, "kind": "usb", "description": "A Toy Modem"})
}

/// A fake port description that no rule matches.
pub fn plain_port(name: &str) -> Value {
    json!({"name": name, "kind": "pci", "usb_vendor": "0001", "usb_product": "0002"})
}

#[test]
fn the_system_serial_opener_of_toyclone_is_made_with_its_declared_flow_control() {
    let rig = Rig::none();
    let _ = rig.run(&["identify", "--radio", "toyclone", "--port", "/dev/fake"]);
    assert_eq!(
        rig.flows.borrow().as_slice(),
        [rigpack_proto::FlowControl::None]
    );
}
