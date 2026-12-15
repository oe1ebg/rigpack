//! The fake radios of the Python tests (feature `fake-radios`, off by default; ADR 0024 decision D6).
//!
//! The submodule `_fake` has `ports`, `read`, `read_diagnostic`, `read_record`, `files_list`, `files_export`, `device_info`, `write`, `restore` and `identify` with the parameters of the real ones plus the recorded
//! sessions to play (`stream` for a serial radio, `packet` for a USB radio) and a `data_base` folder. They run the same
//! path as the real ones, `rigpack_cli::run_with`, with a `RadioIo` whose openers play the transcripts. They return the
//! result with the number of opens and the frames the fakes were sent. A failure is raised with the attributes `opens`
//! and `sent`. No environment variable and no option selects a fake, and this file is not compiled without the feature.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use pyo3::prelude::*;
use pyo3::types::{PyList, PyModule};
use rigpack_cli::{PacketMaker, RadioIo};
use rigpack_io::{
    Clock, FakeOpener, FakePacketOpener, GattFakeOpener, IoError, Opener, PacketOpener,
    PacketTransport, StreamTransport, Transcript,
};
use rigpack_py::radio::{
    device_info_with, files_with, identify_with, items_of, ports_with, read_diagnostic_with,
    read_record_with, read_with, restore_with, write_with, DeviceInfoArgs, DiagnosticArgs,
    FilesArgs, IdentifyArgs, ReadArgs, RecordArgs, RestoreArgs, WriteArgs,
};
use serde_json::Value;

/// A clock that never waits.
struct NoClock;

impl Clock for NoClock {
    fn sleep(&mut self, _ms: u64) {}
}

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

/// The MTU of the GATT transcripts of the conformance corpus.
const GATT_MTU: u16 = 23;

struct SharedGatt(Rc<RefCell<GattFakeOpener>>);

impl PacketOpener for SharedGatt {
    fn open(&mut self) -> Result<Box<dyn PacketTransport>, IoError> {
        self.0.borrow_mut().open()
    }
}

/// The fakes behind one call, with what the call did to them.
struct Rig {
    stream: Rc<RefCell<FakeOpener>>,
    packet: Rc<RefCell<FakePacketOpener>>,
    ports: Vec<Value>,
    data_base: Option<PathBuf>,
    listed: Rc<Cell<usize>>,
}

fn transcripts(py: Python<'_>, paths: Option<Vec<PathBuf>>) -> PyResult<Vec<Transcript>> {
    let mut all = Vec::new();
    for p in paths.unwrap_or_default() {
        let bytes = std::fs::read(&p)
            .map_err(|e| rigpack_py_request(py, format!("{}: {e}", p.display())))?;
        let v: Value = serde_json::from_slice(&bytes)
            .map_err(|e| rigpack_py_request(py, format!("{}: {e}", p.display())))?;
        all.push(
            Transcript::from_json(&v)
                .map_err(|e| rigpack_py_request(py, format!("{}: {e}", p.display())))?,
        );
    }
    Ok(all)
}

fn rigpack_py_request(py: Python<'_>, message: String) -> PyErr {
    rigpack_py::from_core(py, &rigpack_codec::Error::Request(message))
}

impl Rig {
    fn new(
        py: Python<'_>,
        stream: Option<Vec<PathBuf>>,
        packet: Option<Vec<PathBuf>>,
        data_base: Option<PathBuf>,
        ports: Vec<Value>,
    ) -> PyResult<Rig> {
        Ok(Rig {
            stream: Rc::new(RefCell::new(FakeOpener::new(transcripts(py, stream)?))),
            packet: Rc::new(RefCell::new(FakePacketOpener::new(transcripts(
                py, packet,
            )?))),
            ports,
            data_base,
            listed: Rc::default(),
        })
    }

