//! The identity read (SPEC G3, R10; ADR 0023): which radio answers, over one read-path session.
//!
//! The rule order, steps 1 to 3 before anything is opened:
//!
//! 1. The pack's id must be a lower-case dotted key (`pack`).
//! 2. For packets, the receive size comes from the pack's USB settings (`pack` when it has none).
//! 3. The pack's identify machine ([`rigpack_proto::DriverPack::identify_machine`]) and the read-path gate of the
//!    empty session are built (`pack`).
//! 4. Exactly one line or device is opened (`io`).
//! 5. One session named `identify` runs on the session core ([`super::flow::identify`]), behind the read-path gate of
//!    the empty session: no opt-in, no target, no bounds, the gate of the rate search's probe. Every action batch is
//!    gated as a whole; a refused batch sends nothing (`gate-refused`). The `Configure` rules, the read-path
//!    disconnect rules and the read-path `SaveBackup` rule (`backup-digest`) apply unchanged.
//! 6. A `Failed` ends the identify with `machine-failed`, session `identify`. A `Done` whose outcome is not an
//!    identity is a `pack` error.
//! 7. An identity whose firmware is below the pack's declared minimum is `firmware-below-minimum`.
//!
//! The identify takes no session, opt-in, allowlist or target from its caller, needs no live flag and no backup
//! directory, builds no write-path gate, never calls the write factory, the image policy or the live factories, and
//! saves nothing. Nothing is reconnected, retried or reopened.

use rigpack_proto::Identity;

use super::link::LinkOpener;
use super::session::{pump, PacketLines, StreamLines};
use super::step::Core;
use super::{flow, Clock, PackFns};
use crate::error::DriverError;
use crate::transport::PacketOpener;

/// The packet identify: the core's packet identify (the id, the receive size from the pack's USB settings, then the
/// identify) over the devices of `opener`.
pub(crate) fn identify_packets(
    pack: &PackFns,
    opener: &mut dyn PacketOpener,
    clock: &mut dyn Clock,
) -> Result<Identity, DriverError> {
    pump(
        Core::new(flow::identify_packets(*pack)),
        &mut PacketLines(opener),
        clock,
    )
}

/// The identify entry: the core's identify over the lines of `opener`.
pub(crate) fn identify(
    pack: &PackFns,
    opener: &mut dyn LinkOpener,
    clock: &mut dyn Clock,
) -> Result<Identity, DriverError> {
    pump(
        Core::new(flow::identify(*pack, None)),
        &mut StreamLines(opener),
        clock,
    )
}
