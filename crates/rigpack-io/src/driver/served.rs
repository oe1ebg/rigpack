//! The driver's check of a request-driven write (schema 0.3.15, capability P26, ADR 0026 option 2): it comes before
//! the gate and only adds a refusal.
//!
//! In the write session of an identity whose pack declares a request-driven write ([`super::PackFns::request_write`]),
//! every frame on its way to the write-path gate is one of two kinds:
//!
//! * a data frame the machine served ([`rigpack_proto::Action::Serve`]). The check finds the radio's request in the
//!   bytes the session itself received, decodes it and the data frame by the pack's compile-time declaration, and
//!   requires the frame's address and count to equal the request's and its payload to equal the approved image at
//!   that address and count. Only then does it create a [`CheckedFrame`], the one gate input of a served frame;
//! * a control frame of the declared write (enter, ident, the backup read, leave): a plain `Send` that the read path of
//!   the same pack admits. A plain `Send` that the read path does not admit could change the radio, so it is refused,
//!   whether or not it decodes as the declared data frame.
//!
//! Every refusal is `served-bytes-differ` with the offset and the region; the frame and every later one are never sent.
//! A checked frame still goes through the unchanged write-path gate, which may refuse it (`gate-refused`). A served
//! frame in any other session is refused the same way: no other session has an approved image to check it against.

use rigpack_proto::{Action, GatePath, Identity, RequestWrite, Served};
use rigpack_spec::Region;

use super::exchange::GateFn;
use super::PackFns;
use crate::error::DriverError;

/// A data frame of a request-driven write that the driver's check compared with the approved image. Only
/// [`ServedCheck::check`] creates one; it is not `Clone`, and [`CheckedFrame::into_gate_input`] is the only way on: to
/// the write-path gate.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct CheckedFrame(Vec<u8>);

impl CheckedFrame {
    /// The frame as the input of the write-path gate.
    pub(crate) fn into_gate_input(self) -> Action {
        Action::Send(self.0)
    }
}

/// Whether a session checks served frames: off, or a write session with the approved image it may serve from (none
/// for a write-path session of [`super::run_session`], which has no approved image: every served frame is refused).
pub(crate) enum Serving {
    Off,
    Write(Option<Vec<u8>>),
}

/// The check of one request-driven write session.
pub(crate) struct ServedCheck {
    decl: RequestWrite,
    approved: Option<Vec<u8>>,
    regions: &'static [Region],
    /// The read-path gate of the identity: a plain frame it admits is a control frame of the write.
    control: GateFn,
    /// What the session received since the last request a served frame answered.
    heard: Vec<u8>,
}

/// The `served-bytes-differ` error at `offset`, in the region of `regions` that holds it (`image` when none does).
pub(crate) fn differ(regions: &[Region], offset: usize, detail: String) -> DriverError {
    DriverError::ServedBytesDiffer {
        offset,
        region: regions
            .iter()
            .find(|r| (r.offset..r.offset + r.size).contains(&offset))
            .map_or_else(|| "image".to_string(), |r| r.key.clone()),
        detail,
    }
}

/// A served frame in a session that is no request-driven write.
pub(crate) fn outside() -> DriverError {
    differ(
        &[],
        0,
        "a served frame outside a request-driven write session".to_string(),
    )
}

impl ServedCheck {
    /// The check of a session of `identity`: none when serving is off or the pack declares no request-driven write
    /// for the identity.
    pub(crate) fn of(
        pack: &PackFns,
        identity: &Identity,
        serving: Serving,
    ) -> Result<Option<ServedCheck>, DriverError> {
        let (Serving::Write(approved), Some(decl)) = (serving, (pack.request_write)(identity))
        else {
            return Ok(None);
        };
        let control = (pack.gate)(GatePath::Read, identity, &[]).map_err(DriverError::Pack)?;
        Ok(Some(ServedCheck {
            decl,
            approved,
            regions: (pack.regions)(identity),
            control,
            heard: Vec::new(),
        }))
    }

    /// Bytes the session received and handed to the machine.
    pub(crate) fn hear(&mut self, bytes: &[u8]) {
        self.heard.extend_from_slice(bytes);
    }

    fn differ(&self, offset: usize, detail: String) -> DriverError {
        differ(self.regions, offset, detail)
    }

    /// A plain frame of the session: a control frame (one the read path admits) passes on to the write-path gate;
    /// any other is refused before the gate.
    pub(crate) fn plain(&self, frame: &[u8]) -> Result<(), DriverError> {
        if self
            .control
            .actions(vec![Action::Send(frame.to_vec())])
            .is_ok()
        {
            return Ok(());
        }
        let offset = self
            .decl
            .decode_data(frame)
            .map_or(0, |d| d.address as usize);
        Err(self.differ(
            offset,
            "a plain frame that is no control frame of the request-driven write".to_string(),
        ))
    }

    /// The radio's request a served frame answers: found in what the session received (and what came before it
    /// dropped), and decoded by the declaration.
    fn request(&mut self, request: &[u8]) -> Result<(usize, usize), DriverError> {
        let found = (!request.is_empty())
            .then(|| self.heard.windows(request.len()).position(|w| w == request))
            .flatten();
        let Some(at) = found else {
            return Err(self.differ(
                0,
                "the request the frame answers was not received in this session".to_string(),
            ));
        };
        self.heard.drain(..at + request.len());
        match self.decl.decode_request(request) {
            Some(r) => Ok((r.address as usize, r.count as usize)),
            None => Err(self.differ(0, "the request does not decode".to_string())),
        }
    }

    /// Check a served frame: the request it answers was received and lies inside the approved image, the frame
    /// decodes as the declared data frame, and its address, count and payload are the request's slice of the image.
    pub(crate) fn check(&mut self, served: Served) -> Result<CheckedFrame, DriverError> {
        let (address, count) = self.request(&served.request)?;
        let Some(approved) = self.approved.as_deref() else {
            return Err(self.differ(
                address,
                "the session has no approved image to serve from".to_string(),
            ));
        };
        let end = address.saturating_add(count);
        if count == 0 || end > approved.len() {
            let offset = match (count, address >= approved.len()) {
                (0, _) | (_, true) => address,
                _ => approved.len(),
            };
            let len = approved.len();
            return Err(self.differ(
                offset,
                format!(
                    "the request for {count} bytes at {address} is not inside the image of {len} bytes"
                ),
            ));
        }
        let expected = &approved[address..end];
        let Some(data) = self.decl.decode_data(&served.frame) else {
            return Err(self.differ(
                address,
                "the frame is no data frame of the declaration".to_string(),
            ));
        };
        if data.address as usize != address {
            return Err(self.differ(
                address,
                format!(
                    "the frame's address {} is not the request's {address}",
                    data.address
                ),
            ));
        }
        if data.count as usize != count {
            return Err(self.differ(
                address,
                format!(
                    "the frame's count {} is not the request's {count}",
                    data.count
                ),
            ));
        }
        if data.payload != expected {
            let first = data
                .payload
                .iter()
                .zip(expected)
                .position(|(a, b)| a != b)
                .unwrap_or(data.payload.len().min(count));
            return Err(self.differ(
                address + first,
                format!(
                    "the payload differs from the approved image ({} bytes served, {count} requested)",
                    data.payload.len()
                ),
            ));
        }
        Ok(CheckedFrame(served.frame))
    }
}
