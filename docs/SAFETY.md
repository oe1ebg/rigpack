# Safety invariants

rigpack enforces these invariants for every product and every pack. They are hard rules. `AGENTS.md` repeats them for agents. Gate and write behaviour are specified in `SPEC.md` (R9, R10) and ADR 0012. The gate and the image write policy are in `rigpack-proto` (K2); the driver rules (3 to 7) come with `rigpack-io`.

## What rigpack owns and what a pack owns

| rigpack (mechanism) | Pack (rules) |
| --- | --- |
| the gate, its match kinds and frame layouts | `frame_layouts`, `read_allowlist`, `write_set`, `deny`, `opt_ins` |
| refinements are ANDed with the kit matcher | named refinements in code (they only narrow) |
| the write rules of the driver | model, image-size and firmware checks |
| dry run, backup, read-back | which commands are the pack's own |
| the image-level write policy check | `image_policy`: writable ranges, preserved parts, resolvers in code (they only add preserved bytes) |

A rule change is a change in the product's spec. It needs the owner's approval in that product's repository.

## Invariants

1. **Gate before transport.** A frame reaches a transport only as a value that the gate created (`GatedFrame`: private constructor, not `Clone`, consumed when sent, so a retry needs a new check). The read path admits only the enabled entries of the pack's `read_allowlist`. The write path admits the enabled entries of its `write_set` plus the read path. `deny` wins over both, unless every admitting entry is in the deny entry's `except` list. An opt-in opens only on the paths it declares; a read-only opt-in never opens on the write path. Every set form outside `write_set` is refused before it reaches a transport. A pack refinement can only narrow an entry; it never admits a frame the kit matcher refuses.
2. **Image-level write policy.** Before a write machine exists, rigpack compares the new image with the backup read from the radio: a byte may differ only inside a writable range and outside every preserved part (static, or resolved by the pack from the backup; a resolver can only add preserved bytes). Anything else is refused with the offset and the region of the first offending byte. The write machine takes only the resulting `ApprovedImage`, and it stops before any write frame when its own backup read differs from the approved backup. This covers radios that write a transformed image, where a frame-level gate cannot see which image bytes change.
3. **Dry run by default.** The plan is shown. Nothing is sent.
4. **Live write needs two things.** An explicit flag and a backup directory. Without a backup directory the write is refused.
5. **Backup first.** A full backup is read immediately before every write and saved to the backup directory.
6. **Refusal on mismatch.** The driver refuses to write on a model, image-size or firmware mismatch with the file.
7. **Read back and compare.** After every write the driver reads the image back and compares it. A difference ends with the documented error and a non-zero exit.
8. **Nothing at run time widens a gate.** No configuration, environment variable, MCP client, binding call or UI can add a pack, a spec, an allowlist entry or a matcher. Packs are compiled in: the gate and the policy are generic over the pack type (`GatePack`), whose dictionary is a compile-time constant. No public API accepts a spec, a pack, an allowlist, a matcher or a refinement at run time. The run-time inputs (enabled opt-ins, a target identity, session bounds such as an announced length) only narrow: enabling an undeclared opt-in is an error, a target removes entries, a missing or low bound refuses. A bound never lifts a deny.
10. **Differential reference.** The Python twin `tools/protocol_gate.py` decides from the dictionary alone. The fixed-seed corpus in `conformance/toyclone/gate/` must give the same decisions in Rust for every case without a refinement, and Rust admits must be a subset of twin admits. The gate and the write policy keep 100 % line and region coverage, the twin 100 % branch coverage (`tools/coverage_floors.json`).
9. **No radio in CI.** CI uses the fake radios in `conformance/`. A live session against a real radio needs the owner's go in that session.

## Tiers

| Tier | May send | Enabled by |
| --- | --- | --- |
| read | only the pack's `read_allowlist` | always |
| write | the pack's `write_set` and its `read_allowlist` (the backup read and the read-back) | CLI live flag and backup directory. MCP `--allow-write`, `--backup-dir` and a plan token |
| deny | never | not enabled |

The MCP server is `--read-only` by default. A write tool refuses before any frame reaches the transport when a precondition is missing.

## Live sessions

Log every session against a real radio here: date, radio, what was sent, outcome. rigpack itself has no live session yet.