    /// [`Rig::io`] whose packet radio is on the fake GATT peer, one GATT transcript of toypacket per open.
    fn io_gatt(
        &self,
        py: Python<'_>,
        ask: Option<usize>,
        gatt: Option<Vec<PathBuf>>,
    ) -> PyResult<RadioIo> {
        let mut io = self.io_interrupted(ask);
        if gatt.is_some() {
            let ble = rigpack_pack_toypacket::proto::protocol()
                .ble()
                .ok_or_else(|| rigpack_py_request(py, "no ble link is declared".to_owned()))?
                .clone();
            let opener = Rc::new(RefCell::new(GattFakeOpener::new(
                transcripts(py, gatt)?,
                &ble,
                GATT_MTU,
            )));
            io.packet = Some(Box::new(move |_| {
                Box::new(SharedGatt(opener.clone())) as Box<dyn PacketOpener>
            }));
        }
        Ok(io)
    }

    fn io(&self) -> RadioIo {
        let (stream, packet) = (self.stream.clone(), self.packet.clone());
        let (ports, listed) = (self.ports.clone(), self.listed.clone());
        let base = self.data_base.clone();
        let maker: PacketMaker = Some(Box::new(move |_| {
            Box::new(SharedPacket(packet.clone())) as Box<dyn PacketOpener>
        }));
        RadioIo {
            list_ports: Box::new(move || {
                listed.set(listed.get() + 1);
                Ok(ports.clone())
            }),
            stream: Box::new(move |_, _, _| Box::new(SharedStream(stream.clone()))),
            packet: maker,
            clock: Box::new(NoClock),
            progress_out: None,
            progress_terminal: false,
            data_base: Box::new(move || {
                base.clone()
                    .ok_or_else(|| "no data folder; name a folder with backup_dir".to_owned())
            }),
            sources: Box::new(|h, a| rigpack_io::sources::fixed().with_host(h, a)),
            interrupt: None,
            // no stdin and no terminal; only a variable that a run names is read
            secrets: rigpack_cli::SecretIo {
                env: rigpack_cli::SecretIo::system().env,
                ..rigpack_cli::SecretIo::none()
            },
        }
    }

    /// [`Rig::io`] with a Ctrl-C that arrives at the `ask`-th progress point (counted from 1, and on every later one):
    /// it is delivered to the interpreter as a real SIGINT is, and the binding's own signal check takes it.
    fn io_interrupted(&self, ask: Option<usize>) -> RadioIo {
        let mut io = self.io();
        if let Some(at) = ask {
            let mut asks = 0usize;
            io.set_interrupt(Box::new(move || {
                asks += 1;
                if asks >= at {
                    rigpack_py::radio::simulate_ctrl_c();
                }
                rigpack_py::radio::signal_pending()
            }));
        }
        io
    }

    fn opens(&self) -> usize {
        self.stream.borrow().attempts() + self.packet.borrow().attempts()
    }

    /// The frames the fakes were sent: (gate path, hex), over every line they handed out.
    fn sent(&self) -> Vec<(String, String)> {
        let mut all = Vec::new();
        let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
        for l in self.stream.borrow().links() {
            all.extend(
                l.borrow()
                    .sent()
                    .iter()
                    .map(|f| (format!("{:?}", f.path).to_lowercase(), hex(&f.bytes))),
            );
        }
        for l in self.packet.borrow().links() {
            all.extend(
                l.borrow()
                    .sent()
                    .iter()
                    .map(|f| (format!("{:?}", f.path).to_lowercase(), hex(&f.bytes))),
            );
        }
        all
    }

    /// The result with `opens` and `sent`, or the error with the two attached.
    fn finish<'py>(
        &self,
        py: Python<'py>,
        r: PyResult<Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let sent = PyList::new(py, self.sent())?;
        match r {
            Ok(v) => Ok((v, self.opens(), sent).into_pyobject(py)?.into_any()),
            Err(e) => {
                let value = e.value(py);
                value.setattr("opens", self.opens())?;
                value.setattr("sent", sent)?;
                Err(e)
            }
        }
    }
}

