# 0032. Capability rows for 1.0

**Status:** accepted (owner, 2026-11-27) for the plan; the safety changes (a) to (d) are approved separately when their packages start; approvals (b) and (c) were given on 2026-11-28; approval (a) given on 2026-11-28 in the form of ADR 0026 option 2 (driver check before the gate; gate and twin unchanged); approval (d) given on 2026-11-28
**Date:** 2026-11-27

## Context

`docs/CAPABILITIES.md` lists 23 rows as planned: F24 to F29 and P21 to P37. The matrix requires every row to be
covered before 1.0 (SPEC R19). The owner chose these rows as the next work on 2026-11-27.

This ADR orders them, groups them into work packages that each fit one factory run, marks the packages that touch
a safety path, names the changes that need the owner's approval, and sets the test plan and the done criterion.
It changes no code, no schema and no safety path. The state described below was checked against main at 2d07e8f.

## Decision drivers

- Every row must be covered before 1.0, with tests in both tiers (SPEC R16).
- A factory run must stay small: at most about 40 affected paths and one safety theme.
- Prerequisites come first, and safety packages come after the packages they depend on.
- Four changes alter a `docs/SAFETY.md` invariant or the gate semantics. They need the owner's approval and must
  not be hidden inside a larger package.
- rigpack holds no radio facts: every row is proven on `toyclone`, `toypacket` or the fake USB backend.
- No floor in `tools/coverage_floors.json` may be lowered.

## Considered options

1. One package per row (23 packages). Smallest diffs, but many rows share one code path (for example P21 and P22
   in the serial open, P23 and P24 in the driver timing). Each would re-open the same files, and the safety review
   would be repeated.
2. Packages grouped by theme and by code path (15 packages). Rows that change the same files are reviewed once, a
   package carries one safety theme, and the four approvals each land in their own package.
3. One package per layer (codec, proto, io). Packages would be far over 40 paths and would mix safety themes, so
   the owner could not approve one invariant change on its own.

## Decision

Option 2, because it keeps each package inside one factory run and one safety theme, and keeps every approval
visible in exactly one package.

### Rows

Schema bumps are minor and are fixed by the package that makes the change. Dependencies: none for every row.
Test vehicles use made-up facts only. Safety path: gate, write_policy, the rigpack-io driver, or
`tools/protocol_gate*.py`. "Invariant" means a change to a `docs/SAFETY.md` invariant or to the gate semantics.

