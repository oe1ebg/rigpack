# 0060. An extension's MCP tool can leave out arguments of its command and fix their values

**Status:** proposed
**Date:** 2027-01-02

## Context

Issue 545. The input schema of an extension's MCP tool is generated from the whole `CommandSpec` ([ADR 0021](0021-mcp-shell-tiers-plan-tokens-and-in-process-serving.md)). A product that wants to offer a narrower tool than its command, for example a command with a flag that the tool must always set, has no way to do it.

## Decision drivers

- A product that implements `Extension` must still build unchanged.
- ADR 0021 stays as it is: a write-tier tool declares `live` and `backup-dir` and the server supplies them.
- The command line must not change.

## Considered options

1. A member of `ArgSpec` that fixes a value. Every struct literal of an `ArgSpec` in a product would change. Rejected.
2. A provided method of `Extension`, `mcp_fixed`, with an empty list as default. **Chosen.**
3. A second `CommandSpec` for the tool. The two descriptions can differ by mistake. Rejected.

## Decision

`Extension::mcp_fixed` returns a list of (argument name, `McpFixed`). `McpFixed` is a public enum with the values `Flag(bool)`, `Text` and `Texts`, exported next to `McpTier`. The tool schema has no property for a fixed argument, and it is not in `required`. The server merges the fixed values into the arguments of a call after it checks the closed schema, so a call that names a fixed argument is an unknown argument. The read-only path and the write-tier dry run both use the merged arguments, and the plan token keeps the resulting argv, so the live run uses the same values. `Call` gets no new member.

The server refuses to serve a product, with a message that names the tool and the argument, when a fixed name is not an argument of the command, is fixed twice, has a value of the wrong form (a flag value for a flag, a list only for a repeatable argument, one text otherwise), or is `live` or `backup-dir` on a write-tier tool.

## Consequences

- A product can offer a narrower tool than its command. The command line does not change.
- Extends ADR 0021 without editing it: the `live` and `backup-dir` rule of the write tier stays.
- The kit has two public additions: `Extension::mcp_fixed` and `McpFixed`.
