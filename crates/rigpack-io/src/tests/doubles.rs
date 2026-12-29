//! Test doubles of the TC-1 driver pack (ADR 0014) for the driver's tests of both tiers: the unit tier includes this
//! file as `crate::tests::doubles`, the integration tier through `#[path]`. Same rules and image policy as `TcGate`;
//! only external-crate paths are used, so the file compiles in either place.
//!
//! One variant's session narrows the read path ([`TcNarrowRead`]), one's write machine reports a changed backup
//! ([`TcTamperedBackup`]), one's machines answer a disconnect with a frame to send instead of their failure
//! ([`TcSendAfterDisconnect`]), one's machines change the line rate inside each session ([`TcRateChange`]), one's
//! machines ask for a rate no gate entry admits ([`TcOddRate`]), one's machines switch the line to a rate the protocol
//! does not declare after an admitted rate-change request ([`TcUndeclaredRate`]), and two have a probe that
//! misbehaves: it sends a write-set frame ([`TcProbeWrite`]) or emits a `Configure` ([`TcProbeConfigure`]).
//!
//! The test-only bridge code of the toy USB bridge ([`tc_bridge_line`], [`tc_bridge_modem`], ADR 0015) maps line
//! settings and modem lines to the made-up vendor requests of toyclone's `vendor_control` table; each tier wraps it
//! in its own adapter. [`TC_BRIDGE_UNLISTED`] is a made-up request the table does not list.
#![allow(dead_code)]

use std::cell::Cell;

use rigpack_proto::{
    Action, ApprovedImage, Block, BlockHooks, DriverPack, GatePack, Identity, Machine, Millis,
    Parity, ProtoError, Refinement, Resolver, Session, TransportSettings, VendorRequest,
};
use rigpack_spec::Region;

use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toyclone::proto::{
    clone_read_rate, clone_write_rate, protocol, TcHooks, IMAGE_LENGTH,
};

/// The made-up per-packet IN header of the toy USB bridge (toyclone's `usb.in_header_bytes` is its length).
pub const TC_BRIDGE_HEADER: [u8; 2] = [0x31, 0x60];

/// A made-up vendor request number that toyclone's `vendor_control` table does not list.
pub const TC_BRIDGE_UNLISTED: u8 = 55;

/// The made-up vendor requests of the toy bridge that set `line`: the rate in hundreds of baud (request 49), then the
/// data bits, the parity in bits 4-5 and the stop bits less one in bits 8-9 (request 50).
pub fn tc_bridge_line(line: &TransportSettings) -> Vec<VendorRequest> {
    let parity: u16 = match line.parity {
        Parity::None => 0,
        Parity::Odd => 1,
        Parity::Even => 2,
    };
    let bits = u16::from(line.data_bits) | parity << 4 | u16::from(line.stop_bits - 1) << 8;
    vec![
        VendorRequest::out(49, (line.rate / 100) as u16, 0, Vec::new()),
        VendorRequest::out(50, bits, 0, Vec::new()),
    ]
}

/// The made-up vendor request of the toy bridge that sets the modem lines: DTR in bit 0, RTS in bit 1 (request 51).
pub fn tc_bridge_modem(dtr: bool, rts: bool) -> VendorRequest {
    VendorRequest::out(51, u16::from(dtr) | u16::from(rts) << 1, 0, Vec::new())
}

/// The `image_length` bound of [`TcNarrowRead`]: block reads that end above it are refused.
pub const NARROW_READ_BOUND: u64 = 512;

/// The TC-1 with a session that narrows both paths: block addresses end at [`NARROW_READ_BOUND`].
pub struct TcNarrowRead;

/// The TC-1 whose write machine reports a backup with its first byte inverted (a machine that does not hold
/// what the driver saved).
pub struct TcTamperedBackup;

/// The TC-1 whose read and write machines misbehave on a disconnect: they answer with the last frame they asked
/// to send (sent again) and never with their failure. The driver must send none of it.
pub struct TcSendAfterDisconnect;

thread_local! {
    static DISCONNECTED: Cell<usize> = const { Cell::new(0) };
}

/// How often a machine of [`TcSendAfterDisconnect`] on this thread was told of a disconnect.
pub fn disconnected_calls() -> usize {
    DISCONNECTED.with(Cell::get)
}