| Row | Layer and crates | Safety path touched | Invariant | Synthetic pack and toy test | Schema files (minor bump) | Dependency | Package |
|---|---|---|---|---|---|---|---|
| F24 | codec: rigpack-spec, rigpack-codec, toypacket | no | no | toypacket: constant suffix inside the container sum | fields schema (checksum declaration) | none | WP1 |
| F25 | codec: rigpack-spec, rigpack-codec, toyclone; io: rigpack-io for backup acceptance | yes: driver (backup-acceptance part only) | no | toyclone: container state marker, backup refused in the new-file state | fields schema (state marker) | none | WP1 (codec part), WP15 (backup acceptance) |
| F26 | codec: rigpack-spec, rigpack-codec, toyclone | no | no | toyclone: conversion with a caller parameter | conversion schema (caller parameter) | none | WP2 |
| F27 | codec: rigpack-spec, rigpack-codec, toyclone | no | no | toyclone: container load length written by the build | fields schema (load-length field) | none | WP1 |
| F28 | codec: rigpack-spec, rigpack-codec, toyclone | no | no | toyclone: container save counter, accept or regenerate | fields schema (value policy) | none | WP1 |
| F29 | codec: rigpack-spec, rigpack-codec, toyclone | no | no | toyclone: record-order case, byte-identical build | fields schema (record order) | none | WP2 |
| P21 | io: rigpack-proto link settings, rigpack-io serial; toyclone fake radio | yes: driver | no | toyclone: open with flow control off, line settings | protocol schema only if a field is missing | none | WP6 |
| P22 | io: rigpack-io transport and driver; toyclone fake radio | yes: driver | no | toyclone: stray bytes before the ident | protocol schema (purge and settle declarations) | none | WP6 |
| P23 | proto, io: rigpack-proto, rigpack-io; toyclone fake radio | yes: driver | no | toyclone: first-answer wait, scaled timeout, pauses | protocol schema (timing declarations) | none | WP7 |
| P24 | proto, io: rigpack-proto, rigpack-io; toyclone fake radio | yes: driver | no | toyclone: lost block answer, repeated start frame | protocol schema (retry limits) | none | WP7 |
| P25 | proto, io: rigpack-proto, rigpack-io; toyclone fake radio | yes: driver | no | toyclone: radio-started clone read | protocol schema (radio-started read) | none | WP8 |
| P26 | proto, io: rigpack-proto, rigpack-io; toypacket fake radio, gate corpus | yes: gate, write_policy, driver, `tools/protocol_gate.py` | yes: approval (a) | toypacket: request-driven write | protocol schema (new match kind) | none | WP13 |
| P27 | proto: rigpack-proto framer; toypacket fake radio | no | no | toypacket: framer with padded answers | protocol schema (framer option) | none | WP3 |
| P28 | proto, io: rigpack-proto; driver part in rigpack-io; toypacket fake radio | yes: driver (growing-read part only) | no | toypacket: read sized by the first block header | protocol schema (read plan limits) | none | WP3 (sans-IO part), WP8 (driver part) |
| P29 | proto, io: rigpack-proto, rigpack-io; toyclone with two generations | yes: driver | no | toyclone: two protocol generations, minimum firmware | protocol schema (generation thresholds) | none | WP9 |
| P30 | proto, io: rigpack-proto, rigpack-io; toyclone fake radio, gate corpus | yes: driver, write_policy | yes: approval (d) | toyclone: live-set scenarios | protocol schema (live-set options) | none | WP14 |
| P31 | io: rigpack-io; toyclone fake radio | yes: driver | no | toyclone: restore scenario | protocol schema (restore order) | none | WP15 |
| P32 | io: rigpack-io; toyclone and toypacket fake radios | yes: driver | yes: approval (c) | toyclone, toypacket: masks, rewritten bytes | protocol schema and fields schema (masks, ranges) | none | WP11 |
| P33 | proto, io: rigpack-proto, rigpack-io; toypacket fake radio | yes: driver | yes: approval (c) | toypacket: write with a clock and host values | protocol schema (generated values) | none | WP12 |
| P34 | io: rigpack-io; toyclone fake radio | yes: driver | yes: approval (b) | toyclone: variant model | protocol schema (variant fields) | none | WP10 |
| P35 | io: rigpack-io usb/; fake USB backend | no (usb/ is outside the safety paths) | no | fake USB backend with a claimed interface | none | none | WP5 |
| P36 | io: rigpack-io usb/; fake USB backend | no (usb/ is outside the safety paths) | no | fake USB backend with a second IN endpoint | none | none | WP5 |
| P37 | io, tools: rigpack-io, tools; conformance/ | no (rigpack-io and tools, not a safety path) | no | made-up foreign capture of a toyclone session | new capture-import schema | none | WP4 |

### Rows already partly covered

Checked against main at 2d07e8f.

- F24: the toypacket container already has a u16 sum over its obfuscated body (`packs/toypacket/src/seal.rs`).
  Missing: a constant suffix inside the sum, and the declaration in the spec.
- P21: data bits, parity, stop bits and modem lines are set and tested in rigpack-io serial. `flow_control` is
  parsed into the link settings (rigpack-proto `link.rs`), but `SerialTransport::open` never sets it. Missing:
  applying flow control off at open, with tests in both tiers.
- P22: no purge or drain control exists in the transport `Control` enum. Missing: the control, its use after open,
  after a rate change and before commands, and the optional reset with a settle delay.
- P23: only the inter-frame spacing is tested. Missing: the first-answer wait, the per-frame timeout scaled to the
  rate, and the pauses before the closing command and between live sets.