/// The ports the fake lister reports: `names` (plain names) and `described` (dicts of text values: `name`, and the
/// optional `kind`, `usb_vendor`, `usb_product`, `description`), classified as the real `ports` does.
#[pyfunction]
#[pyo3(signature = (*, names=None, described=None, include_all=false))]
fn ports(
    py: Python<'_>,
    names: Option<Vec<String>>,
    described: Option<Vec<std::collections::HashMap<String, String>>>,
    include_all: bool,
) -> PyResult<Bound<'_, PyAny>> {
    let mut found: Vec<Value> = names
        .unwrap_or_default()
        .into_iter()
        .map(|n| serde_json::json!({ "name": n }))
        .collect();
    found.extend(
        described
            .unwrap_or_default()
            .into_iter()
            .map(|m| serde_json::json!(m)),
    );
    let rig = Rig::new(py, None, None, None, found)?;
    let r = ports_with(py, &mut rig.io(), include_all);
    rig.finish(py, r)
}

/// `read` over the fakes.
#[pyfunction]
#[pyo3(signature = (radio, model, *, port=None, out=None, backup_dir=None, force=false, mode=None, secret=None, secret_env=None, stream=None, packet=None, data_base=None, interrupt_ask=None, gatt=None))]
#[allow(clippy::too_many_arguments)]
fn read<'py>(
    py: Python<'py>,
    radio: &str,
    model: &str,
    port: Option<&str>,
    out: Option<PathBuf>,
    backup_dir: Option<PathBuf>,
    force: bool,
    mode: Option<&str>,
    secret: Option<&Bound<'py, PyAny>>,
    secret_env: Option<&Bound<'py, PyAny>>,
    stream: Option<Vec<PathBuf>>,
    packet: Option<Vec<PathBuf>>,
    data_base: Option<PathBuf>,
    interrupt_ask: Option<usize>,
    gatt: Option<Vec<PathBuf>>,
) -> PyResult<Bound<'py, PyAny>> {
    let (secret, secret_env) = rigpack_py::radio::secret_pair(py, secret, secret_env)?;
    let rig = Rig::new(py, stream, packet, data_base, Vec::new())?;
    let args = ReadArgs {
        secret: secret.as_deref(),
        secret_env: secret_env.as_deref(),
        radio,
        model,
        port,
        out: out.as_deref(),
        backup_dir: backup_dir.as_deref(),
        force,
        mode,
    };
    let mut io = rig.io_gatt(py, interrupt_ask, gatt)?;
    let r = rigpack_py::guard(py, || read_with(py, &mut io, &args));
    rig.finish(py, r)
}

/// `read_diagnostic` over the fakes.
#[pyfunction]
#[pyo3(signature = (radio, model, region, *, port=None, backup_dir=None, stream=None, packet=None, data_base=None))]
#[allow(clippy::too_many_arguments)]
fn read_diagnostic<'py>(
    py: Python<'py>,
    radio: &str,
    model: &str,
    region: u32,
    port: Option<&str>,
    backup_dir: Option<PathBuf>,
    stream: Option<Vec<PathBuf>>,
    packet: Option<Vec<PathBuf>>,
    data_base: Option<PathBuf>,
) -> PyResult<Bound<'py, PyAny>> {
    let rig = Rig::new(py, stream, packet, data_base, Vec::new())?;
    let args = DiagnosticArgs {
        radio,
        model,
        region,
        port,
        backup_dir: backup_dir.as_deref(),
    };
    let r = rigpack_py::guard(py, || read_diagnostic_with(py, &mut rig.io(), &args));
    rig.finish(py, r)
}

/// `read_record` over the fakes.
#[pyfunction]
#[pyo3(signature = (radio, model, id, sub, *, port=None, stream=None, packet=None, data_base=None))]
#[allow(clippy::too_many_arguments)]
fn read_record<'py>(
    py: Python<'py>,
    radio: &str,
    model: &str,
    id: u32,
    sub: u32,
    port: Option<&str>,
    stream: Option<Vec<PathBuf>>,
    packet: Option<Vec<PathBuf>>,
    data_base: Option<PathBuf>,
) -> PyResult<Bound<'py, PyAny>> {
    let rig = Rig::new(py, stream, packet, data_base, Vec::new())?;
    let args = RecordArgs {
        radio,
        model,
        id,
        sub,
        port,
    };
    let r = rigpack_py::guard(py, || read_record_with(py, &mut rig.io(), &args));
    rig.finish(py, r)
}

