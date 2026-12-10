//! The per-run secret and the one-exchange machine of an unlock or a re-lock (schema 0.3.33, capability P58, ADR 0040
//! WP-A2).
//!
//! * [`SecretValue`] holds the secret the caller supplied for one run. Its `Debug` output is a fixed placeholder; it has
//!   no `Display`, no serialisation and no conversion to text. The bytes are overwritten when it is dropped. The pack
//!   never receives it: the pack builds the unlock frame without the secret and the kit fills the declared field
//!   ([`crate::UnlockEntry::fill_secret`]).
//! * [`CredentialMachine`] runs exactly one exchange: it sends one frame, waits for the answer with the framing and
//!   timeout of the declared step, and lets the pack's compiled-in check decide. It never repeats the frame and never
//!   retries; a refused, missing, late or cut answer ends it with a failure. Unsolicited events are set aside by the
//!   machine core as for every machine.
//!
//! This module is sans-IO.

use crate::action::{Action, Millis, Outcome, Reason};
use crate::error::Result;
use crate::machine::{Core, Flow, Resolved};
use crate::plan::Protocol;

/// The secret of one run. The kit type that makes the gate marker: a gate built from a reference to it admits the
/// declared credential entries. It is never part of a report, an error, a finding, a backup, a stored plan or a gate.
pub struct SecretValue {
    bytes: Vec<u8>,
}

impl SecretValue {
    /// A secret from the text the caller supplied. The bytes are the UTF-8 form of the text.
    pub fn new(text: &str) -> SecretValue {
        SecretValue {
            bytes: text.as_bytes().to_vec(),
        }
    }

    /// The length in encoded bytes. It is never part of an error text.
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    /// Whether the secret is empty.
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// Whether every byte is ASCII.
    pub fn is_ascii(&self) -> bool {
        self.bytes.is_ascii()
    }

    /// Whether the bytes are valid UTF-8 (always true for a secret made from text).
    pub fn is_utf8(&self) -> bool {
        std::str::from_utf8(&self.bytes).is_ok()
    }

    /// The encoded bytes, for the kit's fill of the declared field only.
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

impl std::fmt::Debug for SecretValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretValue(<redacted>)")
    }
}

impl Drop for SecretValue {
    fn drop(&mut self) {
        for b in self.bytes.iter_mut() {
            wipe(b);
        }
    }
}

fn wipe(b: &mut u8) {
    *b = 0;
    std::hint::black_box(&*b);
}

/// The machine of one unlock or re-lock exchange.
pub struct CredentialMachine {
    core: Core,
    step: Resolved,
    frame: Option<Vec<u8>>,
    accepts: fn(&[u8]) -> bool,
    configure: bool,
}

impl CredentialMachine {
    /// A machine that sends `frame` (a complete frame, secret already filled) at `step` and accepts the answer when
    /// `accepts` says so. With `configure` it emits the protocol's `Configure` before the frame (the session's first
    /// machine does that, as the pack's own machines do).
    pub fn new(
        protocol: Protocol,
        step: &str,
        frame: Vec<u8>,
        accepts: fn(&[u8]) -> bool,
        configure: bool,
    ) -> Result<CredentialMachine> {
        let step = protocol.resolve(step)?;
        Ok(CredentialMachine {
            core: Core::new(protocol),
            step,
            frame: Some(frame),
            accepts,
            configure,
        })
    }
}

impl Flow for CredentialMachine {
    fn core(&mut self) -> &mut Core {
        &mut self.core
    }

    fn begin(&mut self, now: Millis, out: &mut Vec<Action>) {
        if self.configure {
            self.core.configure(out);
        }
        match self.frame.take() {
            Some(frame) => self.core.send(out, now, &self.step, frame, (None, None)),
            None => self.core.fail(out, Reason::UnexpectedAnswer),
        }
    }

    fn answer(&mut self, frame: Vec<u8>, _now: Millis, out: &mut Vec<Action>) {
        if (self.accepts)(&frame) {
            self.core.finish(out, Outcome::Completed);
        } else {
            self.core.fail(out, Reason::Nak);
        }
    }
}
