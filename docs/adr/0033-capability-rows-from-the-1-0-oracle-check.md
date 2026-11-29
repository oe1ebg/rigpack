# 0033. Capability rows from the 1.0 oracle check

**Status:** accepted (owner, 2026-11-29)
**Date:** 2026-11-28

## Context

The 1.0 check of the capability matrix against the owner's two private reference sets found every row of ADR 0032
covered. It also found mechanisms that the matrix covers only in part or not at all. The counts, with no source named:

| Check | Mechanisms | Covered | Partly covered | Missing | Not needed |
|---|---|---|---|---|---|
| A | 80 | 73 | 5 | 0 | 2 |
| B | 91 | 61 | 23 | 3 | 4 |

The mechanisms that are covered only in part or not at all are written down in generic words as 24 new rows in
`docs/CAPABILITIES.md`: F30 to F38 on the file and codec side and P38 to P52 on the protocol and IO side, all planned
for milestone 1.0. Six of them are marked (safety): P39, P43, P44, P45, P48 and P49. The wording of P5 is also made
exact: when the enter answer asks for a password and the pack declares no password mode, the session refuses without
a retry and then cleans up. P5 stays covered.

This ADR orders the new rows, groups them into work packages that each fit one factory run, marks the packages that
touch a safety path, names the changes that need the owner's approval, and sets the test plan and the done
criterion. It changes no code, no schema and no safety path. It adds rows to the matrix and no covered row changes
its status.

## Decision drivers

- Every row must be covered before 1.0, with tests in both tiers (SPEC R16, R19).
- A factory run must stay small: at most about 40 affected paths and one safety theme.
- Prerequisites come first, and safety packages come after the packages they depend on.
- Five changes alter a `docs/SAFETY.md` invariant or the gate semantics. They need the owner's approval and must not
  be hidden inside a larger package.
- rigpack holds no radio facts: every row is proven on `toyclone`, `toypacket` or the fake USB backend.
- No floor in `tools/coverage_floors.json` may be lowered.

## Considered options

1. One package per row (24 packages). Smallest diffs, but several rows share one code path (for example F30 and F36
   in the field and checksum declarations), so each package would re-open the same files and repeat the review.
2. Packages grouped by theme and by code path (20 packages). Rows that change the same files are reviewed once, a
   package carries one safety theme, and the five approvals each land in their own package.
3. One package per layer (codec, proto, io). Packages would be far over 40 paths and would mix safety themes, so
   the owner could not approve one invariant change on its own.

## Decision

Option 2, because it keeps each package inside one factory run and one safety theme, and keeps every approval
visible in exactly one package.

### Rows

Schema bumps are minor and are fixed by the package that makes the change. Dependencies: none for every row. Test
vehicles use made-up facts only. Safety path: the gate, write_policy, the rigpack-io driver, or the Python gate twin
`tools/protocol_gate.py`. "Approval" means a change to a `docs/SAFETY.md` invariant or to the gate semantics; the
letter refers to the section "Owner approvals".

