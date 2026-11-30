//! The read-only file session (SPEC G3, R10; schema 0.3.22, capability P42): list the files of a radio, or export one
//! by index into a folder the caller names, on one read-path session of the session core.
//!
//! A [`FileRequest`] carries list, export, delete and write. Delete and write are refused with `file-change-refused`
//! before anything else ([`refuse_file_change`]): no check runs, nothing is opened and nothing is sent. The kit has no
//! write or delete of a radio file.
//!
//! The rule order of a list or an export, steps 1 to 4 before anything is opened:
//!
//! 1. For packets, the receive size comes from the pack's USB settings (`pack` when it has none).
//! 2. The pack's id must be a lower-case dotted key (`pack`); a firmware of the given identity below the pack's
//!    declared minimum is `firmware-below-minimum`.
//! 3. The pack must declare a `file_session` ([`rigpack_proto::DriverPack::file_decl`]), otherwise
//!    `read-not-declared`. The pack's machine of the request is built (`pack`).
//! 4. An export needs an existing output folder (`export-dir-missing`). A list needs none.
//! 5. Exactly one line or device is opened (`io`), and one session named `files` runs the machine behind the
//!    read-path gate of the pack's session for the given identity ([`super::pack_gate`]). Every action batch is gated
//!    as a whole; a refused batch sends nothing (`gate-refused`). A `Failed` ends the request with `machine-failed`
//!    and the session's name; nothing is stored.
//! 6. A list returns the entries in list order. An export checks that the entry's name is a plain file name
//!    (`file-name-unsafe`) and stores the bytes in the output folder under that name with the store rules of a backup
//!    file: written new and flushed; an identical existing file is kept and reported as already present; a different
//!    one is never overwritten (`export-exists-different`).
//!
//! The session needs no live flag, builds no write-path gate, and never calls the write factory, the image policy or
//! the live factories. Nothing is reconnected, retried or reopened.

use std::path::PathBuf;

use rigpack_codec::format::walker::sha256_hex;
use rigpack_proto::{FileName, Identity, Machine, Outcome};

use super::backup;
use super::exchange::Held;
use super::flow::{and, done, failed, folder, open, session_on, FlowExt};
use super::link::LinkOpener;
use super::rules::{check_file_name, check_files, file_items, image_of, packet_size};
use super::served::Serving;
use super::session::{pump, PacketLines, StreamLines};
use super::side_read::checked;
use super::step::{BoxFlow, Core, StoreFailure};
use super::{Clock, PackFns};
use crate::error::DriverError;
use crate::report::{FileExport, FileList};
use crate::transport::PacketOpener;

/// The session name of the file session.
pub(crate) const FILES: &str = "files";

/// What a caller asks of a radio's files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileRequest {
    /// List the files: index, name and size.
    List,
    /// Export the file `index` of the list into the existing folder `out_dir`, under its name.
    Export {
        /// The index in the list.
        index: usize,
        /// The output folder.
        out_dir: PathBuf,
    },
    /// Delete a file: always refused (`file-change-refused`).
    Delete,
    /// Write a file: always refused (`file-change-refused`).
    Write,
}

/// The result of a file request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileResult {
    /// The files of the radio.
    List(FileList),
    /// The exported file.
    Export(FileExport),
}

fn refusal(action: &str) -> DriverError {
    DriverError::FileChangeRefused {
        action: action.to_string(),
    }
}

/// Refuse a request that would change a radio file: a delete or a write is `file-change-refused`, a list or an export
/// passes. The driver runs this before anything else; a shell may run it before it opens a port.
pub fn refuse_file_change(request: &FileRequest) -> Result<(), DriverError> {
    match request {
        FileRequest::Delete => Err(refusal("delete")),
        FileRequest::Write => Err(refusal("write")),
        FileRequest::List | FileRequest::Export { .. } => Ok(()),
    }
}

/// The bytes of an export as the session read them, before they are stored.
#[derive(Debug)]
pub(crate) struct Fetched {
    pub(crate) identity: Identity,
    pub(crate) index: usize,
    pub(crate) name: String,
    pub(crate) data: Vec<u8>,
    pub(crate) dir: PathBuf,
}

/// What the core hands the native end.
#[derive(Debug)]
pub(crate) enum Got {
    List(FileList),
    Export(Fetched),
}

/// The outcome of the session `files` running `machine`.
fn session<'a>(
    pack: PackFns,
    identity: Identity,
    machine: Box<dyn Machine>,
    receive: Option<usize>,
) -> BoxFlow<'a, Outcome> {
    open(receive)
        .then(move |()| {
            session_on(
                pack,
                FILES,
                None,
                identity,
                Held::Owned(machine),
                Serving::Off,
            )
        })
        .then(|end| done(failed(FILES, end)))
}

/// The output folder of an export, which must exist (`export-dir-missing`).
fn export_dir<'a>(path: PathBuf) -> BoxFlow<'a, PathBuf> {
    folder(path.clone()).then(move |usable| {
        done(match usable {
            true => Ok(path),
            false => Err(DriverError::ExportDirMissing { path }),
        })
    })
}

