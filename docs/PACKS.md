# Writing a pack

**Status:** draft outline. The pack traits are defined by an ADR before K1. This page lists what a pack supplies, from `SPEC.md` R7.

A pack is a Rust crate that implements the rigpack pack traits. A product links its packs at compile time from a static list.

## What a pack supplies

- An id and a display name.
- Its spec, embedded with `include_str!`: field dictionary, regions, protocol (frames, commands, sequences), `read_allowlist`, `write_set`, `deny` and opt-ins.
- Content detection: how to tell a file or image of this radio family from content, never from the extension.
- Container parse and build hooks.
- Extra field types, registered through a trait.
- Check rules, each with its own finding code.
- Protocol machines: block clone or live memory, with the pack's framer.
- Gate matchers, when the built-in match kinds (literal, regex, structured) do not fit.
- Writable image ranges for the image-level write policy.
- Optional extra CLI subcommands and MCP tools in a declared tier.

## Rules for packs

- A pack never loads a spec at run time.
- Every spec statement has an evidence mark and a generic source.
- A pack passes the same unit and integration tiers as the synthetic packs.
- Real-radio facts live in the product's repository, not in rigpack.

## Reference packs

`toyclone` and `toypacket` are synthetic packs with made-up facts. They are built in K1 and K2 and cover the four protocol shapes between them.
