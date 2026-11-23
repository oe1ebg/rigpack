//! The serial rate search (SPEC G3, R10; schema 0.3.2): which of the pack's candidate rates the radio answers at.
//!
//! Before anything is opened, the pack must declare a `rate_search` and a serial `transport` (`pack`). Then, for each
//! candidate in the declared order, the search opens one line (an open error ends it with `io`), applies
//! `Control::Line` with the protocol's settings and the candidate rate, and runs the pack's probe machine on it up to
//! `attempts` times, sleeping `pause_ms` on the injected clock before each repeated probe. On a line behind a bridge
//! the line setting is carried out by vendor requests, each gated first with the read-path gate of the empty session
//! (ADR 0015); a refused request ends the search (`gate-refused`) before any of them is performed.
//!
//! Every probe batch goes through the read-path gate only, built with the empty session: no opt-in, no target, no
//! bounds (the radio's identity is not known before it answers). The search never builds a write-path gate and never
//! calls the write factory, and it needs no live flag. A refused batch sends nothing and ends the search
//! (`gate-refused`). A probe that ends with `Done` returns the rate; one that ends with `Failed` (timeout, unexpected
//! or short answer) counts as no answer. A disconnect ends the search under the read-path rules (session `probe`), a
//! probe `Configure` ends it before anything of its batch is performed (`probe-configure`). When every candidate is
//! used up, the search ends with `rate-not-found`. At most `rates.len()` lines are opened and at most
//! `rates.len() * attempts` probes are sent.

use rigpack_proto::{GatePath, ProtoError, TransportSettings};

use super::link::LinkOpener;
use super::{protocol_of, session, Clock, PackFns};
use crate::error::DriverError;
use crate::transport::Control;

/// The rate a probe answered at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateFound {
    /// The rate.
    pub rate: u32,
    /// Its place among the candidates (1 for the first).
    pub candidate: usize,
    /// The probe on its line that answered (1 for the first).
    pub attempt: u32,
}

/// The search over the lines of `opener`.
pub(crate) fn search(
    pack: &PackFns,
    opener: &mut dyn LinkOpener,
    clock: &mut dyn Clock,
) -> Result<RateFound, DriverError> {
    let (search, line) = protocol_of(pack.protocol)
        .and_then(|p| match (p.rate_search, p.transport) {
            (Some(search), Some(line)) => Ok((search, line)),
            _ => Err(ProtoError::Spec {
                step: "rate_search".to_string(),
                message: "a rate search needs the pack's rate_search and a serial transport"
                    .to_string(),
            }),
        })
        .map_err(DriverError::Pack)?;
    for (index, &rate) in search.rates.iter().enumerate() {
        let mut link = opener.open_link().map_err(DriverError::Io)?;
        let control = Control::Line(TransportSettings {
            rate,
            ..line.clone()
        });
        let gate = (pack.probe_gate)().map_err(DriverError::Pack)?;
        let gated = session::gate_control(&*link, &*gate, GatePath::Read, &control)?;
        session::apply_control(&mut *link, control, gated)?;
        for attempt in 1..=search.attempts {
            if attempt > 1 {
                clock.sleep(search.pause_ms);
            }
            if session::probe(pack, &mut *link, clock)?.is_ok() {
                return Ok(RateFound {
                    rate,
                    candidate: index + 1,
                    attempt,
                });
            }
        }
    }
    Err(DriverError::RateNotFound {
        rates: search.rates,
        attempts: search.attempts,
    })
}
