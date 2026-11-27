# 0021. MCP shell: tiers, plan tokens and in-process serving

**Status:** accepted (owner, 2026-11-25); the line that `radio_identify` is not registered is superseded in part by [ADR 0023](0023-identify-through-the-driver.md); the line that the lookup, channels and settings tools are not registered is superseded in part by [ADR 0031](0031-binding-api-completion.md)
**Date:** 2026-11-24

## Context

SPEC R14 asks for an MCP server in the CLI shell, with a read-only tier by default and a write tier that needs an
explicit flag and a plan token (G3); its backups go into the default backup folder or the folder the user names
(ADR 0022). Several things are hard to change once products depend on
them: how the server is entered and how a test drives it without a test transport option (ADR 0020), what a plan token
is and what it is bound to, how a product or pack adds tools without a way for a client to add one, and which
dependencies carry the protocol. The MCP library and the async runtime are the first async dependencies of rigpack.

## Decision drivers

- G3: nothing at run time widens a gate, adds a tool or changes a tier; a write tool refuses before any frame reaches a
  transport when a precondition is missing.
- One code path: a tool must give the answer, the error text and the gates of its command.
- `RadioIo` is not `Send` and holds the fakes of a test; it must stay unchanged.
- No `rmcp` or `tokio` type in the public API; the sans-IO crates stay free of both.
- A product or pack adds tools through the existing extension point (ADR 0019).

## Considered options

1. **Tools call the codec and the driver directly.** Rejected: a second code path for every gate and error text.
2. **Tools run the command line in process, on a `RadioIo` that the entry lends** (chosen).
3. **A test transport option or environment variable for the server.** Rejected by ADR 0020 and G3.
4. **A dedicated OS-random crate for tokens.** Deferred: the token is 256 bits of sha256 over OS-seeded standard
   library hashes, a counter, the time and the process id, with no new crate. A dedicated crate can replace it later.
5. **A new `Product` field for tools.** Rejected: existing `Product` literals would stop compiling. A default method
   on `Extension` keeps them unchanged.

## Decision

- `mcp [--read-only | --allow-write [--backup-dir DIR]]` serves MCP on stdin and stdout. The flags are checked before
  anything is opened; a bad set returns exit code 2. There is no other flag. The write tier needs only `--allow-write`:
  its backups go into the product's default backup folder, and `--backup-dir DIR` is an optional override. The folder
  is made ready once at start-up (created, probed for accepting a file); a failure exits 4 before anything is served
  (ADR 0022).
- `mcp_with(product, args, &mut RadioIo, input, output, err)` serves on byte streams the caller gives. The protocol
  runs on a tokio current-thread runtime on its own thread; every tool runs on the calling thread, one at a time, on the
  lent `RadioIo` through `run_with`. `RadioIo`, `RadioEntry`, `run`, `run_with` and `Product` are unchanged.
- The tool table is written by hand, with closed input schemas. The read-only tier has the file tools,
  `radio_list_ports` and `radio_read`. The write tier adds `radio_write_plan` and `radio_write`. Results validate
  against `spec/schema/mcp_results.schema.json`.
- A plan is a dry run (no `--live`, no port opened). A passing plan gets a token of at least 128 bits (lowercase hex),
  kept in memory only, single use, valid for 600 seconds, at most 16 open, bound to the port, the radio, the sha256 of
  the planned bytes and every write option.
- `radio_write` checks in this order: the write tier is enabled; no other write runs (before the token is taken, so a
  busy server does not burn a token); the token is taken out of the table; the planned file still has the planned
  sha256. Then it runs the live `write` on a private copy of the hashed bytes with the server's backup folder. The
  token is the confirmation.
- `Extension::mcp_tier()` (default `None`) offers a subcommand as a tool of the read-only or the write tier. The tool's
  schema is generated from its `CommandSpec`. A write-tier extension must declare the flag `live` and the option
  `backup-dir`; its call is a dry run that issues a token bound to the tool name, the canonical arguments and the
  sha256 of every existing input file, and `radio_write` runs it live. A clashing or malformed tool makes the server
  refuse to start.
- New dependencies, owner-approved as jayt-approved crates and used by `rigpack-cli` only: `rmcp` (exactly 3.9.0,
  features `server` and `transport-io`) and `tokio` (1.54.1, feature `rt`).

## Consequences

- A tool and its command cannot drift apart: both run the same code.
- A test drives a full session in process with fake radios and no hidden option.
- The write tier starts with one flag; the safety stays with the plan token and the full backup before every write.
- A client cannot add a tool, change a tier or widen a gate; the table is fixed when the server starts.
- A token that leaks from memory is useless after its first use, after 600 seconds or after the file changes.
- The plan token randomness is the standard library's. A dedicated crate would be a follow-up.
- `rigpack-cli` now depends on an async runtime, but the sans-IO crates and `rigpack-io` do not.
- The lookup, channels and settings tools, `radio_identify` and the per-radio get and set tools are not registered
  until the operations behind them exist.
- Status `proposed`: it changes to `accepted` when the owner accepts it.
