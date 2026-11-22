# Architecture

**Status:** K1 is built (`rigpack-spec`, `rigpack-codec`, `toyclone`). K2 part 1 added `rigpack-proto` (machines and framers); the gate, the write policy and `rigpack-io` are still to come. The layout below comes from `SPEC.md` (Design) and is built in K1 to K4.

rigpack has radio-neutral layers. A product links them with its packs. A pack supplies one radio family's spec and radio-specific code.

## Crates and packages

| Path | Contents | Milestone |
| --- | --- | --- |
| `crates/rigpack-spec` | schema types, embedding helpers, schema versions | K1 |
| `crates/rigpack-codec` | field codec, regions, documents, diff, YAML, dump, normalise, check framework | K1 |
| `crates/rigpack-proto` | machines, framers, block-clone and live-memory kinds (delivered, K2 part 1); gate and image-level write policy (still to come) | K2 |
| `crates/rigpack-io` | transport traits, serial, USB, fake, transcript, capture, driver | K2 |
| `crates/rigpack-cli` | CLI and MCP shell (library) | K3 |
| `crates/rigpack-py`, `crates/rigpack-wasm` | binding helpers | K3 |
| `packages/rigpack-js`, `packages/rigpack-ui` | JS API and transports, Svelte UI shell | K3, K4 |
| `packs/toyclone`, `packs/toypacket` | synthetic packs with their `spec/` | K1, K2 |
| `products/testkit` | test product: CLI, MCP server, wheel and npm package from the two synthetic packs. Never released | K3 |
| `conformance/` | synthetic fixtures, fake-radio transcripts, `MANIFEST.json` | K1 |
| `tools/` | ci, spec check, docs generator, fixtures, release, hooks | K0 on |

The crates that hold no I/O (`spec`, `codec`, `proto`) use no `std::net`, serial port, async or `unsafe`.

## Layers

```
product binary / wheel / npm package
  shells: rigpack-cli, rigpack-py, rigpack-wasm, rigpack-js, rigpack-ui
    rigpack-io   (transports, driver: write rules)
    rigpack-proto (machines, gate)
    rigpack-codec (field codec, documents, checks)
    rigpack-spec  (schemas)
  packs (compiled in): spec data + radio-specific code
```

## Pack and kit boundary

A product depends on rigpack and on its pack crates. It builds its binaries from a static pack list. A pack embeds its spec with `include_str!`, so rigpack never parses a spec that came from outside the binary. The trait split of the pack interface is decided in an ADR before K1.

## Seed

K1 copies the radio-neutral modules of jayt at one commit (`645c729`), without history. [SEED.md](SEED.md) records the jayt commit, the mapping of jayt paths to rigpack paths, what was generalised, what was dropped, and where the pack interface differs from ADR 0008.

The comms layer was seeded in K2 part 1 at jayt `ab883f2` (see [SEED.md](SEED.md#comms-layer-k2)). `rigpack-proto` is sans-IO:
a machine takes events (`start`, `feed`, `tick`, `disconnected`, with the time passed in) and returns actions (`Send`,
`Wait`, `Progress`, `SaveBackup`, `Done`, `Failed`, `Configure`). A `Send` carries plain frame bytes. The gate, which
alone may turn them into transport values, is the next change.

