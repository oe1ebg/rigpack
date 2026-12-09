# 0040. Secret unlock, registration, event subscription and firmware patch

**Status:** accepted (owner, 2026-12-09)
**Date:** 2026-12-09

## Context

The pre-1.0 schema review (SPEC.notes.md, 2026-12-08) left four gaps open that concern gated flows. All four need a
decision before 1.0, in or out:

- **c4**: a radio that is locked by a secret (a password or key the user holds) refuses every read and write until the
  caller sends an unlock frame, and the secret is text the caller supplies.
- **c7**: a registration flow that changes the radio's registration state, partly through a product-side service.
- **c9**: gated event subscription: the radio sends status events only after the host subscribes, and the events carry
  packed status bits.
- **c11**: firmware patching or firmware update through the programming link.

Today the gate admits a frame through the read allowlist, the write set and the device-info entries (ADR 0026, ADR 0033).
There is no entry that carries a secret, and an `operator_value` (ADR 0033) holds only numbers, choices and short names.
ADR 0037 added unsolicited events, which a pack declares in the `events` definition of the protocol schema. They are
information only.

## Decision drivers

- A frame reaches a transport only as a value that the gate created (SPEC G3). The default refuses.
- A secret is the most sensitive value the kit handles. It must not leave one run.
- A flow that changes state outside the image has no read-back, so the driver cannot verify it (SPEC G4).
- SPEC lists "No firmware update" as a non-goal.
- Later additions must be additive, so a pack that does not use them is unchanged.

## Considered options

1. Put all four gaps in 1.0.
2. Decide each gap on its own merit: c4 and c9 in, c7 out of 1.0, c11 out for good.
3. Put all four out of 1.0 and document them as limits.
4. For c4 only: store the secret in the pack or in a configuration; or take it as a per-run option.

## Decision

Option 2. For c4 the secret is a per-run option.

### c4: secret unlock

- **1.0 scope:** in.
- **Schema:** the existing `operator_value` definition gains a type for secret text, with a length range and a declared
  encoding. A new definition (marked new) describes the unlock step and the optional re-lock leave step, with a frame for
  each. Both the read path and the write path may declare an unlock step.
- **Gate admission:** the unlock and re-lock frames form one new gate frame class, credential frames. Only entries that the
  pack declares for that class admit them, and only in a run whose caller supplied the secret explicitly. Without the
  secret the default refuses every credential frame. No credential entry admits any other frame. The new class changes the
  gate semantics, so it gets the owner's separate approval when its work package starts.
- **Hard invariants:**
  - The secret is never written to a log, wire log, capture export, report, error, finding, backup or stored plan.
  - It is never remembered across runs and comes only from one run's explicit option.
  - It never enters a rule, an allowlist, a write set or the image policy.
  - When the radio refuses an unlock frame, the kit does not retry and the run ends.
  - Setting or changing the radio's secret is out of scope. The kit only unlocks and re-locks. A frame that sets or changes
    a secret stays outside every rule, so the default refuses it.
- **Shells:** the CLI, Python and wasm/JS take the secret as an explicit per-run option. The MCP shell takes no secret in
  1.0, so an MCP client cannot run the unlock step. A pack with a required unlock step is refused there before any frame is
  sent.
- **Work packages:** WP-A1 to WP-A4 below.

### c7: registration flow

- **1.0 scope:** out. Reason: the flow changes state outside the image, relies on a product-side service, and has no
  read-back.
- **Schema:** none. No registration step, definition or frame class is added.
- **Gate admission:** read-only queries of a device identity or a registration state may stay ordinary `read_allowlist`
  entries or `device_info` entries, so they need no new frame class. Every frame that changes the radio's registration
  state stays outside every allow rule, so the default refuses it.
- **Hard invariants:** a state-changing registration frame is refused by default.
- **Work packages:** none. A later ADR may add such a flow after 1.0 as an additive change.

### c9: event subscription

- **1.0 scope:** in.
- **Schema:** the existing `events` definition gains an optional body layout: a record of the field dictionary whose bit
  and flag fields decode packed status bits in a declared bit order. A new definition, `subscriptions` (marked new), gives
  per event id a subscribe frame and a cancel frame.
- **Gate admission:** subscribe and cancel frames are read-path entries behind a declared read-only opt-in. Without the
  opt-in the gate refuses them. No new frame class is needed. The machine sends subscribe after open and cancel before
  leave.
- **Hard invariants:** every subscription is cancelled before leave, also after a failure. Decoded events stay
  information only, as in ADR 0037: no gate, verdict, write precondition, read-back or exit code reads them. A machine may
  use a decoded field only to skip a step, never to send a frame the gate would otherwise refuse.
- **Work packages:** WP-E1 to WP-E3 below.

### c11: firmware patch and firmware update

- **1.0 scope:** unsupported for good, not only out of 1.0. This follows the SPEC non-goal "No firmware update".
- **Schema:** none. The kit gets no schema definition, no frame class, no flow, no shell option and no file-format writer
  for firmware images or binary patches.
- **Gate admission:** nothing admits such a frame. The default refuses it. The ADR recommends that products list the
  update commands they know in their deny list.
- **Hard invariants:** a device identity of a maintenance or update mode stays recognised and refused.
- **Work packages:** none. Lifting this decision needs a change to SPEC.md and a new ADR, both accepted by the owner.

### Work packages

Schema version numbers are not assigned here. The implementation issues reserve them (see the notes on parallel schema
changes). Capability rows start at the next free P number of `docs/CAPABILITIES.md` (P57 at the base of this ADR). Each
row has a toypacket test with made-up facts. There is no row for c7 or c11.

| Id | Scope | Safety paths touched | Approval |
|---|---|---|---|
| WP-A1 | c4: the `operator_value` secret type, the unlock definition, loader checks, row P57 | none (schema and loader only) | none beyond this ADR |
| WP-A2 | c4: the credential frame class in the gate and the unlock and re-lock driver steps, row P58 | gate, driver and machine core | owner approves the gate-semantics change when the package starts |
| WP-A3 | c4: redaction of the secret across logs, wire logs, capture exports, reports, errors, backups and plans, row P59 | write path and report paths | owner approves when the package starts |
| WP-A4 | c4: the per-run secret option in the CLI, Python and wasm/JS; the MCP refusal, row P60 | MCP gating | owner approves when the package starts |
| WP-E1 | c9: the `events` body layout and the `subscriptions` definition, loader checks, row P61 | none (schema and loader only) | none beyond this ADR |
| WP-E2 | c9: the machine core sends subscribe after open and cancel before leave, with the read-only opt-in, row P62 | gate admission and machine core | owner approves when the package starts |
| WP-E3 | c9: decoded events in reports, information only, row P63 | none | none beyond this ADR |

## Consequences

- A locked radio can be read and written in 1.0 without the kit ever holding a secret beyond one run. The cost is a new
  gate class that needs separate approval, and no unlock through MCP.
- Setting a radio's secret stays with the vendor's own tool.
- Registration state changes stay with the product-side service. A pack author can still query identity and state.
- Event subscription is available for packs whose radio needs it. Events remain information only.
- Firmware update is refused for good. A product that wants it needs a SPEC change and a new ADR.
- The plan adds seven work packages and seven capability rows, with three packages in safety paths.