| Row | Layer and crates | Safety path touched | Approval | Synthetic pack and toy proof | Schema files (minor bump) | Dependency | Package |
|---|---|---|---|---|---|---|---|
| F30 | codec: rigpack-spec, rigpack-codec, toypacket, toyclone | no | no | toypacket 8-bit header sum, toyclone CRC-32 banner | fields schema (checksum kinds) | none | WP1 |
| F31 | codec, edit API: rigpack-spec, rigpack-codec, toyclone | no | no | toyclone per-slot notes table, edit and rebuild | fields schema (container table) | none | WP3 |
| F32 | codec: rigpack-spec, rigpack-codec, toyclone | no | no | toyclone copy regions with authority and transform | fields schema (copy authority) | none | WP2 |
| F33 | codec, bindings, UI: rigpack-spec, rigpack-codec, rigpack-py, rigpack-wasm, rigpack-ui, toypacket | no | no | toypacket dependent field, edit and form case | fields schema (dependency rule) | none | WP4 |
| F34 | codec, edit API: rigpack-spec, rigpack-codec, toypacket | no | no | toypacket reference by name, export and import | fields schema (reference by name) | none | WP3 |
| F35 | codec: rigpack-spec, rigpack-codec, toyclone | no | no | toyclone ring with a self-index | fields schema (ring, self-index) | none | WP2 |
| F36 | codec: rigpack-spec, rigpack-codec, toyclone | no | no | toyclone half step and zero-special scale | fields schema (scale forms) | none | WP1 |
| F37 | codec: rigpack-spec, rigpack-codec, toypacket | no | no | toypacket masked field with an injected seed | fields schema (masking) | none | WP5 |
| F38 | codec, bindings: rigpack-spec, rigpack-codec, toyclone, toypacket | no | no | toyclone and toypacket generated schema, valid and invalid export | new document-schema output | none | WP6 |
| P38 | proto: rigpack-proto framer (WP7); gate and twin (WP13) | gate part only: gate, `tools/protocol_gate.py` | yes: approval (a), gate part only | toypacket padded framer; gate corpus case | protocol schema (padding declaration) | none | WP7 (sans-IO part), WP13 (gate part); split row |
| P39 | io: rigpack-io driver; toypacket fake radio | yes: driver | yes: approval (b) | toypacket fake radio with a failure, an interrupt and a disconnect in each session kind | protocol schema only if a field is missing | none | WP14 |
| P40 | proto, io: rigpack-proto, rigpack-io; toypacket fake radio | yes: driver | no | toypacket diagnostic region read | protocol schema (diagnostic read) | none | WP10 |
| P41 | proto, io: rigpack-proto, rigpack-io; toyclone fake radio | yes: driver | no | toyclone read sized by a delayed prepare answer | protocol schema (size source) | none | WP10 |
| P42 | proto, io: rigpack-proto, rigpack-io; toypacket fake radio | yes: driver | no | toypacket file-management fake radio, export and refused delete | protocol schema (file-management session) | none | WP11 |
| P43 | proto, io: rigpack-proto, rigpack-io; toyclone fake radio | yes: write_policy, driver | yes: approval (c) | toyclone verified and unverified models | protocol schema (model status, flag) | none | WP15 |
| P44 | proto, io: rigpack-proto, rigpack-io; toyclone fake radio | yes: write_policy, driver | yes: approval (d) | toyclone preserved ranges, bit merge, clone set | protocol schema (preserved sets, merges) | none | WP17 |
| P45 | proto, io: rigpack-proto, rigpack-io; toyclone fake radio | yes: driver | yes: approval (e) | toyclone model strings with allowed pairs and a conversion | protocol schema (compatibility rules) | none | WP16 |
| P46 | proto, io: rigpack-proto, rigpack-io; toypacket fake radio | yes: driver | no | toypacket record read by id and sub-selector | protocol schema (record read) | none | WP10 |
| P47 | proto, io, cli: rigpack-proto, rigpack-io, rigpack-cli; toypacket fake radio | no | no | toypacket device-info list with a private entry | protocol schema (device-info list) | none | WP12 |
| P48 | io: rigpack-io driver; toyclone fake radio | yes: driver | no | toyclone secret differing from the radio, refused then opted in | protocol schema only if a field is missing | none | WP18 |
| P49 | io: rigpack-io driver; toyclone fake radio | yes: driver | no | toyclone stored payload equal to the sent bytes, not overwritten | none | none | WP19 |
| P50 | io, tools: rigpack-io, tools; conformance/ | no | no | toyclone transcript export and import, a log cut off mid-session | none | none | WP8 |
| P51 | io: rigpack-io usb/; fake USB backend | no (usb/ is outside the safety paths) | no | fake USB backend with a composite device and an unknown layout | none | none | WP9 |
| P52 | proto, io: rigpack-proto, rigpack-io; toypacket fake radio | yes: driver | no | toypacket write with an operator-supplied value | protocol schema (operator value) | none | WP20 (conditional) |

P5: the new wording says that a password request without a declared password mode is refused without a retry and
then cleaned up. WP14 proves this on a toypacket fake radio that asks for a password with no declared password mode,
unless an existing test already covers the no-retry refusal; then WP14 names that test in the P5 Test cell.

