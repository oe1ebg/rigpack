//! The identity read (SPEC G3, R10; ADR 0023): which radio answers, over one read-path session.
//!
//! The rule order, steps 1 to 3 before anything is opened:
//!
//! 1. The pack's id must be a lower-case dotted key (`pack`).
//! 2. For packets, the receive size comes from the pack's USB settings (`pack` when it has none).
//! 3. The pack's identify machine ([`rigpack_proto::DriverPack::identify_machine`]) and the read-path gate of the
//!    empty session are built (`pack`).
//! 4. Exactly one line or device is opened (`io`).
//! 5. One session named `identify` runs on the session loop of [`super::run_session`], behind the read-path gate of
//!    the empty session: no opt-in, no target, no bounds, the gate of the rate search's probe. Every action batch is
//!    gated as a whole; a refused batch sends nothing (`gate-refused`). The `Configure` rules, the read-path
//!    disconnect rules and the read-path `SaveBackup` rule (`backup-digest`) apply unchanged.
//! 6. A `Failed` ends the identify with `machine-failed`, session `identify`. A `Done` whose outcome is not an
//!    identity is a `pack` error.
//!
//! The identify takes no session, opt-in, allowlist or target from its caller, needs no live flag and no backup
//! directory, builds no write-path gate, never calls the write factory, the image policy or the live factories, and
//! saves nothing. Nothing is reconnected, retried or reopened.

use rigpack_proto::{Identity, Outcome, ProtoError};

use super::link::{LinkOpener, Packets};
use super::{backup, packet_size, session, Clock, PackFns};
use crate::error::DriverError;
use crate::transport::PacketOpener;

/// The session name of an identify.
const NAME: &str = "identify";

/// The packet identify: the id, the receive size from the pack's USB settings, then [`identify`].
pub(crate) fn identify_packets(
    pack: &PackFns,
    opener: &mut dyn PacketOpener,
    clock: &mut dyn Clock,
) -> Result<Identity, DriverError> {
    backup::check_id(pack.id)
        .and_then(|()| packet_size(pack.protocol))
        .and_then(|max_len| identify(pack, &mut Packets { opener, max_len }, clock))
}

/// The identify entry: the id, the machine and the gate, one link, one read-path session behind the gate of the
/// empty session, the identity of its outcome.
pub(crate) fn identify(
    pack: &PackFns,
    opener: &mut dyn LinkOpener,
    clock: &mut dyn Clock,
) -> Result<Identity, DriverError> {
    backup::check_id(pack.id)?;
    let mut machine = (pack.identify)().map_err(DriverError::Pack)?;
    let gate = (pack.probe_gate)().map_err(DriverError::Pack)?;
    let mut link = opener.open_link().map_err(DriverError::Io)?;
    let end = session::identify(pack, &mut *machine, gate, &mut *link, clock, NAME)?;
    match session::failed(NAME)(end)? {
        Outcome::Identity(identity) => Ok(identity),
        _ => Err(DriverError::Pack(ProtoError::Spec {
            step: NAME.to_string(),
            message: "the identify machine did not end with an identity".to_string(),
        })),
    }
}
