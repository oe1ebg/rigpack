//! The links of a session: [`SessionLink`], what the pump of the session core ([`super::run_session`]) uses, its two
//! public adapters [`StreamLink`] and [`PacketLink`], and the openers that hand them out to the driver.
//!
//! * A stream receive waits until the machine's deadline on the transport's clock and returns whatever bytes arrived.
//! * A packet receive asks for one packet, waiting at most the time left to the machine's deadline, into a buffer of
//!   the `in_buffer_size` of the pack's declared USB settings. When the deadline has already passed, nothing is
//!   received: the session ticks the machine.
//!
//! Every send takes a [`GatedFrame`] and every vendor control request a [`GatedVendorRequest`]; a link holds no other
//! way to the transport. A link passes the transport's mapping of a control to vendor requests through.

use rigpack_proto::{GatedFrame, GatedVendorRequest, Millis, VendorRequest};

use crate::error::{IoError, Result};
use crate::transport::{Control, Opener, PacketOpener, PacketTransport, StreamTransport};

/// A link of a session, whatever its kind: what [`super::run_session`] sends on, receives from and applies line
/// settings to. Every send takes a [`GatedFrame`]; the session hands it only frames its gate admitted.
pub trait SessionLink {
    /// Send one gated frame.
    fn send(&mut self, frame: GatedFrame) -> Result<()>;
    /// What arrived by `deadline` on the link's clock; `Timeout` when nothing did.
    fn recv(&mut self, deadline: Millis) -> Result<Vec<u8>>;
    /// The link's clock now.
    fn now(&self) -> Millis;
    /// Apply a typed setting.
    fn apply(&mut self, control: Control) -> Result<()>;
    /// The inert vendor requests that carry out `control` on the link's bridge, in order; empty (the default) when
    /// [`SessionLink::apply`] applies it. The session gates them before it performs any of them.
    fn vendor_requests(&self, control: &Control) -> Result<Vec<VendorRequest>> {
        let _ = control;
        Ok(Vec::new())
    }
    /// Perform one vendor request the gate admitted. The default refuses it (no bridge).
    fn vendor(&mut self, request: GatedVendorRequest) -> Result<Vec<u8>> {
        Err(IoError::Unsupported(format!(
            "vendor request {} ({}) on a link without a bridge",
            request.request(),
            request.entry()
        )))
    }
}

/// A stream transport as a session link: a receive waits until the deadline and returns whatever bytes arrived.
/// It owns its transport; a caller that keeps the transport passes `&mut transport` (a `&mut` of a transport is one).
pub struct StreamLink<'a>(Box<dyn StreamTransport + 'a>);

impl<'a> StreamLink<'a> {
    /// `transport` as a session link.
    pub fn new(transport: impl StreamTransport + 'a) -> StreamLink<'a> {
        StreamLink(Box::new(transport))
    }
}

impl SessionLink for StreamLink<'_> {
    fn send(&mut self, frame: GatedFrame) -> Result<()> {
        self.0.send(frame)
    }

    fn recv(&mut self, deadline: Millis) -> Result<Vec<u8>> {
        self.0.recv(deadline)
    }

    fn now(&self) -> Millis {
        self.0.now()
    }

    fn apply(&mut self, control: Control) -> Result<()> {
        self.0.apply(control)
    }

    fn vendor_requests(&self, control: &Control) -> Result<Vec<VendorRequest>> {
        self.0.vendor_requests(control)
    }

    fn vendor(&mut self, request: GatedVendorRequest) -> Result<Vec<u8>> {
        self.0.vendor(request)
    }
}

/// A packet transport as a session link: one receive is one packet of at most `max_len` bytes, waiting at most the
/// time left to the deadline (none when it has passed: the session ticks the machine).
/// It owns its transport; a caller that keeps the transport passes `&mut transport`.
pub struct PacketLink<'a> {
    link: Box<dyn PacketTransport + 'a>,
    max_len: usize,
}

impl<'a> PacketLink<'a> {
    /// `transport` as a session link whose receives take at most `max_len` bytes.
    pub fn new(transport: impl PacketTransport + 'a, max_len: usize) -> PacketLink<'a> {
        PacketLink {
            link: Box::new(transport),
            max_len,
        }
    }
}

impl SessionLink for PacketLink<'_> {
    fn send(&mut self, frame: GatedFrame) -> Result<()> {
        self.link.send(frame)
    }

    fn recv(&mut self, deadline: Millis) -> Result<Vec<u8>> {
        let now = self.link.now();
        if deadline <= now {
            return Err(IoError::Timeout);
        }
        self.link.recv(deadline - now, self.max_len)
    }

    fn now(&self) -> Millis {
        self.link.now()
    }

    fn apply(&mut self, control: Control) -> Result<()> {
        self.link.apply(control)
    }

    fn vendor_requests(&self, control: &Control) -> Result<Vec<VendorRequest>> {
        self.link.vendor_requests(control)
    }

    fn vendor(&mut self, request: GatedVendorRequest) -> Result<Vec<u8>> {
        self.link.vendor(request)
    }
}

/// Opens the link of each session: the first time, and again for the reconnect.
pub(crate) trait LinkOpener {
    /// Open the link. An error is a failed attempt.
    fn open_link(&mut self) -> Result<Box<dyn SessionLink>>;
}

impl<T: Opener + ?Sized> LinkOpener for T {
    fn open_link(&mut self) -> Result<Box<dyn SessionLink>> {
        self.open()
            .map(|l| Box::new(StreamLink(l)) as Box<dyn SessionLink>)
    }
}

/// The stream opener of a driver run.
pub(crate) struct Streams<'a>(pub(crate) &'a mut dyn Opener);

impl LinkOpener for Streams<'_> {
    fn open_link(&mut self) -> Result<Box<dyn SessionLink>> {
        self.0.open_link()
    }
}

/// The packet opener of a driver run, with the receive size of the pack's USB settings.
pub(crate) struct Packets<'a> {
    pub(crate) opener: &'a mut dyn PacketOpener,
    pub(crate) max_len: usize,
}

impl LinkOpener for Packets<'_> {
    fn open_link(&mut self) -> Result<Box<dyn SessionLink>> {
        let max_len = self.max_len;
        self.opener
            .open()
            .map(|link| Box::new(PacketLink { link, max_len }) as Box<dyn SessionLink>)
    }
}
