//! [`PacketStream`]: a stream transport over a packet transport (SPEC R10, ADR 0013, ADR 0015). A stream protocol (a
//! serial line behind a USB bridge, say) runs over a bulk pair through it.
//!
//! * A send forwards the [`GatedFrame`] as one packet, unchanged: no OUT header and no added byte. Every byte that
//!   reaches the device is a gated frame.
//! * A receive takes packets until the deadline on the packet transport's clock and strips the pack's
//!   `usb.in_header_bytes` from the front of each one. An empty packet or one that is only the header yields no bytes
//!   and is not an error; a packet shorter than the header (but not empty) is `short-packet`, which names its
//!   length. The first packet with payload is returned. `Timeout` when no payload byte arrived by the deadline,
//!   `Disconnected` when the packet transport is gone.
//! * Controls, vendor requests and their mapping pass through to the packet transport.
//!
//! The adapter holds no chip facts: the header size and the IN buffer come from the pack's [`UsbSettings`].
//!
//! No method takes raw bytes to send:
//!
//! ```compile_fail
//! use rigpack_io::{PacketFake, PacketStream, StreamTransport};
//! fn raw(t: &mut PacketStream<PacketFake>) {
//!     let _ = t.send(vec![0x01u8]);
//! }
//! ```

use rigpack_proto::{GatedFrame, GatedVendorRequest, Millis, UsbSettings, VendorRequest};

use crate::error::{IoError, Result};
use crate::transport::{Control, PacketTransport, StreamTransport};

/// A stream transport over the packet transport `T`.
pub struct PacketStream<T: PacketTransport> {
    inner: T,
    max_len: usize,
    header: usize,
}

impl<T: PacketTransport> PacketStream<T> {
    /// `transport` as a stream: a receive takes packets of at most `in_buffer_size` bytes and strips
    /// `in_header_bytes` from each, both from the pack's `settings`.
    pub fn new(transport: T, settings: &UsbSettings) -> PacketStream<T> {
        PacketStream {
            inner: transport,
            max_len: settings.in_buffer_size,
            header: settings.in_header_bytes,
        }
    }

    /// The packet transport.
    pub fn into_inner(self) -> T {
        self.inner
    }
}

impl<T: PacketTransport> StreamTransport for PacketStream<T> {
    fn send(&mut self, frame: GatedFrame) -> Result<()> {
        self.inner.send(frame)
    }

    fn recv(&mut self, deadline: Millis) -> Result<Vec<u8>> {
        loop {
            let now = self.inner.now();
            if deadline <= now {
                return Err(IoError::Timeout);
            }
            let packet = self.inner.recv(deadline - now, self.max_len)?;
            match packet.len() {
                0 => continue,
                n if n < self.header => {
                    return Err(IoError::ShortPacket {
                        length: n,
                        header: self.header,
                    })
                }
                n if n == self.header => continue,
                _ => return Ok(packet[self.header..].to_vec()),
            }
        }
    }

    fn now(&self) -> Millis {
        self.inner.now()
    }

    fn apply(&mut self, control: Control) -> Result<()> {
        self.inner.apply(control)
    }

    fn vendor_requests(&self, control: &Control) -> Result<Vec<VendorRequest>> {
        self.inner.vendor_requests(control)
    }

    fn vendor(&mut self, request: GatedVendorRequest) -> Result<Vec<u8>> {
        self.inner.vendor(request)
    }
}
