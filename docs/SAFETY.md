# Safety invariants

rigpack enforces these invariants for every product and every pack. They are hard rules. `AGENTS.md` repeats them for agents. Gate and write behaviour are specified in `SPEC.md` (R9, R10). Nothing here is implemented in K0.

## What rigpack owns and what a pack owns

| rigpack (mechanism) | Pack (rules) |
| --- | --- |
| the gate and its matchers | `read_allowlist`, `write_set`, `deny`, opt-ins |
| the write rules of the driver | writable image ranges |
| dry run, backup, read-back | model, image-size and firmware checks |
| the image-level write policy check | which commands are the pack's own |

A rule change is a change in the product's spec. It needs the owner's approval in that product's repository.

## Invariants

1. **Gate before transport.** A frame reaches a transport only as a value that the gate created. The read path admits only the pack's `read_allowlist`. The write path admits only its `write_set`. `deny` wins over both. Every set form outside `write_set` is refused before it reaches a transport.
2. **Image-level write policy.** Before a write machine builds any frame, rigpack checks the image change against the pack's writable image ranges. A change outside them is refused. This covers radios that write a transformed image, where a frame-level gate cannot see which image bytes change.
3. **Dry run by default.** The plan is shown. Nothing is sent.
4. **Live write needs two things.** An explicit flag and a backup directory. Without a backup directory the write is refused.
5. **Backup first.** A full backup is read immediately before every write and saved to the backup directory.
6. **Refusal on mismatch.** The driver refuses to write on a model, image-size or firmware mismatch with the file.
7. **Read back and compare.** After every write the driver reads the image back and compares it. A difference ends with the documented error and a non-zero exit.
8. **Nothing at run time widens a gate.** No configuration, environment variable, MCP client, binding call or UI can add a pack, a spec, an allowlist entry or a matcher. Packs are compiled in. No public API accepts a spec, a pack or an allowlist at run time.
9. **No radio in CI.** CI uses the fake radios in `conformance/`. A live session against a real radio needs the owner's go in that session.

## Tiers

| Tier | May send | Enabled by |
| --- | --- | --- |
| read | only the pack's `read_allowlist` | always |
| write | only the pack's `write_set` | CLI live flag and backup directory. MCP `--allow-write`, `--backup-dir` and a plan token |
| deny | never | not enabled |

The MCP server is `--read-only` by default. A write tool refuses before any frame reaches the transport when a precondition is missing.

## Live sessions

Log every session against a real radio here: date, radio, what was sent, outcome. rigpack itself has no live session yet.
