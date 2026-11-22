//! The links of a driver session: a stream transport or a packet transport, as the one session loop uses them, and
//! the openers that hand them out.
//!
//! * A stream receive waits until the machine's deadline on the transport's clock and returns whatever bytes arrived.
//! * A packet receive asks for one packet, waiting at most the time left to the machine's deadline, into a buffer of
//!   the `in_buffer_size` of the pack's declared USB settings. When the deadline has already passed, nothing is
//!   received: the session ticks the machine.
//!
//! Every send takes a [`GatedFrame`]; a link holds no other way to the transport.

use rigpack_proto::{GatedFrame, Millis};

use crate::error::{IoError, Result};
use crate::transport::{Control, Opener, PacketOpener, PacketTransport, StreamTransport};

/// A link of a session, whatever its kind.
pub(crate) trait Link {
    /// Send one gated frame.
    fn send(&mut self, frame: GatedFrame) -> Result<()>;
    /// What arrived by `deadline` on the link's clock; `Timeout` when nothing did.
    fn recv(&mut self, deadline: Millis) -> Result<Vec<u8>>;
    /// The link's clock now.
    fn now(&self) -> Millis;
    /// Apply a typed setting.
    fn apply(&mut self, control: Control) -> Result<()>;
}

/// A stream transport as a session link.
pub(crate) struct StreamLink(pub(crate) Box<dyn StreamTransport>);

impl Link for StreamLink {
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
}

/// A packet transport as a session link: one receive is one packet of at most `max_len` bytes.
pub(crate) struct PacketLink {
    pub(crate) link: Box<dyn PacketTransport>,
    pub(crate) max_len: usize,
}

impl Link for PacketLink {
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
}

/// Opens the link of each session: the first time, and again for the reconnect.
pub(crate) trait LinkOpener {
    /// Open the link. An error is a failed attempt.
    fn open_link(&mut self) -> Result<Box<dyn Link>>;
}

impl<T: Opener + ?Sized> LinkOpener for T {
    fn open_link(&mut self) -> Result<Box<dyn Link>> {
        self.open()
            .map(|l| Box::new(StreamLink(l)) as Box<dyn Link>)
    }
}

/// The stream opener of a driver run.
pub(crate) struct Streams<'a>(pub(crate) &'a mut dyn Opener);

impl LinkOpener for Streams<'_> {
    fn open_link(&mut self) -> Result<Box<dyn Link>> {
        self.0.open_link()
    }
}

/// The packet opener of a driver run, with the receive size of the pack's USB settings.
pub(crate) struct Packets<'a> {
    pub(crate) opener: &'a mut dyn PacketOpener,
    pub(crate) max_len: usize,
}

impl LinkOpener for Packets<'_> {
    fn open_link(&mut self) -> Result<Box<dyn Link>> {
        let max_len = self.max_len;
        self.opener
            .open()
            .map(|link| Box::new(PacketLink { link, max_len }) as Box<dyn Link>)
    }
}