/// `files_list` over the fakes.
#[pyfunction]
#[pyo3(signature = (radio, model, *, port=None, stream=None, packet=None, data_base=None))]
fn files_list<'py>(
    py: Python<'py>,
    radio: &str,
    model: &str,
    port: Option<&str>,
    stream: Option<Vec<PathBuf>>,
    packet: Option<Vec<PathBuf>>,
    data_base: Option<PathBuf>,
) -> PyResult<Bound<'py, PyAny>> {
    let rig = Rig::new(py, stream, packet, data_base, Vec::new())?;
    let args = FilesArgs {
        radio,
        model,
        port,
        export: None,
    };
    let r = rigpack_py::guard(py, || files_with(py, &mut rig.io(), &args));
    rig.finish(py, r)
}

/// `files_export` over the fakes.
#[pyfunction]
#[pyo3(signature = (radio, model, entry, out_dir, *, port=None, stream=None, packet=None, data_base=None))]
#[allow(clippy::too_many_arguments)]
fn files_export<'py>(
    py: Python<'py>,
    radio: &str,
    model: &str,
    entry: u32,
    out_dir: PathBuf,
    port: Option<&str>,
    stream: Option<Vec<PathBuf>>,
    packet: Option<Vec<PathBuf>>,
    data_base: Option<PathBuf>,
) -> PyResult<Bound<'py, PyAny>> {
    let rig = Rig::new(py, stream, packet, data_base, Vec::new())?;
    let args = FilesArgs {
        radio,
        model,
        port,
        export: Some((entry, out_dir.as_path())),
    };
    let r = rigpack_py::guard(py, || files_with(py, &mut rig.io(), &args));
    rig.finish(py, r)
}

/// `device_info` over the fakes.
#[pyfunction]
#[pyo3(signature = (radio, model, *, port=None, include_private=false, stream=None, packet=None, data_base=None))]
#[allow(clippy::too_many_arguments)]
fn device_info<'py>(
    py: Python<'py>,
    radio: &str,
    model: &str,
    port: Option<&str>,
    include_private: bool,
    stream: Option<Vec<PathBuf>>,
    packet: Option<Vec<PathBuf>>,
    data_base: Option<PathBuf>,
) -> PyResult<Bound<'py, PyAny>> {
    let rig = Rig::new(py, stream, packet, data_base, Vec::new())?;
    let args = DeviceInfoArgs {
        radio,
        model,
        port,
        include_private,
    };
    let r = rigpack_py::guard(py, || device_info_with(py, &mut rig.io(), &args));
    rig.finish(py, r)
}

/// `write` over the fakes.
#[pyfunction]
#[pyo3(signature = (path, *, radio=None, port=None, live=false, backup_dir=None, all_blocks=false, confirm_variant=false, host_name=None, adapter_address=None, allow_unverified=false, clone=false, allow_secret_change=false, operator_values=None, secret=None, secret_env=None, stream=None, packet=None, data_base=None, interrupt_ask=None, gatt=None, expected_plan=None))]
#[allow(clippy::too_many_arguments)]
fn write<'py>(
    py: Python<'py>,
    path: PathBuf,
    radio: Option<&str>,
    port: Option<&str>,
    live: bool,
    backup_dir: Option<PathBuf>,
    all_blocks: bool,
    confirm_variant: bool,
    host_name: Option<&str>,
    adapter_address: Option<&str>,
    allow_unverified: bool,
    clone: bool,
    allow_secret_change: bool,
    operator_values: Option<&Bound<'py, pyo3::types::PyDict>>,
    secret: Option<&Bound<'py, PyAny>>,
    secret_env: Option<&Bound<'py, PyAny>>,
    stream: Option<Vec<PathBuf>>,
    packet: Option<Vec<PathBuf>>,
    data_base: Option<PathBuf>,
    interrupt_ask: Option<usize>,
    gatt: Option<Vec<PathBuf>>,
    expected_plan: Option<&str>,
) -> PyResult<Bound<'py, PyAny>> {
    let (secret, secret_env) = rigpack_py::radio::secret_pair(py, secret, secret_env)?;
    let rig = Rig::new(py, stream, packet, data_base, Vec::new())?;
    let args = WriteArgs {
        secret: secret.as_deref(),
        secret_env: secret_env.as_deref(),
        operator_values: rigpack_py::radio::operator_pairs(operator_values)?,
        path: &path,
        radio,
        port,
        live,
        backup_dir: backup_dir.as_deref(),
        all_blocks,
        confirm_variant,
        allow_unverified,
        clone,
        allow_secret_change,
        host_name,
        adapter_address,
        expected_plan,
    };
    let mut io = rig.io_gatt(py, interrupt_ask, gatt)?;
    let r = rigpack_py::guard(py, || write_with(py, &mut io, &args));
    rig.finish(py, r)
}

