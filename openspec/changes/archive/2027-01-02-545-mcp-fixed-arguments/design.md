## Decision

The declaration is a provided method of `Extension` (next to `mcp_tier`), not a new member of `ArgSpec`: no struct literal changes. See ADR 0060.

The fixed values are merged into the arguments of a call after the closed schema is checked. The plan token of a write-tier tool keeps the resulting argv, so the live run uses the same values. `Call` gets no new member.
