//! The sources of a live write (schema 0.3.14, P33): one [`Snapshot`] per run, taken before driver rule 7.
//!
//! Native shells take the random value from std's randomly seeded hasher (a nonce, not cryptographic) and the clock and
//! the local time from the system time, with the local time in UTC. The caller supplies the host name and the adapter
//! address as values only. No source reads the network, and no new dependency is used. A wasm shell builds its snapshot
//! from `crypto.getRandomValues` and `Date` itself (`rigpack-wasm`). Dry runs, replays and tests use
//! [`fixed`].

use rigpack_proto::{LocalTime, Snapshot};

/// The fixed sources of dry runs, replays and tests ([`Snapshot::fixed`]) with the caller's host values, if any left
/// at the defaults: the fixed host name and adapter address stay unless `host_name` or `adapter_address` replaces them.
pub fn fixed() -> Snapshot {
    Snapshot::fixed()
}

/// The UTC date and time of `secs` seconds since 1970-01-01.
pub fn utc_from_unix(secs: u64) -> LocalTime {
    let days = (secs / 86_400) as i64;
    let rest = secs % 86_400;
    // civil-from-days (proleptic Gregorian), days since 1970-01-01
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
    let year = (yoe + era * 400 + i64::from(month <= 2)) as u16;
    LocalTime {
        year,
        month,
        day,
        hour: (rest / 3_600) as u8,
        minute: (rest % 3_600 / 60) as u8,
        second: (rest % 60) as u8,
    }
}

/// The real sources of a native shell, taken now: a random nonce, the system clock, the local time in UTC, and the
/// caller's host name and adapter address (values only; `None` when the caller supplied none).
#[cfg(not(target_arch = "wasm32"))]
pub fn system(host_name: Option<Vec<u8>>, adapter_address: Option<Vec<u8>>) -> Snapshot {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    use std::time::{SystemTime, UNIX_EPOCH};

    let random = RandomState::new().build_hasher().finish();
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    Snapshot {
        random,
        clock_secs: secs,
        local: utc_from_unix(secs),
        host_name,
        adapter_address,
    }
}