### Rows already partly covered

The check marked these mechanisms as partly covered. Each is widened by the row named here, not rewritten:
F24 by F30, F10 by F32, F13 by F34, F7 by F36, F22 by P43, P19 by P44, P12 and P37 by P50, P13 and P35 by P51.

### Work packages

Order. Each package has at most about 40 affected paths and one safety theme. Codec and sans-IO packages come
before the driver packages, and the safety packages come after their prerequisites.

| WP | Rows | Theme | Safety-path package | Prerequisites |
|---|---|---|---|---|
| WP1 | F30, F36 | checksum kinds and scale forms in the codec | no | none |
| WP2 | F32, F35 | copy authority and link rings | no | none |
| WP3 | F31, F34 | file-only attribute table and references by name | no | none |
| WP4 | F33 | field dependency rules in codec, bindings and UI | no | WP3 |
| WP5 | F37 | keyed masking with injectable randomness | no | none |
| WP6 | F38 | generated document schema and validation | no | WP1, WP2, WP3, WP4, WP5 |
| WP7 | P38 (sans-IO part) | padded frames in the framer | no | none |
| WP8 | P50 | capture export and import, crash-safe wire log | no | none |
| WP9 | P51 | USB interface and endpoint table | no | none |
| WP10 | P40, P41, P46 | read-side machines and driver steps | yes (driver) | WP7 |
| WP11 | P42 | read-only file-management session | yes (driver) | WP10 |
| WP12 | P47 | device info and redaction | no | WP10 |
| WP13 | P38 (gate part), approval (a) | padded request form in the gate and twin | yes | WP7 |
| WP14 | P39, the P5 proof, approval (b) | leave mode on any failure | yes | WP10, WP11 |
| WP15 | P43, approval (c) | model verification status | yes | WP14 |
| WP16 | P45, approval (e) | model compatibility rules | yes | WP15 |
| WP17 | P44, approval (d) | preserved parts taken from the radio | yes | WP15 |
| WP18 | P48 | secret guard | yes (driver) | WP17 |
| WP19 | P49 | keep the exact sent payload | yes (driver) | WP17 |
| WP20 | P52 | operator-supplied per-write values | yes (driver) | WP19; the owner's decision below |

Every new row is in exactly one package, except P38 (WP7 carries the sans-IO part, WP13 the gate part). The package
of P52 is conditional: it starts only after the owner decides that the mechanism belongs in the kit and not in a
product. If the owner decides it belongs in a product, the row is removed from the matrix by a later ADR.

### Owner approvals

These changes alter a `docs/SAFETY.md` invariant or the gate semantics. The owner approves each one on its own, when
its package starts, in addition to accepting this ADR.

- (a) WP13, P38 gate part: the gate and its Python twin `tools/protocol_gate.py` admit the padded request form.
- (b) WP14, P39: leave mode on any failure. The driver sends the declared leave frame after errors, interrupts and
  disconnects, also on read and verify sessions, and records whether the radio answered.
- (c) WP15, P43: a per-model verification status with an explicit flag for a write to an unverified model
  (invariant 6).
- (d) WP17, P44: preserved parts taken from the radio, with bit-level merges and per-write-kind sets (the image
  write policy).
- (e) WP16, P45: model compatibility rules whose outcome may be write as is or convert (invariant 6).

Each safety package waits for its approval. Nothing at run time widens a gate. Every rule is compile-time pack data.

These rows touch a safety path and need no approval, because they add refusals, storage or narrowing steps inside
the existing invariants:

- P40, P41, P46: new read machines use only frames on the pack's read allowlist.
- P42: the file-management session is read-only, and writes and deletes are refused.
- P48: the secret guard adds a refusal before a write.
- P49: storing the sent payload adds a file and admits no frame.
- P51: an unknown USB layout is refused before the first byte, which only narrows what can happen.
- P52: the value is filled into a frame that the gate already admits; the gate rule is unchanged.

### Tests