macro_rules! same_rules {
    ($t:ty) => {
        same_rules!($t, TcGate::PROTOCOL);
    };
    ($t:ty, $protocol:expr) => {
        impl GatePack for $t {
            const ID: &'static str = TcGate::ID;
            const PROTOCOL: &'static str = $protocol;
            const REFINEMENTS: &'static [Refinement] = TcGate::REFINEMENTS;
            const RESOLVERS: &'static [Resolver] = TcGate::RESOLVERS;
        }
    };
}
/// The declaration hooks of toyclone but its model compatibility, forwarded: a double with the protocol text of
/// toyclone must return its declarations (R10.16).
macro_rules! tc_hooks {
    () => {
        fn minimum_firmware() -> Option<String> {
            TcGate::minimum_firmware()
        }
        fn variants() -> rigpack_proto::VariantSet {
            TcGate::variants()
        }
        fn readback(identity: &Identity) -> rigpack_proto::Readback {
            TcGate::readback(identity)
        }
        fn live_set_options(identity: &Identity) -> rigpack_proto::LiveSetOptions {
            TcGate::live_set_options(identity)
        }
        fn restore(identity: &Identity) -> Option<rigpack_proto::Restore> {
            TcGate::restore(identity)
        }
        fn privileged_read_machine(identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
            TcGate::privileged_read_machine(identity)
        }
        fn drift_machine(identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
            TcGate::drift_machine(identity)
        }
        fn verification_machine(identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
            TcGate::verification_machine(identity)
        }
    };
}

#[allow(unused_imports)]
pub(crate) use tc_hooks;

/// The declaration hooks of toypacket, forwarded (R10.16).
#[allow(unused_macros)]
macro_rules! tp_hooks {
    () => {
        fn readback(identity: &Identity) -> rigpack_proto::Readback {
            rigpack_pack_toypacket::gate::TpGate::readback(identity)
        }
        fn generated(identity: &Identity) -> rigpack_proto::GeneratedValues {
            rigpack_pack_toypacket::gate::TpGate::generated(identity)
        }
        fn request_write(identity: &Identity) -> Option<rigpack_proto::RequestWrite> {
            rigpack_pack_toypacket::gate::TpGate::request_write(identity)
        }
        fn operator_slots(identity: &Identity) -> Vec<rigpack_proto::OperatorSlot> {
            rigpack_pack_toypacket::gate::TpGate::operator_slots(identity)
        }
        fn restore(identity: &Identity) -> Option<rigpack_proto::Restore> {
            rigpack_pack_toypacket::gate::TpGate::restore(identity)
        }
    };
}
#[allow(unused_imports)]
pub(crate) use tp_hooks;

/// The model compatibility hook of toyclone, forwarded.
macro_rules! tc_compat {
    () => {
        fn compat() -> rigpack_proto::CompatSet {
            TcGate::compat()
        }
    };
}
#[allow(unused_imports)]
pub(crate) use tc_compat;

same_rules!(TcNarrowRead);
same_rules!(TcTamperedBackup);
same_rules!(TcSendAfterDisconnect);

impl DriverPack for TcNarrowRead {
    fn model_access(model: &str) -> rigpack_proto::ModelAccess {
        TcGate::model_access(model)
    }
    fn spec() -> &'static rigpack_spec::Spec {
        <TcGate as DriverPack>::spec()
    }
    fn identity(image: &[u8]) -> Option<Identity> {
        TcGate::identity(image)
    }
    fn radio_owned() -> rigpack_proto::RadioOwned {
        TcGate::radio_owned()
    }
    tc_hooks!();
    tc_compat!();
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
        Session {
            bounds: &[(IMAGE_LENGTH, NARROW_READ_BOUND)],
            ..TcGate::session(identity)
        }
    }
    fn regions(identity: &Identity) -> &'static [Region] {
        TcGate::regions(identity)
    }
}

/// A write machine whose `SaveBackup` bytes have the first byte inverted.
struct Tampered(Box<dyn Machine>);

impl Tampered {
    fn pass(actions: Vec<Action>) -> Vec<Action> {
        actions
            .into_iter()
            .map(|a| match a {
                Action::SaveBackup(mut b) => {
                    b[0] ^= 0xff;
                    Action::SaveBackup(b)
                }
                other => other,
            })
            .collect()
    }
}

impl Machine for Tampered {
    fn start(&mut self, now: Millis) -> Vec<Action> {
        Tampered::pass(self.0.start(now))
    }
    fn feed(&mut self, bytes: &[u8], now: Millis) -> Vec<Action> {
        Tampered::pass(self.0.feed(bytes, now))
    }
    fn tick(&mut self, now: Millis) -> Vec<Action> {
        Tampered::pass(self.0.tick(now))
    }
    fn disconnected(&mut self) -> Vec<Action> {
        Tampered::pass(self.0.disconnected())
    }
}

impl DriverPack for TcTamperedBackup {
    fn model_access(model: &str) -> rigpack_proto::ModelAccess {
        TcGate::model_access(model)
    }
    fn spec() -> &'static rigpack_spec::Spec {
        <TcGate as DriverPack>::spec()
    }
    fn identity(image: &[u8]) -> Option<Identity> {
        TcGate::identity(image)
    }
    fn radio_owned() -> rigpack_proto::RadioOwned {
        TcGate::radio_owned()
    }
    tc_hooks!();
    tc_compat!();
    fn read_machine(identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
        TcGate::read_machine(identity)
    }
    fn write_machine(
        identity: &Identity,
        image: ApprovedImage,
    ) -> Result<Box<dyn Machine>, ProtoError> {
        TcGate::write_machine(identity, image).map(|m| Box::new(Tampered(m)) as _)
    }
    fn session(identity: &Identity) -> Session<'_> {
        TcGate::session(identity)
    }
    fn regions(identity: &Identity) -> &'static [Region] {
        TcGate::regions(identity)
    }
}