- P24: the driver retries only the reconnect (`driver/flow.rs`, `reconnect`). Missing: the block-read retry after
  a drain, and the acceptance of a repeated start frame.
- P26: ADR 0026 is proposed with no code.
- P34: ADR 0027 is proposed with no code. The driver has only a hard model-mismatch refusal (`driver/rules.rs`).
- P37: `capture decode` reads only rigpack's own capture format. Missing: foreign import.

Not started: F25, F26, F27, F28, F29, P25, P27, P28, P29, P30, P31, P32, P33, P35, P36.

### Work packages

Order. Each package has at most about 40 affected paths and one safety theme. ADR 0026 and ADR 0027 are still
proposed and must be accepted before WP13 and WP10 start.

| WP | Rows | Theme | Safety-path package | Prerequisites |
|---|---|---|---|---|
| WP1 | F24, F27, F28, F25 (codec part) | container fields | no | none |
| WP2 | F29, F26 | record order and caller parameter | no | none |
| WP3 | P27, P28 (sans-IO part) | framer and growing read plan in rigpack-proto | no | none |
| WP4 | P37 | foreign capture import | no | none |
| WP5 | P35, P36 | USB refusal and observation, rigpack-io usb only | no | none |
| WP6 | P21, P22 | serial open and purge | yes (driver) | none |
| WP7 | P23, P24 | timing and retry | yes (driver) | WP6 |
| WP8 | P25, P28 (driver part) | radio-started and growing reads | yes (driver) | WP3, WP7 |
| WP9 | P29 | protocol generation and firmware selection | yes (driver) | WP7 |
| WP10 | P34 | soft model mismatch, approval (b) | yes | WP9; ADR 0027 accepted |
| WP11 | P32 | read-back refinements, approval (c) | yes | WP7 |
| WP12 | P33 | values generated at write time, approval (c) | yes | WP7, WP11 |
| WP13 | P26 | request-driven write, approval (a), gate and twin | yes | WP7, WP8; ADR 0026 accepted |
| WP14 | P30 | live-set semantics, approval (d) | yes | WP7 |
| WP15 | P31, F25 (backup acceptance) | restore run | yes | WP1, WP10, WP11, WP14 |

Every row is in exactly one package, except F25 (WP1 carries the codec part, WP15 the backup-acceptance part in the
driver) and P28 (WP3 carries the sans-IO part, WP8 the driver part).

### Owner approvals

These changes alter a `docs/SAFETY.md` invariant or the gate semantics. The owner approves each one by accepting
this ADR, together with ADR 0026 and ADR 0027 where they apply.

- (a) P26: the gate admits a write-path data frame only when its bytes equal the approved image at the requested
  address and count. This is a new match kind (ADR 0026). It changes the gate's write-path admission rule and is mirrored in the Python twin `tools/protocol_gate.py`.
- (b) P34: a soft refusal level for a model that differs only in declared variant fields, released only by an
  explicit operator confirmation. This changes driver rule 5 and invariant 6 (ADR 0027).
- (c) P32 and P33: the read-back compare (driver rule 10, invariant 7) tolerates declared bit masks, declared commit-rewritten
  ranges and values generated at write time. Each tolerance is counted and reported.
- (d) P30: after an error or interrupt, the driver sends write-path frames to restore temporarily changed items. A
  link-changing item goes last and gets no read-back. This changes driver rule 10 and invariant 7 (read back and
  compare).

Each safety package may not start before the owner has accepted this ADR. WP13 (P26) also needs ADR 0026 accepted,
and WP10 (P34) also needs ADR 0027 accepted.

P22, P23, P24, P25, P29, P31 and P35 need no approval, because they only add steps or refusals inside the
existing invariants:

- P22: a purge is an extra step before a frame, it admits no frame.
- P23: timing and pacing change when frames are sent, not which.
- P24: a retry sends only a frame the gate already admitted.
- P25: acknowledging a radio-started read stays on the read allowlist.
- P29: choosing a generation selects among rules the pack declared at compile time, and a refusal only narrows.
- P31: a restore run is the existing write path in a fixed order, each step gated.
- P35: a refusal to open a session only narrows what can happen.

