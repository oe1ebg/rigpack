## Why

The machine of `toypacket` answers the last block with one batch: the last progress, then its own leave frame. Its mode is already leaving at that point. An interrupt taken at that progress ends the session and drops the rest of the batch. The core reads the mode as leaving and sends no leave frame. The radio stays in its mode and the error carries no leave outcome.

## What changes

- The core treats a machine whose mode is leaving or left as left only when it handed the machine's own leave frame to the link.
- When a session ends while that frame is still unsent (in the gated batch, or in a batch held back for a re-lock), the core sends the declared leave frame once by the existing leave path: same gate, same timeout, same outcome in the error. The re-lock goes first, once. No cancel or re-lock frame goes out twice.
- New requirement R10.19 in `transports-driver`. `docs/SAFETY.md`, the module doc of the exchange and the doc comment of `Mode` state the rule.
- No gate rule, allowlist, schema or pack changes. No ADR: this restores the documented invariant.

## Impact

Safety path (R10, G3): the owner approved this change on 2026-12-27. R10.17 and R10.18 belong to the change for issue 483.
