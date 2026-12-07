# Changelog

Generated from Conventional Commits by `release.py bump`; edit freely before committing.

Not yet released:

- **driver:** live get, live set and the interruptible live set run over packet transports. A pack lists its set frames
  through `DriverPack::live_set_frames`, so the pre-flight gates them before any line opens. toypacket has made-up live
  items. A restore run over packet radios is not available yet.

## v0.1.0 - 2026-11-29

First development tag, so that products can pin the kit as a git dependency while 1.0 is built. Not a stable release:
schemas and APIs can still change before 1.0 (ADR 0033 plans 24 more capability rows).

### Contents

- **Codec (K1):** the field codec, lossless documents and the check framework, with the `toyclone` and `toypacket`
  synthetic packs and their fixtures.
- **Comms (K2):** `rigpack-proto` and `rigpack-io` with the safety gate, its Python reference twin and differential
  corpus, the one session core, the write driver with backup, read-back, partial write, live set and restore run.
- **Shells (K3):** table edits, the Python and wasm/JS bindings with the complete binding API, the CLI and the MCP
  server, and the test product's wheel, npm tarball and CLI.
- **UI (K4):** the UI shell `rigpack-ui` with an end-to-end test.
- **Capability matrix:** every row of ADR 0032 covered (`docs/CAPABILITIES.md`).
