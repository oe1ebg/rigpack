## Why

A prepared read with an enter step sends the enter frame. When its answer is lost, short or broken, the radio may already be in its mode, but the machine reports "not entered", so the session core sends no leave frame. The radio stays in its mode.

## What changes

- A new machine mode, entering, from the batch with the enter frame until its answer arrives. An accepted answer sets entered. A Nak of the enter hook is the only clear refusal and sets not entered. Every other ending (timeout, short answer, checksum error, unexpected answer, disconnect, interrupt) leaves entering.
- When a session ends in entering and the core handed a frame of the machine to the link while the machine reported entering, the core sends the declared leave frame once by the existing leave path. The first error stays. An unsent or gate-refused enter frame gets no leave frame. Nothing is retried or reopened.
- R8.10 is modified. New requirement R10.23 in `transports-driver` (the owner numbered it; R10.20 to R10.22 belong to other changes). `docs/SAFETY.md` and `docs/PACKS.md` state the rule.
- The diagnostic read is not part of this change. No gate rule, allowlist or schema changes. No ADR.

## Impact

Safety path (R10, G3): the owner approved the specification on 2026-12-27.
