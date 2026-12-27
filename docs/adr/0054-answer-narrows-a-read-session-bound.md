# 0054. An accepted answer narrows a read-path session bound

**Status:** proposed
**Date:** 2026-12-27

## Context

The gate of a session holds session bounds, for example the image length that caps a block read. The pack's static
session fixes them before the run. ADR 0012 and ADR 0014 let one write-path frame narrow a bound at run time, through the
pack's `announced` hook. The read path has no such rule. A prepared read learns the image size from an answer (P41), but
its gate still caps block reads at the static size, so a block read past the size that the radio announced is admitted.

## Decision drivers

- A bound only narrows. An answer must never widen a gate.
- Only compiled pack code names a bound. No caller, binding or client may name a bound or a value.
- The rule must not change the write-path `announced` rule or any gate semantics.
- No schema change.

## Considered options

1. **Keep the static bound.** Rejected: a block read past the announced size is admitted.
2. **Name the bound in `protocol.json`.** Rejected for now: it needs a schema bump, and the write-path hook already names its bound in code.
3. **Name the bound in code and let the machine report it. Chosen.**

## Decision

Option 3.

- `Machine::take_answer_bound` returns `(bound, value)` for an answer that the machine accepted. The default reports nothing.
- `PreparedHooks::size_bound` (default none) names the bound that the prepare answer narrows. The prepared read reports
  its size under that name after it accepted the answer, and reports nothing for a refused answer or a size outside the limits.
- On a read path the session core rebuilds the gate of that session from the pack's static session with the bound at
  the smaller of the bound in force and the value. It keeps the target, the opt-ins, the subscriptions and the per-run
  secret marker. The new gate gates every later frame, the rest of the same batch included.
- A value above the bound in force changes nothing and the session goes on. A bound that the static session lacks is
  not added. A second value only narrows. The narrowing lasts for one read session.
- The write path is unchanged: only `announced` narrows a bound, and a larger or unknown value ends the session with `announced-bound`.

Owner decisions of 2026-12-27: the pack names the bound in code and not in `protocol.json`; a larger value changes
nothing and the gate refuses a read past the bound in force; the write-path rule stays.

## Consequences

- A prepared read of toyclone runs behind a gate that caps block reads at the announced size.
- Requirement R10.22 states the rule. `docs/SAFETY.md` describes it next to the write-path narrowing.
- This extends ADR 0012 and ADR 0014. It changes no invariant: a frame still reaches a transport only as a value that the gate created.
