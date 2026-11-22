# 0012. Gate matcher model and image-level write policy

**Status:** accepted
**Date:** 2026-11-22

## Context

The gate (ADR 0006) is the one place where a frame becomes sendable. The kit enforces the invariants and each pack
supplies the rules (ADR 0003, ADR 0008). The two radio families the kit has to serve need frame shapes that a
list of literals and regular expressions cannot express safely. In rigpack's own generic words:

- (a) **Terminated text commands.** A frame is a line of text with a terminator. It has a keyed read form and a keyed
  set form. The values of a set form are bounded by dictionary rules (a menu, a range, a fixed set).
- (b) **Binary packets.** An outer envelope (header, length, checksum) wraps an inner message. The inner message
  carries a multi-byte command code, a constant selector field, fixed-width address and length fields in either byte
  order, and a mode or index field. For some control frames that mode or index field decides whether the frame is safe
  or unsafe.
- (c) **Reads by table-entry id.** Next to flat reads by address, a read can name a table entry by its id.
- (d) **Writes into a transformed stream.** The data addresses of a write point into a transformed (for example
  compressed) stream, not into the image. An earlier frame announces the transfer length and the image length.

The image side has a matching problem. Some parts of the image belong to the radio: identity header fields and some
table entries, scattered over the image. A write must keep them equal to the backup that was read first (R10).

The spec lists as a risk that the generalised gate is harder to audit than the seed gate. The mitigation is a small
gate, an image-level policy as a separate small module, and a Python reference twin with a differential corpus
(R9, Q1).

## Decision drivers

- Auditability: a reviewer must be able to say from the dictionary alone what a rule admits.
- 100% gate branch coverage (R16).
- Nothing at run time widens a gate (AGENTS.md, ADR 0003, ADR 0006).
- Deny wins.
- One definition per command (spec first): a pack states a rule once, and no code carries a second copy.
- A reference twin that can be checked differentially (R9, Q1).

## Considered options

1. **A closed set of kit match kinds only.** Easiest to audit and to twin. Cannot express the keyed set-value rules
   of the text family without growing the kit by one kind per rule shape, so the kit would slowly collect pack
   knowledge.
2. **Kit kinds plus pack matchers that may admit frames by themselves.** Most flexible. A pack function can admit a
   frame that no kit kind admits, so the audit has to read pack code, and the twin cannot check it.
3. **Kit kinds plus pack refinements that can only narrow an entry the kit already matched.** A refinement is a
   named predicate in compiled-in pack code. It is ANDed with the entry's kit-kind matcher. The audit reads the
   dictionary for what can be admitted at most, and the twin is an upper bound.

## Decision

Option 3.

### Where rules live

Rules live only in the pack's embedded protocol dictionary (schema of R3): `read_allowlist`, `write_set`, `deny` and
`opt_ins`. Each entry has a stable id. No API accepts rules, matchers or refinements at run time (ADR 0003).

### Kit match kinds

- `literal`: bytes or text, whole-frame equality.
- `regex`: the portable subset, matched over the whole frame read as Latin-1 with dot-all.
- `structured`: names a frame layout from the pack spec and gives a list of field predicates over the named fields of
  that layout, possibly inside a nested envelope. The predicates are:
  - equals,
  - one-of,
  - inclusive integer range,
  - address range: for an address field together with its length field, start >= lo and start + length <= hi,
  - length bounds on the whole frame and on a payload,
  - payload matches a nested matcher (for an inner message).

A `structured` matcher reads fields only through the pack's declared layout. It checks the framing first (lengths,
and checksums when the layout declares them) and then the fields. A frame that does not parse against the named
layout, including its framing checks, does not match.

This covers the frame shapes of the Context:

- (b) a mode or selector field check on a control frame is an equals or one-of predicate on a field of the inner
  message, reached through a nested payload match;
- (c) an id-addressed read is a layout whose id field carries an equals, one-of or range predicate;
- (d) addresses in a transformed stream are an address range predicate. The bound comes from the session (see
  "Run-time narrowing"), for example the announced transfer length.
- (a) keyed text commands are a text layout with a key field and a value field.

### Pack refinements

A pack may register a named refinement predicate (Rust code, compiled in). It is used, for example, for keyed
set-value rules that are driven by a menu. An entry that names a refinement admits a frame only when its kit-kind
matcher matches AND the refinement accepts. Refinements are not allowed in deny entries. So a refinement can only
narrow admission and can never admit a frame that the kit-kind part refuses.

### Run-time narrowing

Run-time inputs may only narrow a gate, never widen it. Two examples: a target identity, and a session bound such as
the announced transfer length. No API accepts rules or matchers at run time.

### Paths, opt-ins and deny

- The read path admits the enabled `read_allowlist` entries. The write path admits the enabled `write_set` entries
  plus the read path (write path = write_set + read path).
