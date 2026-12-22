//! The diagnostic region read (P40) and the record read by id (P46) (SPEC G3, R10; schema 0.3.20): side reads that
//! are not an image read, each on one read-path session of the session core.
//!
//! The rule order, steps 1 to 4 before anything is opened:
//!
//! 1. For packets, the receive size comes from the pack's USB settings (`pack` when it has none).
//! 2. The pack's id must be a lower-case dotted key (`pack`); a firmware of the given identity below the pack's
//!    declared minimum is `firmware-below-minimum`.
//! 3. The region, or the record id and its sub-selector, must be declared by the compiled-in pack
//!    ([`rigpack_proto::DriverPack::diagnostic_decl`], [`rigpack_proto::DriverPack::record_decl`]); a pack without the
//!    read, or a value it does not declare, is `read-not-declared`. The pack's machine of the read is built (`pack`).
//! 4. A diagnostic read needs an existing backup folder that accepts a file (`backup-dir-missing`). A record read needs none.
//! 5. Exactly one line or device is opened (`io`), and one session named `diagnostic` or `record` runs the machine
//!    behind the read-path gate of the pack's session for the given identity ([`super::pack_gate`]). Every action
//!    batch is gated as a whole; a refused batch sends nothing (`gate-refused`). A `Failed` ends the read with
//!    `machine-failed` and the session's name.
//! 6. A diagnostic read saves the region bytes in the backup folder under the backup-file rules (SHA-256 in the
//!    name, a JSON sidecar, both flushed, a different existing file never overwritten: `backup-exists-different`), as
//!    `<pack id>-diagnostic-<region>-<sha256>.bin`: never in the form of an image backup, and never compared with or
//!    used as a radio image. A record read saves nothing.
//!
//! Neither read needs a live flag, builds a write-path gate, or calls the write factory, the image policy or the live
//! factories. Nothing is reconnected, retried or reopened.

use std::path::Path;

use rigpack_codec::format::walker::sha256_hex;
use rigpack_proto::Identity;

use super::exchange::Held;
use super::flow::{and, backup_dir, done, failed, open, session_on, store, subscribing, FlowExt};
use super::link::LinkOpener;
use super::rules::{
    check_id, check_minimum, check_record, check_region, diagnostic_files, image_of, packet_size,
    BackupFiles,
};
use super::served::Serving;
use super::session::{pump, PacketLines, StreamLines};
use super::step::{BoxFlow, Core};
use super::{Clock, DriverOptions, PackFns};
use crate::error::DriverError;
use crate::report::{DiagnosticBlob, RecordBytes};
use crate::transport::PacketOpener;

/// The session name of a diagnostic read.
pub(crate) const DIAGNOSTIC: &str = "diagnostic";
/// The session name of a record read.
pub(crate) const RECORD: &str = "record";

/// The checks of steps 2 and 3 common to both reads: the id and the minimum firmware of `identity`.
pub(super) fn checked(pack: &PackFns, identity: &Identity) -> Result<(), DriverError> {
    check_id(pack.id).and_then(|()| check_minimum((pack.minimum)(), &identity.firmware, false))
}

/// The bytes of the read session `name`: the machine's image outcome.
fn session_bytes<'a>(
    pack: PackFns,
    name: &'static str,
    identity: Identity,
    machine: Box<dyn rigpack_proto::Machine>,
    receive: Option<usize>,
) -> BoxFlow<'a, Vec<u8>> {
    open(receive)
        .then(move |()| {
            // the read session of a side read subscribes (ADR 0040 WP-E2)
            session_on(
                subscribing(pack),
                name,
                None,
                identity,
                Held::Owned(machine),
                Serving::Off,
            )
        })
        .then(move |end| done(failed(name, end).map(image_of)))
}

/// Store the blob of `region` in `dir`, then the [`DiagnosticBlob`].
fn save_blob<'a>(
    dir: &Path,
    pack_id: &str,
    identity: Identity,
    region: u32,
    data: Vec<u8>,
) -> BoxFlow<'a, DiagnosticBlob> {
    let BackupFiles {
        image,
        image_bytes,
        sidecar,
        sidecar_bytes,
        sha256,
    } = diagnostic_files(dir, pack_id, &identity, region, &data);
    let named = (image.clone(), sidecar.clone());
    store(image, image_bytes)
        .then(move |()| store(sidecar, sidecar_bytes))
        .then(move |()| {
            done(Ok(DiagnosticBlob {
                identity,
                region,
                data,
                file: named.0,
                sidecar: named.1,
                sha256,
            }))
        })
}

