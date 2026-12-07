//! The identify, read and write over Bluetooth GATT links (SPEC G3, R9, R10; ADR 0037).
//!
//! Before anything is opened, the pack's id must be a lower-case dotted key and the pack must declare `ble` settings
//! (`pack` otherwise). Only that declared object configures the links: the caller hands in a [`GattOpener`] that
//! yields connected backends, and each backend is wrapped in a [`crate::ble::GattTransport`] for the pack's settings.
//! A backend that lacks the declared layout, or negotiated an MTU below the declared minimum, fails its open (`io`,
//! the message names what is missing) before any value is written to it.
//!
//! Every receive takes at most [`GATT_MAX_RECEIVE`] bytes, independent of a pack's USB settings. Past that, the runs are
//! the packet runs of the same session core, gate and rule order: the identify of [`super::identify`], the read of
//! [`flow::read`] and the write of [`flow::write_variant`] (dry run by default, backup before write, identity checks,
//! policy, write, reconnect through the same opener, read-back and compare).

use rigpack_proto::Identity;

use super::rules::{check_id, gatt_settings};
use super::session::{pump, PacketLines};
use super::step::Core;
use super::{flow, Clock, DriverOptions, PackFns, ReadImage, ReadMode, Report};
use crate::ble::{GattOpener, GattPacketOpener, GATT_MAX_RECEIVE};
use crate::error::DriverError;

/// The packet opener of a GATT run, for the pack's declared `ble` settings; `pack` before anything is opened when the
/// id is not a key or the pack declares no `ble` settings.
fn links<'a>(
    pack: &PackFns,
    opener: &'a mut dyn GattOpener,
) -> Result<GattPacketOpener<'a>, DriverError> {
    check_id(pack.id)?;
    let ble = gatt_settings(pack.protocol)?;
    Ok(GattPacketOpener::new(opener, ble))
}

/// The GATT identify: one link, one read-path session behind the gate of the empty session.
pub(crate) fn identify(
    pack: &PackFns,
    opener: &mut dyn GattOpener,
    clock: &mut dyn Clock,
) -> Result<Identity, DriverError> {
    let mut packets = links(pack, opener)?;
    pump(
        Core::new(flow::identify(*pack, Some(GATT_MAX_RECEIVE))),
        &mut PacketLines(&mut packets),
        clock,
    )
}

/// The GATT read of a radio of `identity`, saved under the backup rules.
pub(crate) fn read(
    pack: &PackFns,
    options: &DriverOptions,
    identity: &Identity,
    opener: &mut dyn GattOpener,
    clock: &mut dyn Clock,
) -> Result<ReadImage, DriverError> {
    let mut packets = links(pack, opener)?;
    let core = Core::new(flow::read(
        *pack,
        options.clone(),
        identity.clone(),
        Some(GATT_MAX_RECEIVE),
        ReadMode::Plan,
    ));
    pump(core, &mut PacketLines(&mut packets), clock)
}

/// The GATT write of `image`, with this write's variant confirmation.
pub(crate) fn write(
    pack: &PackFns,
    options: &DriverOptions,
    variant_confirmed: bool,
    image: Vec<u8>,
    opener: &mut dyn GattOpener,
    clock: &mut dyn Clock,
) -> Result<Report, DriverError> {
    let mut packets = links(pack, opener)?;
    let core = Core::new(flow::write_variant(
        *pack,
        options.clone(),
        variant_confirmed,
        image,
        Some(GATT_MAX_RECEIVE),
    ));
    pump(core, &mut PacketLines(&mut packets), clock)
}