Nothing at run time widens a gate.

### Tests

Both tiers in every package (SPEC R16). Unit tests sit next to the code. Integration tests are in
`tests/integration` and use `rigpack-conformance` (`files::run`, `replay`) over `toyclone` and `toypacket`, and the
fake radios and the fake USB backend in `conformance/` and `rigpack-io`. Fixtures are made only by
`tools/make_fixtures.py`. A package that touches the gate also extends the differential corpus in
`conformance/toyclone/gate/` and the twin.

| WP | Unit test | Integration conformance case |
|---|---|---|
| WP1 | checksum with suffix, load length, save counter policy, state marker in the codec | `files::run` over toypacket and toyclone container fixtures: parse, build, export, import byte-identical |
| WP2 | record order restore, caller parameter in the conversion | `files::run` on the toyclone record-order case and on the caller-parameter case |
| WP3 | framer with padded answers, plan growth and its limits | `replay` of a toypacket read sized by the first block header |
| WP4 | chunk reassembly, request and answer pairing, unexplained-frame list | `capture decode` style import of a made-up foreign capture, image rebuild and compare with the planned frames |
| WP5 | refusal on a claimed interface, second IN endpoint logging | fake USB backend session with a claimed interface and with a second IN endpoint |
| WP6 | flow control off at open, purge control | toyclone fake radio with stray bytes before the ident |
| WP7 | scaled timeout, pacing, retry limit | toyclone driver scenario with a lost block answer and a repeated start frame |
| WP8 | radio-started machine steps, growing read in the driver | toyclone radio-started read and toypacket growing read through the driver |
| WP9 | generation choice, minimum firmware refusal | toyclone with two protocol generations |
| WP10 | soft refusal level and confirmation | toyclone variant model, refused without and accepted with confirmation |
| WP11 | mask, rewritten-range tolerance and counts | toyclone and toypacket read-back scenarios with masks and rewritten bytes |
| WP12 | injectable randomness and clock, redaction | toypacket write with a clock and host values, replayed exactly |
| WP13 | the new match kind in the gate, 100% line and region coverage | the gate corpus in `conformance/toyclone/gate/` and its twin `tools/protocol_gate.py` extended with request-driven cases, plus a toypacket request-driven write |
| WP14 | refused item continues, stray answers skipped, link item last | toyclone live-set scenarios, including an interrupt |
| WP15 | restore order, backup acceptance by state marker | toyclone restore scenario |

The floors in `tools/coverage_floors.json` stay as they are: gate, write_policy and driver at 100% line coverage
(gate and write_policy also at 100% region coverage), the other measured crates at 90%. No floor is lowered.

### Done criterion

All 23 rows may be marked covered only when:

- every package is merged;
- each row's Test cell in `docs/CAPABILITIES.md` names its tests in both tiers;
- `tools/ci.sh --integration --coverage` passes at the floors;
- ADR 0026, ADR 0027 and this ADR are accepted;
- `docs/SAFETY.md` describes the approved changes (a) to (d);
- every oracle check passes, recorded only as pass/fail counts;
- the milestone cell of P37 is set to 1.0 by the package that covers it. The matrix lists K3 for P37 today, which
  does not match the 1.0 plan of this ADR. `docs/CAPABILITIES.md` is not edited by the run that adds this ADR.

## Consequences

- Good: 15 packages of bounded size, one safety theme each, in an order that respects prerequisites.
- Good: the four owner approvals are named once and each lands in its own package.
- Good: no schema bump, dependency or floor change is decided here. Each package fixes its own minor bump.
- Bad: F25 and P28 are split across two packages, so each row is covered only when both parts are merged.
- Bad: WP10 and WP13 wait for ADR 0027 and ADR 0026 to be accepted.
- Follow-ups: the owner accepts this ADR, ADR 0026 and ADR 0027. Each package updates its rows in
  `docs/CAPABILITIES.md` and `docs/SAFETY.md`. The package that covers P37 fixes its milestone cell.