- An entry may require an opt-in. An opt-in is declared with an id, a description and the paths it may open on. An
  opt-in limited to the read path never opens on the write path. This is the generic form of the seed gate's
  never-on-write opt-in.
- Enabling an undeclared opt-in is an error, not a silent no-op.
- Deny wins: a frame that matches any deny entry is refused, unless every admitting entry is named in that deny
  entry's `except` list. This is the seed gate's semantics.

### Gated frame

The gate's only way out is a gated-frame value type. Its constructor is private to the gate module. It holds the
bytes, the path and the id of the admitting entry. It is consumed when sent, so a retry means a new check. The bytes
are read-only after the gate creates the value. Transport send operations (ADR 0013) take only this type.

### Image-level write policy

The image-level write policy is a separate, small module of rigpack-proto (planned at
`crates/rigpack-proto/src/write_policy`, a safety path). Its inputs are the backup image read from the radio, the new
image and the pack's policy. The policy is declared in the pack spec and has three kinds of parts:

- **Writable ranges** may change.
- **Preserved parts** must equal the backup: identity header fields and radio-owned data. A preserved part is either
  a static range, or a reference that the pack resolves from the backup image through its document regions (for
  example table entries chosen by id).
- **Everything else** is refused if it changes.

A pack resolver may only add preserved parts or remove writable bytes, never the other way round.

The policy runs before a write machine is built. It returns either an approved-image value (private constructor; the
only input a write machine accepts) or a refusal that names the offset and region of the first offending byte.
Changes outside the writable ranges are refused before any frame is built.

Order: policy, then transformation (such as compression) on the approved image, then the gate on the frames of the
transformed stream, with the session narrowed to the announced length.

### Mapping of the seed gate

The seed gate is the one at jayt commit ab883f2 (`crates/jayt-core/src/protocol/gate.rs` and `docs/SAFETY.md`, read
only, never modified). In generic words:

| Seed gate | New model |
|---|---|
| literal and hex-literal kinds | `literal` |
| regex kind | `regex`, same portable subset |
| keyed menu read and set kinds, and set-form patterns | `structured` over a text layout (key and value fields); menu-driven set-value rules become a pack refinement |
| binary host data frame match | `structured` |
| opt-ins, never-on-write | declared opt-ins with allowed paths |
| deny with `except` | kept, same semantics |
| path composition | kept (write path includes the read path) |
| target-identity parameter | kept, as run-time narrowing |
| result: admitting entry id or a refusal | kept |

Behaviour without a one-to-one mapping: the seed's hex-literal kind is a notation for bytes, so `literal` takes bytes
in the dictionary and the notation is not carried over. The seed's keyed kinds are matched by gate code that knows the
dictionary shape; here the shape is a text layout and the value rules are a refinement, so the shape part is
auditable from the dictionary and only the value rule sits in pack code. Both differences are handled in S2 when the
gate is ported, and the differential corpus has to show equal decisions for the ported entries.

### Reference twin and differential corpus

The twin is a repo-internal Python gate in `tools/` (a safety path, built in K2, not in this change). It is driven only
by a synthetic pack's protocol dictionary and carries no command string of its own. It implements the kit kinds
(`literal`, portable `regex`, `structured` with the same predicates and framing checks), deny with `except`, opt-ins
with allowed paths, and run-time narrowing. It does not implement pack refinements.

The corpus is generated by `tools/make_fixtures.py` with a fixed seed and is listed in `MANIFEST.json`. Its frame
classes are random frames, mutated frames, boundary cases (address range edges, length bounds), frames with a wrong
mode or selector field, and frames with broken framing, each under several gate configurations. The properties:

- Without refinements, Rust and Python make the same decision and name the same admitting entry or deny entry for
  every frame and configuration.
- With refinements, every frame Rust admits is also admitted by the twin, with the same entry id (Rust admits are a
  subset of twin admits).

The refinements get their own unit tests in the pack, with 100% branch coverage.

## Consequences

- Good: the dictionary shows the upper bound of what a gate admits. A refinement cannot widen anything. The twin can
  check every kit kind exactly.
- Good: the image-level policy is small, separate and testable on its own. It is the mitigation named in the Risks
  row, and it sits in front of the driver rules of R10: backup before write, refusal on a model, image-size or
  firmware mismatch, and read-back after the write.
- Good: the change keeps the seed gate's semantics. A change to them needs the owner's approval (SPEC Build handoff).
- Bad: refinements stay outside the exact differential check. Only the subset property and the pack's own tests cover
  them.
- Bad: run-time narrowing is new compared with the seed gate's single target parameter. Confirmed by the owner
  with this ADR (2026-11-22).
- Follow-ups: schema additions for `structured` and the policy parts (R3, K2); the gate, the policy module and the
  twin in K2.