/// The diagnostic read of `region` of a radio of `identity` (steps 2 to 6).
pub(crate) fn diagnostic<'a>(
    pack: PackFns,
    options: DriverOptions,
    identity: Identity,
    region: u32,
    receive: Option<usize>,
) -> BoxFlow<'a, DiagnosticBlob> {
    let built = checked(&pack, &identity)
        .and_then(|()| check_region((pack.diagnostic_decl)(), region))
        .and_then(|()| (pack.diagnostic)(region).map_err(DriverError::Pack));
    and(built, move |machine| {
        backup_dir(&options).then(move |dir| {
            session_bytes(pack, DIAGNOSTIC, identity.clone(), machine, receive)
                .then(move |data| save_blob(&dir, pack.id, identity, region, data))
        })
    })
}

/// The packet diagnostic read: the receive size from the pack's USB settings, then [`diagnostic`].
pub(crate) fn diagnostic_packets<'a>(
    pack: PackFns,
    options: DriverOptions,
    identity: Identity,
    region: u32,
) -> BoxFlow<'a, DiagnosticBlob> {
    and(packet_size(pack.protocol), move |n| {
        diagnostic(pack, options, identity, region, Some(n))
    })
}

/// The record read of `id` and `sub` of a radio of `identity` (steps 2, 3 and 5): nothing is saved.
pub(crate) fn record<'a>(
    pack: PackFns,
    identity: Identity,
    id: u32,
    sub: u32,
    receive: Option<usize>,
) -> BoxFlow<'a, RecordBytes> {
    let built = checked(&pack, &identity)
        .and_then(|()| check_record((pack.record_decl)(), id, sub))
        .and_then(|()| (pack.record)(id, sub).map_err(DriverError::Pack));
    and(built, move |machine| {
        session_bytes(pack, RECORD, identity.clone(), machine, receive).then(move |data| {
            let sha256 = sha256_hex(&data);
            done(Ok(RecordBytes {
                identity,
                id,
                sub,
                data,
                sha256,
            }))
        })
    })
}

/// The packet record read: the receive size from the pack's USB settings, then [`record`].
pub(crate) fn record_packets<'a>(
    pack: PackFns,
    identity: Identity,
    id: u32,
    sub: u32,
) -> BoxFlow<'a, RecordBytes> {
    and(packet_size(pack.protocol), move |n| {
        record(pack, identity, id, sub, Some(n))
    })
}

/// The diagnostic read over the lines of `opener`.
pub(crate) fn read_diagnostic(
    pack: &PackFns,
    options: &DriverOptions,
    identity: &Identity,
    region: u32,
    opener: &mut dyn LinkOpener,
    clock: &mut dyn Clock,
) -> Result<DiagnosticBlob, DriverError> {
    let flow = diagnostic(*pack, options.clone(), identity.clone(), region, None);
    pump(Core::new(flow), &mut StreamLines(opener), clock)
}

/// The diagnostic read over the devices of `opener`.
pub(crate) fn read_diagnostic_packets(
    pack: &PackFns,
    options: &DriverOptions,
    identity: &Identity,
    region: u32,
    opener: &mut dyn PacketOpener,
    clock: &mut dyn Clock,
) -> Result<DiagnosticBlob, DriverError> {
    let flow = diagnostic_packets(*pack, options.clone(), identity.clone(), region);
    pump(Core::new(flow), &mut PacketLines(opener), clock)
}

/// The record read over the lines of `opener`.
pub(crate) fn read_record(
    pack: &PackFns,
    identity: &Identity,
    id: u32,
    sub: u32,
    opener: &mut dyn LinkOpener,
    clock: &mut dyn Clock,
) -> Result<RecordBytes, DriverError> {
    let flow = record(*pack, identity.clone(), id, sub, None);
    pump(Core::new(flow), &mut StreamLines(opener), clock)
}

/// The record read over the devices of `opener`.
pub(crate) fn read_record_packets(
    pack: &PackFns,
    identity: &Identity,
    id: u32,
    sub: u32,
    opener: &mut dyn PacketOpener,
    clock: &mut dyn Clock,
) -> Result<RecordBytes, DriverError> {
    let flow = record_packets(*pack, identity.clone(), id, sub);
    pump(Core::new(flow), &mut PacketLines(opener), clock)
}
