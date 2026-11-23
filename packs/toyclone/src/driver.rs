//! The TC-1 as a [`DriverPack`] (ADR 0014): what the radio-neutral driver of `rigpack-io` needs from this pack.
//!
//! * The identity of an image: the model code and the firmware of its header, and the size of the model's layout.
//!   An image without the magic or with a model code the spec does not list has none.
//! * The read machine is [`crate::proto::clone_read`]; the write machine is the `clone_write` sequence over an
//!   [`ApprovedImage`]. The protocol has one block plan (layout `a`): a radio of layout `b` is read with it, so its
//!   backup has the plan's size, and the driver's size check refuses the write.
//! * The gate session targets the identity's model and caps block addresses with the session bound `image_length`
//!   (the image size of the block plan).
//! * The regions are those of the identity's layout of `tc_image` (the spare region of layout `a` has a volatile
//!   range).
//! * The probe machine of the rate search is [`crate::proto::probe`] (the ident of the `probe` sequence).
//!
//! With the feature `testkit` (and in this crate's tests) variants exist for the driver's tests: one whose session
//! narrows the read path, one whose write machine reports a changed backup, one whose machines answer a disconnect
//! with a frame to send instead of their failure, one whose machines change the line rate inside each session
//! ([`TcRateChange`]), one whose machines ask for a rate no gate entry admits ([`TcOddRate`]), one whose machines
//! switch the line to a rate the protocol does not declare after an admitted rate-change request
//! ([`TcUndeclaredRate`]), and two whose probe
//! misbehaves: it sends a write-set frame ([`TcProbeWrite`]) or emits a `Configure` ([`TcProbeConfigure`]).

use std::collections::BTreeMap;
use std::sync::OnceLock;

use rigpack_proto::{ApprovedImage, DriverPack, Identity, Machine, ProtoError, Session};
use rigpack_spec::Region;

use crate::gate::TcGate;
use crate::proto::{clone_read, clone_write, probe, protocol, IMAGE_LENGTH};
use crate::{layout_of, toyclone_spec, IMAGE};

/// The text of a header field of the image, if the bytes hold it.
fn header_text<'a>(image: &'a [u8], key: &str) -> Option<&'a str> {
    let f = toyclone_spec().field(key)?;
    std::str::from_utf8(image.get(f.offset..f.offset + f.size)?).ok()
}

/// The identity of a TC-1 image: model code, firmware (without its padding) and the size of the model's layout.
pub fn identity(image: &[u8]) -> Option<Identity> {
    let spec = toyclone_spec();
    layout_of(spec, IMAGE, image)?;
    let model = header_text(image, "tc.header.model_code")?;
    let layout = spec
        .format(IMAGE)?
        .layouts
        .iter()
        .find(|l| l.models.iter().any(|m| m == model))?;
    let firmware = header_text(image, "tc.header.firmware")?;
    Some(Identity {
        model: model.to_string(),
        firmware: firmware.trim_end().to_string(),
        size: layout.size,
    })
}

/// The regions of every layout of `tc_image`, by layout name, sorted by offset.
fn layouts() -> &'static BTreeMap<String, Vec<Region>> {
    static R: OnceLock<BTreeMap<String, Vec<Region>>> = OnceLock::new();
    R.get_or_init(|| {
        let spec = toyclone_spec();
        spec.format(IMAGE)
            .map(|f| f.layouts.as_slice())
            .unwrap_or_default()
            .iter()
            .map(|l| {
                let mut v: Vec<Region> = spec.regions_of(IMAGE, &l.name).cloned().collect();
                v.sort_by_key(|r| r.offset);
                (l.name.clone(), v)
            })
            .collect()
    })
}

/// The regions of the layout of a model (none for a model the spec does not list).
pub fn regions_of_model(model: &str) -> &'static [Region] {
    let spec = toyclone_spec();
    spec.format(IMAGE)
        .and_then(|f| {
            f.layouts
                .iter()
                .find(|l| l.models.iter().any(|m| m == model))
        })
        .and_then(|l| layouts().get(&l.name))
        .map_or(&[], Vec::as_slice)
}

