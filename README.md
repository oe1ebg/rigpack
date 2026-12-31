# rigpack

A radio-neutral library and shell kit for radio programming tools. A product adds a radio family as a
**pack**: the radio's spec data plus its radio-specific Rust code. In return the product gets lossless
codeplug handling, safe radio transfer, a command line, an MCP server for AI tools, libraries and a UI,
without writing them again.

The first products are jayt (Yaesu) and a planned Hytera product. Each stays its own repository and build.
rigpack holds no facts about real radios.

> Public repository (ADR 0034). No codeplug data, vendor software or vendor code is in it. Licence: MIT, see [LICENSE](LICENSE).

- Scope and plan: [`openspec/project.md`](openspec/project.md). Requirements: [`openspec/specs/`](openspec/specs/). Decision log: [`openspec/notes.md`](openspec/notes.md).
- Working rules for agents and people: [`AGENTS.md`](AGENTS.md).
- Architecture, with diagrams: [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md).
- Safety invariants for anything that talks to a radio: [`docs/SAFETY.md`](docs/SAFETY.md).
- How to write a pack: [`docs/PACKS.md`](docs/PACKS.md).
- What both radio families need, in generic words: [`docs/CAPABILITIES.md`](docs/CAPABILITIES.md).
- What a product supplies to the UI: [`docs/PRODUCT-UI.md`](docs/PRODUCT-UI.md).
- Development setup: [`docs/DEVELOPMENT.md`](docs/DEVELOPMENT.md).
- Architecture decisions: [`docs/adr/`](docs/adr/README.md).

## Status

The kit has the Rust crates (spec, codec, proto, io, cli), the Python and WebAssembly/JS bindings, the CLI and MCP
shells, the UI shell, the two synthetic packs `toyclone` and `toypacket`, and a test product that builds them into a
CLI, a wheel and an npm package. For the current state, read the verdict line of [`openspec/project.md`](openspec/project.md)
and [`CHANGELOG.md`](CHANGELOG.md).

## Quick start

You need [uv](https://docs.astral.sh/uv/), [just](https://just.systems/), the Rust toolchain of
`rust-toolchain.toml` (through rustup), and pnpm with Node.js. [`docs/DEVELOPMENT.md`](docs/DEVELOPMENT.md) has the
versions and the install commands.

```sh
uv sync --group dev
just hooks        # install the pre-commit hooks
just              # list the tasks
just ci           # the unit tier, as CI runs it
```

Set `RIGPACK_DENY_LIST` before you commit. See [`docs/DEVELOPMENT.md`](docs/DEVELOPMENT.md).