/// The name in `handle`: empty when the machine never accepted an entry answer.
pub(crate) fn name_of(handle: &FileName) -> String {
    handle
        .lock()
        .map(|name| name.clone())
        .unwrap_or_default()
        .unwrap_or_default()
}

/// The checks of steps 2 and 3: the id, the minimum firmware and the declaration.
fn declared(pack: &PackFns, identity: &Identity) -> Result<(), DriverError> {
    checked(pack, identity).and_then(|()| check_files((pack.file_decl)()))
}

/// The file list of a radio of `identity` (steps 2, 3, 5 and 6).
pub(crate) fn list<'a>(
    pack: PackFns,
    identity: Identity,
    receive: Option<usize>,
) -> BoxFlow<'a, FileList> {
    let built =
        declared(&pack, &identity).and_then(|()| (pack.files_list)().map_err(DriverError::Pack));
    and(built, move |machine| {
        session(pack, identity.clone(), machine, receive).then(move |outcome| {
            done(file_items(outcome).map(|entries| FileList { identity, entries }))
        })
    })
}

/// The export of the file `index` of a radio of `identity` into `out_dir` (steps 2 to 5 and the name check of step 6):
/// the bytes and where they go.
pub(crate) fn export<'a>(
    pack: PackFns,
    identity: Identity,
    index: usize,
    out_dir: PathBuf,
    receive: Option<usize>,
) -> BoxFlow<'a, Fetched> {
    let built = declared(&pack, &identity)
        .and_then(|()| (pack.files_export)(index).map_err(DriverError::Pack));
    and(built, move |(machine, handle)| {
        export_dir(out_dir).then(move |dir| {
            session(pack, identity.clone(), machine, receive).then(move |outcome| {
                let name = name_of(&handle);
                done(check_file_name(&name).map(|()| Fetched {
                    identity,
                    index,
                    name,
                    data: image_of(outcome),
                    dir,
                }))
            })
        })
    })
}

/// The flow of `request`: a delete or a write ends at once, before any check; a packet request looks up the receive
/// size first (step 1).
pub(crate) fn request_flow<'a>(
    pack: PackFns,
    identity: &Identity,
    request: &FileRequest,
    packets: bool,
) -> BoxFlow<'a, Got> {
    let identity = identity.clone();
    let receive = move || match packets {
        false => Ok(None),
        true => packet_size(pack.protocol).map(Some),
    };
    match request.clone() {
        FileRequest::Delete => done(Err(refusal("delete"))),
        FileRequest::Write => done(Err(refusal("write"))),
        FileRequest::List => and(receive(), move |n| {
            list(pack, identity, n).then(|l| done(Ok(Got::List(l))))
        }),
        FileRequest::Export { index, out_dir } => and(receive(), move |n| {
            export(pack, identity, index, out_dir, n).then(|f| done(Ok(Got::Export(f))))
        }),
    }
}

/// Store an export's bytes in its folder under its name (step 6), after the session.
pub(crate) fn finish_export(f: Fetched) -> Result<FileExport, DriverError> {
    let path = f.dir.join(&f.name);
    let already_present = std::fs::read(&path).is_ok_and(|existing| existing == f.data);
    backup::store(&path, &f.data).map_err(|failure| match failure {
        StoreFailure::Different => DriverError::ExportExistsDifferent { path: path.clone() },
        StoreFailure::Io(source) => DriverError::BackupIo {
            path: path.clone(),
            source,
        },
    })?;
    Ok(FileExport {
        identity: f.identity,
        index: f.index,
        size: f.data.len(),
        sha256: sha256_hex(&f.data),
        name: f.name,
        path,
        already_present,
    })
}

/// The native end of a request: an export is stored, a list returned as it is.
pub(crate) fn finish(got: Got) -> Result<FileResult, DriverError> {
    match got {
        Got::List(list) => Ok(FileResult::List(list)),
        Got::Export(fetched) => finish_export(fetched).map(FileResult::Export),
    }
}

/// The file request over the lines of `opener`.
pub(crate) fn run(
    pack: &PackFns,
    identity: &Identity,
    request: &FileRequest,
    opener: &mut dyn LinkOpener,
    clock: &mut dyn Clock,
) -> Result<FileResult, DriverError> {
    let flow = request_flow(*pack, identity, request, false);
    pump(Core::new(flow), &mut StreamLines(opener), clock).and_then(finish)
}

/// The file request over the devices of `opener`.
pub(crate) fn run_packets(
    pack: &PackFns,
    identity: &Identity,
    request: &FileRequest,
    opener: &mut dyn PacketOpener,
    clock: &mut dyn Clock,
) -> Result<FileResult, DriverError> {
    let flow = request_flow(*pack, identity, request, true);
    pump(Core::new(flow), &mut PacketLines(opener), clock).and_then(finish)
}