Both tiers in every package (SPEC R16). Unit tests sit next to the code. Integration tests are in
`tests/integration` and use `rigpack-conformance` (`files::run`, `replay`) over `toyclone` and `toypacket`, and the
fake radios and the fake USB backend in `conformance/` and `rigpack-io`. Fixtures are made only by
`tools/make_fixtures.py`. A package that touches the gate also extends the differential corpus in
`conformance/toyclone/gate/` and the twin.

| WP | Unit test | Integration conformance case |
|---|---|---|
| WP1 | 8-bit sum, CRC-32 with suffix, hex banner, half step and zero-special scale | `files::run` over the toypacket and toyclone container fixtures: parse, build, export, import byte-identical |
| WP2 | copy authority and transforms, ring and self-index regeneration | `files::run` on the toyclone copy and ring cases |
| WP3 | per-slot attribute table growth, reference by name refusals | `files::run` on the per-slot notes case and the toypacket name-reference export and import |
| WP4 | dependency rule evaluation and side effects | `files::run` edit cases, the UI form harness, binding edit tests |
| WP5 | masking with an injected seed, fresh seed per write | `files::run` over the masked toypacket fixture with a fixed seed |
| WP6 | schema generation, valid and invalid export | validation of the toyclone and toypacket exports against their generated schemas |
| WP7 | framer with padding, either checksum accepted | `replay` of a toypacket session with padded frames |
| WP8 | packet-capture writer and reader, crash-safe log | export, import and compare of a toyclone transcript, a log cut off mid-session |
| WP9 | table lookup, refusal of an unknown layout, other interfaces unclaimed | fake USB backend session with a composite device and with an unknown layout |
| WP10 | diagnostic read, size from the prepare answer, record read by id | toypacket diagnostic and record reads and a toyclone delayed prepare answer through the driver |
| WP11 | session steps, refusal of write and delete | toypacket file-management session, export and refused delete |
| WP12 | private entries left out unless requested | toypacket device-info output with and without the request, transcript check |
| WP13 | the padded request form in the gate, 100% line and region coverage | the gate corpus in `conformance/toyclone/gate/` and its twin extended with padded cases, plus a toypacket padded write |
| WP14 | leave frame after error, interrupt and disconnect, no-retry password refusal | toypacket fake radio with each failure in read, verify and write sessions, and a password request without a password mode |
| WP15 | status lookup, flag required for an unverified model | toyclone verified and unverified models, refused without and written with the flag |
| WP16 | model-string compare, allowed pairs, outcomes | toyclone refuse, write as is and convert cases |
| WP17 | marker choice, bit merge, per-write-kind set | toyclone write with preserved ranges, a bit merge and a clone set, read-back compare |
| WP18 | decoded secret against the privileged view | toyclone secret difference refused and opted in |
| WP19 | stored payload before the first frame, no overwrite | toyclone write, stored payload equals the sent bytes, second write keeps the first |
| WP20 | operator value filled into the frame | toypacket write with an operator-supplied value |

No floor in `tools/coverage_floors.json` is lowered: gate, write_policy and driver stay at 100% line coverage (gate
and write_policy also at 100% region coverage), the other measured crates at 90%.

### Done criterion

A row may be marked covered only when:

- its package is merged;
- its Test cell in `docs/CAPABILITIES.md` names its tests in both tiers;
- `tools/ci.sh --integration --coverage` passes at the floors;
- its approval, if it has one, and this ADR are accepted;
- `docs/SAFETY.md` describes each approved change (a) to (e);
- every oracle check passes, recorded only as pass/fail counts.

## Consequences

- Good: 20 packages of bounded size, one safety theme each, in an order that respects prerequisites.
- Good: the five owner approvals are named once and each lands in its own package.
- Good: no schema bump, dependency or floor change is decided here. Each package fixes its own minor bump.
- Bad: P38 is split across two packages, so it is covered only when both parts are merged.
- Bad: WP20 may never start, and P52 then stays planned until the owner decides.
- Follow-ups: the owner accepts this ADR. Each package updates its rows in `docs/CAPABILITIES.md` and
  `docs/SAFETY.md`.