/// A machine that answers a disconnect with the last frame it asked to send, and no failure.
struct Resend {
    inner: Box<dyn Machine>,
    last: Vec<u8>,
}

impl Resend {
    fn boxed(inner: Box<dyn Machine>) -> Box<dyn Machine> {
        Box::new(Resend {
            inner,
            last: Vec::new(),
        })
    }

    fn pass(&mut self, actions: Vec<Action>) -> Vec<Action> {
        for a in &actions {
            if let Action::Send(frame) = a {
                self.last.clone_from(frame);
            }
        }
        actions
    }
}

impl Machine for Resend {
    fn start(&mut self, now: Millis) -> Vec<Action> {
        let a = self.inner.start(now);
        self.pass(a)
    }
    fn feed(&mut self, bytes: &[u8], now: Millis) -> Vec<Action> {
        let a = self.inner.feed(bytes, now);
        self.pass(a)
    }
    fn tick(&mut self, now: Millis) -> Vec<Action> {
        let a = self.inner.tick(now);
        self.pass(a)
    }
    fn disconnected(&mut self) -> Vec<Action> {
        DISCONNECTED.with(|c| c.set(c.get() + 1));
        vec![
            Action::Send(self.last.clone()),
            Action::Send(self.last.clone()),
        ]
    }
}

impl DriverPack for TcSendAfterDisconnect {
    fn model_access(model: &str) -> rigpack_proto::ModelAccess {
        TcGate::model_access(model)
    }
    fn spec() -> &'static rigpack_spec::Spec {
        <TcGate as DriverPack>::spec()
    }
    fn identity(image: &[u8]) -> Option<Identity> {
        TcGate::identity(image)
    }
    fn radio_owned() -> rigpack_proto::RadioOwned {
        TcGate::radio_owned()
    }
    tc_hooks!();
    tc_compat!();
    fn read_machine(identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
        TcGate::read_machine(identity).map(Resend::boxed)
    }
    fn write_machine(
        identity: &Identity,
        image: ApprovedImage,
    ) -> Result<Box<dyn Machine>, ProtoError> {
        TcGate::write_machine(identity, image).map(Resend::boxed)
    }
    fn session(identity: &Identity) -> Session<'_> {
        TcGate::session(identity)
    }
    fn regions(identity: &Identity) -> &'static [Region] {
        TcGate::regions(identity)
    }
}

/// The rate [`TcOddRate`] asks for: declared nowhere, so no gate entry admits its request.
pub const ODD_RATE: u32 = 50000;

/// The TC-1 whose read and write machines change the line rate after the ident (`clone_read_rate`,
/// `clone_write_rate`).
pub struct TcRateChange;

/// The TC-1 whose read and write machines ask for the rate [`ODD_RATE`] instead of the declared one.
pub struct TcOddRate;

/// The TC-1 whose read and write machines send the declared rate-change request, which the gate admits, and then
/// emit a `Configure` with [`ODD_RATE`], a rate the protocol does not declare.
pub struct TcUndeclaredRate;

/// The TC-1 whose probe sends the end frame of a write (a `write_set` frame) instead of the ident.
pub struct TcProbeWrite;

/// The TC-1 whose probe emits a `Configure` before its ident.
pub struct TcProbeConfigure;

/// The TC-1 whose identify machine sends a block read (needs the bound `image_length`) instead of the ident.
pub struct TcIdentBlock;

/// The TC-1 whose identify machine sends the end frame of a write (a `write_set` frame) instead of the ident.
pub struct TcIdentWrite;

/// The TC-1 whose identify machine emits a `Configure` before its ident.
pub struct TcIdentConfigure;

/// The TC-1 whose identify machine is the probe machine: it ends with `Completed`, not with an identity.
pub struct TcIdentCompleted;

/// The TC-1 whose identify machine emits a `SaveBackup` before its ident.
pub struct TcIdentSave;

/// The TC-1 with its own identify machine and a write factory that panics.
pub struct TcIdentNoWrite;

/// The TC-1 whose write factory panics: it shows that the driver never asks for a write machine.
pub struct TcNoWrite;

/// The TC-1 whose `protocol.json` text is not JSON: its plan cannot be parsed.
pub struct TcBadPlan;

impl GatePack for TcBadPlan {
    const ID: &'static str = TcGate::ID;
    const PROTOCOL: &'static str = "not json";
    const REFINEMENTS: &'static [Refinement] = TcGate::REFINEMENTS;
    const RESOLVERS: &'static [Resolver] = TcGate::RESOLVERS;
}