/// The session bounds of every toyclone driver session: `image_length` is the image size of the block plan.
fn bounds() -> &'static [(&'static str, u64)] {
    static B: OnceLock<[(&'static str, u64); 1]> = OnceLock::new();
    B.get_or_init(|| {
        let size = protocol().block_plan().map_or(0, |p| p.image_size as u64);
        [(IMAGE_LENGTH, size)]
    })
}

/// The write machine of the `clone_write` sequence over an approved image.
fn write_machine(image: ApprovedImage) -> Result<Box<dyn Machine>, ProtoError> {
    clone_write(image).map(|m| Box::new(m) as _)
}

impl DriverPack for TcGate {
    fn identity(image: &[u8]) -> Option<Identity> {
        identity(image)
    }

    fn read_machine(_identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
        clone_read().map(|m| Box::new(m) as _)
    }

    fn write_machine(
        _identity: &Identity,
        image: ApprovedImage,
    ) -> Result<Box<dyn Machine>, ProtoError> {
        write_machine(image)
    }

    fn session(identity: &Identity) -> Session<'_> {
        Session {
            opt_ins: &[],
            target: Some(&identity.model),
            bounds: bounds(),
        }
    }

    fn regions(identity: &Identity) -> &'static [Region] {
        regions_of_model(&identity.model)
    }

    fn probe_machine() -> Result<Box<dyn Machine>, ProtoError> {
        probe().map(|m| Box::new(m) as _)
    }
}

#[cfg(any(test, feature = "testkit"))]
pub use variants::{
    disconnected_calls, TcNarrowRead, TcOddRate, TcProbeConfigure, TcProbeWrite, TcRateChange,
    TcSendAfterDisconnect, TcTamperedBackup, TcUndeclaredRate, NARROW_READ_BOUND, ODD_RATE,
};

#[cfg(any(test, feature = "testkit"))]
mod variants {
    //! Variants of the TC-1 driver pack for the driver's tests. Same rules, same image policy.

    use std::cell::Cell;

    use rigpack_proto::{
        Action, ApprovedImage, BlockHooks, DriverPack, GatePack, Identity, Machine, Millis,
        ProtoError, Refinement, Resolver, Session, TransportSettings,
    };
    use rigpack_spec::Region;

    use crate::gate::TcGate;
    use crate::proto::{clone_read_rate, clone_write_rate, protocol, TcHooks, IMAGE_LENGTH};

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
            impl GatePack for $t {
                const ID: &'static str = TcGate::ID;
                const PROTOCOL: &'static str = TcGate::PROTOCOL;
                const REFINEMENTS: &'static [Refinement] = TcGate::REFINEMENTS;
                const RESOLVERS: &'static [Resolver] = TcGate::RESOLVERS;
            }
        };
    }
    same_rules!(TcNarrowRead);
    same_rules!(TcTamperedBackup);
    same_rules!(TcSendAfterDisconnect);

    impl DriverPack for TcNarrowRead {
        fn identity(image: &[u8]) -> Option<Identity> {
            TcGate::identity(image)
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
        fn identity(image: &[u8]) -> Option<Identity> {
            TcGate::identity(image)
        }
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
        fn identity(image: &[u8]) -> Option<Identity> {
            TcGate::identity(image)
        }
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
                Action::Configure(s) if s.rate == declared => {
                    Action::Configure(TransportSettings {
                        rate: ODD_RATE,
                        ..s
                    })
                }
                other => other,
            })
            .collect()
    }

    /// The ident becomes the end frame of a write.
    fn ident_to_end(actions: Vec<Action>) -> Vec<Action> {
        let end = TcHooks.end_frame().unwrap_or_default();
        replace(actions, &TcHooks.ident_request(), end)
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
            same_rules!($t);
            impl DriverPack for $t {
                fn identity(image: &[u8]) -> Option<Identity> {
                    TcGate::identity(image)
                }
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
}