/// `restore` over the fakes.
#[pyfunction]
#[pyo3(signature = (file, port=None, radio=None, items=None, live=false, backup_dir=None, allow_unverified=false, operator_values=None, stream=None, packet=None, data_base=None, interrupt_ask=None))]
#[allow(clippy::too_many_arguments)]
fn restore<'py>(
    py: Python<'py>,
    file: PathBuf,
    port: Option<&str>,
    radio: Option<&str>,
    items: Option<&Bound<'py, pyo3::types::PyDict>>,
    live: bool,
    backup_dir: Option<PathBuf>,
    allow_unverified: bool,
    operator_values: Option<&Bound<'py, pyo3::types::PyDict>>,
    stream: Option<Vec<PathBuf>>,
    packet: Option<Vec<PathBuf>>,
    data_base: Option<PathBuf>,
    interrupt_ask: Option<usize>,
) -> PyResult<Bound<'py, PyAny>> {
    let rig = Rig::new(py, stream, packet, data_base, Vec::new())?;
    let items = items_of(items)?;
    let args = RestoreArgs {
        operator_values: rigpack_py::radio::operator_pairs(operator_values)?,
        path: &file,
        radio,
        port,
        items,
        live,
        backup_dir: backup_dir.as_deref(),
        allow_unverified,
    };
    let r = rigpack_py::guard(py, || {
        restore_with(py, &mut rig.io_interrupted(interrupt_ask), &args)
    });
    rig.finish(py, r)
}

/// `identify` over the fakes.
#[pyfunction]
#[pyo3(signature = (radio=None, *, port=None, stream=None, packet=None, data_base=None, interrupt_ask=None, gatt=None))]
#[allow(clippy::too_many_arguments)]
fn identify<'py>(
    py: Python<'py>,
    radio: Option<&str>,
    port: Option<&str>,
    stream: Option<Vec<PathBuf>>,
    packet: Option<Vec<PathBuf>>,
    data_base: Option<PathBuf>,
    interrupt_ask: Option<usize>,
    gatt: Option<Vec<PathBuf>>,
) -> PyResult<Bound<'py, PyAny>> {
    let rig = Rig::new(py, stream, packet, data_base, Vec::new())?;
    let args = IdentifyArgs { radio, port };
    let mut io = rig.io_gatt(py, interrupt_ask, gatt)?;
    let r = rigpack_py::guard(py, || identify_with(py, &mut io, &args));
    rig.finish(py, r)
}

/// Add the submodule `_fake`.
pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = m.py();
    let sub = PyModule::new(py, "_fake")?;
    sub.add_function(wrap_pyfunction!(ports, &sub)?)?;
    sub.add_function(wrap_pyfunction!(read, &sub)?)?;
    sub.add_function(wrap_pyfunction!(read_diagnostic, &sub)?)?;
    sub.add_function(wrap_pyfunction!(read_record, &sub)?)?;
    sub.add_function(wrap_pyfunction!(files_list, &sub)?)?;
    sub.add_function(wrap_pyfunction!(files_export, &sub)?)?;
    sub.add_function(wrap_pyfunction!(device_info, &sub)?)?;
    sub.add_function(wrap_pyfunction!(write, &sub)?)?;
    sub.add_function(wrap_pyfunction!(restore, &sub)?)?;
    sub.add_function(wrap_pyfunction!(identify, &sub)?)?;
    m.add_submodule(&sub)?;
    Ok(())
}