impl DriverPack for TcBadPlan {
    fn model_access(model: &str) -> rigpack_proto::ModelAccess {
        TcGate::model_access(model)
    }
    fn spec() -> &'static rigpack_spec::Spec {
        <TcGate as DriverPack>::spec()
    }
    fn identity(image: &[u8]) -> Option<Identity> {
        TcGate::identity(image)
    }
    fn radio_owned() -> rigpack_proto::RadioOwned {
        TcGate::radio_owned()
    }
    tc_hooks!();
    tc_compat!();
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
}

/// A machine whose every batch goes through `twist`.
struct Twisted {
    inner: Box<dyn Machine>,
    twist: fn(Vec<Action>) -> Vec<Action>,
}

impl Twisted {
    fn boxed(
        twist: fn(Vec<Action>) -> Vec<Action>,
    ) -> impl FnOnce(Box<dyn Machine>) -> Box<dyn Machine> {
        move |inner| Box::new(Twisted { inner, twist })
    }
}

impl Machine for Twisted {
    fn start(&mut self, now: Millis) -> Vec<Action> {
        (self.twist)(self.inner.start(now))
    }
    fn feed(&mut self, bytes: &[u8], now: Millis) -> Vec<Action> {
        (self.twist)(self.inner.feed(bytes, now))
    }
    fn tick(&mut self, now: Millis) -> Vec<Action> {
        (self.twist)(self.inner.tick(now))
    }
    fn disconnected(&mut self) -> Vec<Action> {
        (self.twist)(self.inner.disconnected())
    }
}

/// Every `Send` of `from` becomes a `Send` of `to`.
fn replace(actions: Vec<Action>, from: &[u8], to: Vec<u8>) -> Vec<Action> {
    actions
        .into_iter()
        .map(|a| match a {
            Action::Send(f) if f == from => Action::Send(to.clone()),
            other => other,
        })
        .collect()
}

/// The declared rate-change request becomes the request for [`ODD_RATE`].
fn odd_rate(actions: Vec<Action>) -> Vec<Action> {
    let declared = protocol().rate_change.as_ref().map_or(0, |c| c.rate);
    let from = TcHooks.rate_change_request(declared).unwrap_or_default();
    let to = TcHooks.rate_change_request(ODD_RATE).unwrap_or_default();
    replace(actions, &from, to)
}

/// The `Configure` of the rate change (the declared `rate_change` rate) gets the rate [`ODD_RATE`] instead.
fn undeclared_configure(actions: Vec<Action>) -> Vec<Action> {
    let declared = protocol().rate_change.as_ref().map_or(0, |c| c.rate);
    actions
        .into_iter()
        .map(|a| match a {
            Action::Configure(s) if s.rate == declared => Action::Configure(TransportSettings {
                rate: ODD_RATE,
                ..s
            }),
            other => other,
        })
        .collect()
}

/// The ident becomes the end frame of a write.
fn ident_to_end(actions: Vec<Action>) -> Vec<Action> {
    let end = TcHooks.end_frame().unwrap_or_default();
    replace(actions, &TcHooks.ident_request(), end)
}

/// The ident becomes a block read, which the empty session of an identify cannot admit (it lacks `image_length`).
fn ident_to_block(actions: Vec<Action>) -> Vec<Action> {
    let block = Block {
        address: 0,
        length: 16,
    };
    replace(
        actions,
        &TcHooks.ident_request(),
        TcHooks.read_request(&block),
    )
}

/// A batch that sends the ident starts with a `SaveBackup`.
fn save_backup_first(actions: Vec<Action>) -> Vec<Action> {
    let ident = Action::Send(TcHooks.ident_request());
    match actions.contains(&ident) {
        true => std::iter::once(Action::SaveBackup(vec![1, 2, 3]))
            .chain(actions)
            .collect(),
        false => actions,
    }
}

/// A batch that sends the ident starts with a `Configure` of the spec's serial settings.
fn configure_first(actions: Vec<Action>) -> Vec<Action> {
    let ident = Action::Send(TcHooks.ident_request());
    match (actions.contains(&ident), &protocol().transport) {
        (true, Some(t)) => std::iter::once(Action::Configure(t.clone()))
            .chain(actions)
            .collect(),
        _ => actions,
    }
}

fn read_rate() -> Result<Box<dyn Machine>, ProtoError> {
    clone_read_rate().map(|m| Box::new(m) as _)
}

fn write_rate(image: ApprovedImage) -> Result<Box<dyn Machine>, ProtoError> {
    clone_write_rate(image).map(|m| Box::new(m) as _)
}

