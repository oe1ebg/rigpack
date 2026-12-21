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
- Architecture (planned layout): [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md).
- Safety invariants for anything that talks to a radio: [`docs/SAFETY.md`](docs/SAFETY.md).
- How to write a pack (draft): [`docs/PACKS.md`](docs/PACKS.md).
- Development setup: [`docs/DEVELOPMENT.md`](docs/DEVELOPMENT.md).
- Architecture decisions: [`docs/adr/`](docs/adr/README.md).

## Status

Milestone K0: repository skeleton and tooling. There is no Rust, Python or JavaScript code yet.
K1 adds the seed from jayt and the codec layer.

## Quick start

You need [uv](https://docs.astral.sh/uv/) and [just](https://just.systems/).

```sh
uv sync --group dev
just hooks        # install the pre-commit hooks
just              # list the tasks
just ci           # the unit tier, as CI runs it
```

Set `RIGPACK_DENY_LIST` before you commit. See [`docs/DEVELOPMENT.md`](docs/DEVELOPMENT.md).