/// The identity, the session and the regions of the TC-1; the machines of `$read`, `$write` and `$probe`.
macro_rules! pack {
    ($t:ty, $read:expr, $write:expr, $probe:expr) => {
        pack!(
            $t,
            $read,
            $write,
            $probe,
            || -> Result<Box<dyn Machine>, ProtoError> {
                Err(ProtoError::Spec {
                    step: "identify".to_string(),
                    message: "the pack has no identify machine".to_string(),
                })
            }
        );
    };
    ($t:ty, $read:expr, $write:expr, $probe:expr, $identify:expr) => {
        same_rules!($t);
        impl DriverPack for $t {
            fn model_access(model: &str) -> rigpack_proto::ModelAccess {
                TcGate::model_access(model)
            }
            fn spec() -> &'static rigpack_spec::Spec {
                <TcGate as DriverPack>::spec()
            }
            fn identity(image: &[u8]) -> Option<Identity> {
                TcGate::identity(image)
            }
            fn radio_owned() -> rigpack_proto::RadioOwned {
                TcGate::radio_owned()
            }
            tc_hooks!();
            tc_compat!();
            fn read_machine(identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
                $read(identity)
            }
            fn write_machine(
                identity: &Identity,
                image: ApprovedImage,
            ) -> Result<Box<dyn Machine>, ProtoError> {
                $write(identity, image)
            }
            fn session(identity: &Identity) -> Session<'_> {
                TcGate::session(identity)
            }
            fn regions(identity: &Identity) -> &'static [Region] {
                TcGate::regions(identity)
            }
            fn probe_machine() -> Result<Box<dyn Machine>, ProtoError> {
                $probe()
            }
            fn identify_machine() -> Result<Box<dyn Machine>, ProtoError> {
                $identify()
            }
        }
    };
}

pack!(
    TcRateChange,
    |_: &Identity| read_rate(),
    |_: &Identity, image| write_rate(image),
    TcGate::probe_machine
);
pack!(
    TcOddRate,
    |_: &Identity| read_rate().map(Twisted::boxed(odd_rate)),
    |_: &Identity, image| write_rate(image).map(Twisted::boxed(odd_rate)),
    TcGate::probe_machine
);
pack!(
    TcUndeclaredRate,
    |_: &Identity| read_rate().map(Twisted::boxed(undeclared_configure)),
    |_: &Identity, image| write_rate(image).map(Twisted::boxed(undeclared_configure)),
    TcGate::probe_machine
);
pack!(
    TcNoWrite,
    TcGate::read_machine,
    |_: &Identity, _: ApprovedImage| -> Result<Box<dyn Machine>, ProtoError> {
        panic!("the write factory must not be called")
    },
    TcGate::probe_machine
);
pack!(
    TcProbeWrite,
    TcGate::read_machine,
    TcGate::write_machine,
    || TcGate::probe_machine().map(Twisted::boxed(ident_to_end))
);
pack!(
    TcProbeConfigure,
    TcGate::read_machine,
    TcGate::write_machine,
    || TcGate::probe_machine().map(Twisted::boxed(configure_first))
);
pack!(
    TcIdentNoWrite,
    TcGate::read_machine,
    |_: &Identity, _: ApprovedImage| -> Result<Box<dyn Machine>, ProtoError> {
        panic!("the write factory must not be called")
    },
    TcGate::probe_machine,
    TcGate::identify_machine
);
pack!(
    TcIdentBlock,
    TcGate::read_machine,
    TcGate::write_machine,
    TcGate::probe_machine,
    || TcGate::identify_machine().map(Twisted::boxed(ident_to_block))
);
pack!(
    TcIdentWrite,
    TcGate::read_machine,
    TcGate::write_machine,
    TcGate::probe_machine,
    || TcGate::identify_machine().map(Twisted::boxed(ident_to_end))
);
pack!(
    TcIdentConfigure,
    TcGate::read_machine,
    TcGate::write_machine,
    TcGate::probe_machine,
    || TcGate::identify_machine().map(Twisted::boxed(configure_first))
);
pack!(
    TcIdentCompleted,
    TcGate::read_machine,
    TcGate::write_machine,
    TcGate::probe_machine,
    TcGate::probe_machine
);
pack!(
    TcIdentSave,
    TcGate::read_machine,
    TcGate::write_machine,
    TcGate::probe_machine,
    || TcGate::identify_machine().map(Twisted::boxed(save_backup_first))
);

/// toyclone's protocol text with `section` (a member and its comma) as its first member. `N` is the length of both.
const fn with_member<const N: usize>(section: &str) -> [u8; N] {
    let (s, base) = (section.as_bytes(), TcGate::PROTOCOL.as_bytes());
    assert!(base[0] == b'{' && N == base.len() + s.len());
    let mut out = [b'{'; N];
    let mut i = 1;
    while i < N {
        out[i] = if i <= s.len() {
            s[i - 1]
        } else {
            base[i - s.len()]
        };
        i += 1;
    }
    out
}

macro_rules! protocol_with_member {
    ($(#[$doc:meta])* $name:ident, $section:expr) => {
        $(#[$doc])*
        const $name: &str = {
            const TEXT: [u8; TcGate::PROTOCOL.len() + $section.len()] = with_member($section);
            match std::str::from_utf8(&TEXT) {
                Ok(text) => text,
                Err(_) => panic!("the text is UTF-8"),
            }
        };
    };
}

protocol_with_member!(
    /// The dictionary of [`TcWriteForbidden`] and [`TcAccessMore`]: it forbids the write to TC1A and TC1F.
    WRITE_FORBIDDEN,
    r#""model_access": [{"model": "TC1A", "read": true, "write": false},
                        {"model": "TC1F", "read": true, "write": false}],"#
);
protocol_with_member!(
    /// The dictionary of [`TcReadWriteForbidden`]: it forbids both paths of TC1A.
    READ_WRITE_FORBIDDEN,
    r#""model_access": [{"model": "TC1A", "read": false, "write": false}],"#
);

/// A toyclone double whose model access is fixed for every model (P43, ADR 0033 approval (c)): the verification
/// status and the two allowances. toyclone's own protocol forbids nothing, so the refusal of a forbidden path and of an
/// unknown model is proven on these doubles, in both tiers. The last argument is the protocol text; two doubles have one
/// that does not match the hook (R10.16). Everything else is toyclone's.
macro_rules! access_double {
    ($(#[$doc:meta])* $t:ident, $status:expr, $read:expr, $write:expr, $protocol:expr) => {
        $(#[$doc])*
        pub struct $t;
        same_rules!($t, $protocol);
        impl DriverPack for $t {
            fn model_access(_model: &str) -> rigpack_proto::ModelAccess {
                rigpack_proto::ModelAccess {
                    status: $status,
                    read: $read,
                    write: $write,
                }
            }
            fn spec() -> &'static rigpack_spec::Spec {
                <TcGate as DriverPack>::spec()
            }
            fn identity(image: &[u8]) -> Option<Identity> {
                TcGate::identity(image)
            }
            fn radio_owned() -> rigpack_proto::RadioOwned {
                TcGate::radio_owned()
            }
            tc_hooks!();
            tc_compat!();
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
        }
    };
}

access_double!(
    /// A verified model whose write allowance is false (the read is allowed).
    TcWriteForbidden,
    rigpack_spec::ModelStatus::Verified,
    true,
    false,
    WRITE_FORBIDDEN
);
access_double!(
    /// A verified model whose read and write allowances are both false.
    TcReadWriteForbidden,
    rigpack_spec::ModelStatus::Verified,
    false,
    false,
    READ_WRITE_FORBIDDEN
);
access_double!(
    /// A model the pack identifies but its version dictionary does not list: the status is unknown.
    TcStatusUnknown,
    rigpack_spec::ModelStatus::Unknown,
    true,
    true,
    TcGate::PROTOCOL
);
access_double!(
    /// A model that is listed but not verified, whatever its model code says.
    TcStatusUnverified,
    rigpack_spec::ModelStatus::Unverified,
    true,
    true,
    TcGate::PROTOCOL
);
access_double!(
    /// A hook that says verified for every model, also for TC1F that the dictionary lists as unverified: the hook's
    /// status is better than the declared one, refused by the declaration check (R10.16).
    TcStatusBetter,
    rigpack_spec::ModelStatus::Verified,
    true,
    true,
    TcGate::PROTOCOL
);
access_double!(
    /// The dictionary forbids the write and the hook allows it: refused by the declaration check.
    TcAccessMore,
    rigpack_spec::ModelStatus::Verified,
    true,
    true,
    WRITE_FORBIDDEN
);
access_double!(
    /// The dictionary allows both paths and the hook forbids the write: refused by the declaration check.
    TcAccessLess,
    rigpack_spec::ModelStatus::Verified,
    true,
    false,
    TcGate::PROTOCOL
);

/// A toyclone double with its own model compatibility set (P45, ADR 0033 approval (e)) and its own conversion: the
/// pairs and positions of the set, and what `convert_image` returns for the declared rule. toyclone's own pairs are
/// proven with `TcGate`; these doubles prove the refusals and the order of the checks that its facts cannot reach.
macro_rules! compat_double {
    ($(#[$doc:meta])* $t:ident, $positions:expr, $pairs:expr, $convert:expr) => {
        $(#[$doc])*
        pub struct $t;
        same_rules!($t);
        impl DriverPack for $t {
            fn model_access(model: &str) -> rigpack_proto::ModelAccess {
                TcGate::model_access(model)
            }
            fn spec() -> &'static rigpack_spec::Spec {
                <TcGate as DriverPack>::spec()
            }
            fn identity(image: &[u8]) -> Option<Identity> {
                TcGate::identity(image)
            }
            fn radio_owned() -> rigpack_proto::RadioOwned {
                TcGate::radio_owned()
            }

                        fn compat() -> rigpack_proto::CompatSet {
                rigpack_proto::CompatSet::new($positions, $pairs)
            }
            fn convert_image(
                conversion: &str,
                params: &std::collections::BTreeMap<String, i64>,
                image: &[u8],
                template: &[u8],
            ) -> Result<Vec<u8>, ProtoError> {
                let f: fn(&str, &std::collections::BTreeMap<String, i64>, &[u8], &[u8]) -> Result<Vec<u8>, ProtoError> = $convert;
                f(conversion, params, image, template)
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
        }
    };
}

/// A toyclone double whose radio-owned hook returns `$hook()` (R10.16). The dictionary is toyclone's, so every double
/// whose declaration is not toyclone's own is refused before any line opens.
macro_rules! owned_double {
    ($(#[$doc:meta])* $t:ident, $hook:expr) => {
        $(#[$doc])*
        pub struct $t;
        same_rules!($t);
        impl DriverPack for $t {
            fn model_access(model: &str) -> rigpack_proto::ModelAccess {
                TcGate::model_access(model)
            }
            fn spec() -> &'static rigpack_spec::Spec {
                <TcGate as DriverPack>::spec()
            }
            fn identity(image: &[u8]) -> Option<Identity> {
                TcGate::identity(image)
            }
            fn radio_owned() -> rigpack_proto::RadioOwned {
                let f: fn(rigpack_proto::RadioOwned) -> rigpack_proto::RadioOwned = $hook;
                f(TcGate::radio_owned())
            }
            tc_hooks!();
            tc_compat!();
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
        }
    };
}

/// A toyclone pack that declares the section in its dictionary and does not implement the hook (the default is empty).
pub struct TcNoOwnedHook;
same_rules!(TcNoOwnedHook);
impl DriverPack for TcNoOwnedHook {
    fn model_access(model: &str) -> rigpack_proto::ModelAccess {
        TcGate::model_access(model)
    }
    fn spec() -> &'static rigpack_spec::Spec {
        <TcGate as DriverPack>::spec()
    }
    fn identity(image: &[u8]) -> Option<Identity> {
        TcGate::identity(image)
    }
    tc_hooks!();
    tc_compat!();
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
}

/// `d` with `f` applied to its sets and kinds, resolved again against toyclone's spec: the declaration of a hook that
/// resolves what it builds (R10.18).
fn redeclared(
    d: rigpack_proto::RadioOwned,
    f: impl FnOnce(&mut Vec<rigpack_proto::OwnedSet>, &mut Vec<rigpack_proto::KindParts>),
) -> rigpack_proto::RadioOwned {
    let mut sets = d.sets().to_vec();
    let mut kinds = d.kinds().to_vec();
    f(&mut sets, &mut kinds);
    rigpack_proto::RadioOwned::new(sets, kinds)
        .resolve(rigpack_pack_toyclone::toyclone_spec())
        .expect("the changed declaration resolves against toyclone's spec")
}

/// `marker` with its value replaced.
fn with_value(marker: &rigpack_proto::Marker, value: Vec<u8>) -> rigpack_proto::Marker {
    rigpack_proto::Marker::new(marker.source(), marker.field(), value)
}

/// `marker` with its source replaced.
fn with_source(
    marker: &rigpack_proto::Marker,
    source: rigpack_proto::MarkerSource,
) -> rigpack_proto::Marker {
    rigpack_proto::Marker::new(source, marker.field(), marker.value().to_vec())
}

owned_double!(
    /// The hook returns toyclone's declaration unchanged.
    TcOwnedSame,
    |d| d
);
owned_double!(
    /// The hook returns toyclone's declaration with markers built in code and never resolved (R10.18).
    TcOwnedUnresolved,
    |d| {
        let mut sets = d.sets().to_vec();
        for m in sets.iter_mut().flat_map(|s| s.markers.iter_mut()) {
            *m = with_value(m, m.value().to_vec());
        }
        rigpack_proto::RadioOwned::new(sets, d.kinds().to_vec())
    }
);
owned_double!(
    /// The hook returns an extra set that the dictionary does not declare.
    TcOwnedExtraSet,
    |d| redeclared(d, |sets, _| {
        sets.insert(
            0,
            rigpack_proto::OwnedSet {
                id: "extra".to_string(),
                ..rigpack_proto::OwnedSet::default()
            },
        )
    })
);
owned_double!(
    /// The hook returns a set with an extra range.
    TcOwnedExtraPart,
    |d| redeclared(d, |sets, _| {
        sets[0].ranges.push(rigpack_proto::OwnedRange {
            id: "extra_part".to_string(),
            start: 10,
            length: 2,
        })
    })
);
owned_double!(
    /// The hook returns a merge with a changed mask.
    TcOwnedChangedMask,
    |d| redeclared(d, |sets, _| sets[0].merges[0].mask[0] = 0x0f)
);
owned_double!(
    /// The hook returns a marker with a changed value.
    TcOwnedChangedMarker,
    |d| redeclared(d, |sets, _| sets[0].markers[0] =
        with_value(&sets[0].markers[0], vec![0x01, 0x02]))
);
owned_double!(
    /// The hook returns a marker that reads another source.
    TcOwnedChangedSource,
    |d| redeclared(d, |sets, _| sets[0].markers[0] =
        with_source(&sets[0].markers[0], rigpack_proto::MarkerSource::Image))
);
owned_double!(
    /// The hook leaves out the write kind that the dictionary declares.
    TcOwnedNoKind,
    |d| redeclared(d, |_, kinds| kinds.clear())
);
owned_double!(
    /// The hook leaves out the sets that the dictionary declares and keeps the write kind.
    TcOwnedNoSets,
    |d| redeclared(d, |sets, _| sets.clear())
);

/// The model-string position of toyclone's header (the model code).
pub fn tc_model_position() -> Vec<rigpack_proto::ModelPosition> {
    vec![rigpack_proto::ModelPosition { offset: 4, size: 4 }]
}

/// A position of four bytes that no toyclone image holds a model code at (the header's firmware field), so every image
/// disagrees with its identity model there.
pub fn tc_wrong_position() -> Vec<rigpack_proto::ModelPosition> {
    vec![rigpack_proto::ModelPosition { offset: 8, size: 4 }]
}

/// A declared pair of `image` and `radio`: write as is, or convert by the rule `image_scaled` with `offset_scale` 1.
pub fn tc_pair(image: &str, radio: &str, convert: bool) -> rigpack_proto::CompatPair {
    rigpack_proto::CompatPair {
        image: image.to_string(),
        radio: radio.to_string(),
        outcome: if convert {
            rigpack_proto::CompatOutcome::Convert {
                conversion: "image_scaled".to_string(),
                params: std::collections::BTreeMap::from([("offset_scale".to_string(), 1)]),
            }
        } else {
            rigpack_proto::CompatOutcome::WriteAsIs
        },
    }
}

fn convert_by_toyclone(
    conversion: &str,
    params: &std::collections::BTreeMap<String, i64>,
    image: &[u8],
    template: &[u8],
) -> Result<Vec<u8>, ProtoError> {
    TcGate::convert_image(conversion, params, image, template)
}

fn convert_fails(
    conversion: &str,
    _params: &std::collections::BTreeMap<String, i64>,
    _image: &[u8],
    _template: &[u8],
) -> Result<Vec<u8>, ProtoError> {
    Err(ProtoError::Spec {
        step: "model_compatibility".to_string(),
        message: format!("the rule {conversion} fails"),
    })
}

fn convert_keeps_the_image(
    _conversion: &str,
    _params: &std::collections::BTreeMap<String, i64>,
    image: &[u8],
    _template: &[u8],
) -> Result<Vec<u8>, ProtoError> {
    Ok(image.to_vec())
}

fn convert_cuts_the_image(
    _conversion: &str,
    _params: &std::collections::BTreeMap<String, i64>,
    _image: &[u8],
    template: &[u8],
) -> Result<Vec<u8>, ProtoError> {
    Ok(template[..template.len() - 1].to_vec())
}

compat_double!(
    /// Write as is from TC1E to TC1A (the pair of toyclone, declared by the double), with toyclone's conversion.
    TcPairAsIs,
    tc_model_position(),
    vec![tc_pair("TC1E", "TC1A", false)],
    convert_by_toyclone
);
compat_double!(
    /// A write-as-is pair from TC1A to the unverified TC1F: the declared pair's radio model needs the flag.
    TcPairToUnverified,
    tc_model_position(),
    vec![tc_pair("TC1A", "TC1F", false)],
    convert_by_toyclone
);
compat_double!(
    /// A write-as-is pair from TC1A to TC1B: the models are of different layouts (a size difference).
    TcPairAcrossSize,
    tc_model_position(),
    vec![tc_pair("TC1A", "TC1B", false)],
    convert_by_toyclone
);
compat_double!(
    /// A convert pair from TC1F to TC1A whose rule fails.
    TcConvertFails,
    tc_model_position(),
    vec![tc_pair("TC1F", "TC1A", true)],
    convert_fails
);
compat_double!(
    /// A convert pair from TC1F to TC1A whose result is the unconverted image: it still has the model TC1F.
    TcConvertKeepsImage,
    tc_model_position(),
    vec![tc_pair("TC1F", "TC1A", true)],
    convert_keeps_the_image
);
compat_double!(
    /// A convert pair from TC1F to TC1A whose result has one byte too few.
    TcConvertWrongSize,
    tc_model_position(),
    vec![tc_pair("TC1F", "TC1A", true)],
    convert_cuts_the_image
);
compat_double!(
    /// A declared position at which no image holds its model code: every image disagrees with its identity model.
    TcPairWrongText,
    tc_wrong_position(),
    vec![tc_pair("TC1E", "TC1A", false)],
    convert_by_toyclone
);
