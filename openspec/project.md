# rigpack

**Status:** draft · **Owner:** the repository owner · **Updated:** 2026-12-22
**Verdict:** K0 done, K1 done, K2 done in rigpack (comms seed, gate, driver, partial write, live set; catch-up recorded, no drift up to jayt 46dd161), the comms freeze in jayt waits (ADR 0010); K3 done (built: table edits R21, conversion and build from defaults F18, F19, the Python and wasm/JS bindings, the CLI and MCP shells, the test product's wheel, npm package and CLI, releases R17 under ADR 0029; the binding API is complete in every shell, ADR 0031); capability rows F1-F23, P1-P20, F24, F25, F26, F27, F28, F29, P21, P22, P23, P24, P25, P26, P27, P28, P29, P30, P31, P32, P33, P34, P35, P36 and P37 covered; no capability row of ADR 0032 stays planned, so the done criterion of ADR 0032 applies; the ADR 0032 rows are covered by the 1.0 oracle check, and the 24 capability rows of ADR 0033 (F30-F38, P38-P52) covered; of the capability rows F39-F50 (from the functional survey of the UI workstream) F40, F42, F44 and F50 are covered and the others are planned for 1.0; capability rows P53, P54, P55 and P56 (the Bluetooth transport, ADR 0037) covered; ADR 0035 (in-use records in byte accounting) accepted; ADR 0036 (the JS packages as git dependencies of a product) accepted; ADR 0037 (the Bluetooth transport) accepted; shell catch-up recorded (R2, no drift up to jayt a781aa1), the shell freeze in jayt waits (ADR 0010); next: the milestone check after ADR 0033, the schema review before 1.0, the 1.0 schema freeze, the switchovers in jayt (owner), and 1.0; K4 done (the UI shell rigpack-ui, with an end-to-end test in Chromium)

## Summary

rigpack lets a radio programming project add a radio family by supplying that radio's facts and its radio-specific code. In return, the project gets lossless codeplug handling, safe radio transfer, a command line, AI tool access, libraries and a GUI without writing them again. The first consumers are jayt (Yaesu) and a planned Hytera product. Each product stays its own repository and build.

## Goals

- **G1** One implementation of the radio-neutral layers that jayt and the Hytera product both need: field codec, lossless documents, check framework, protocol machines, safety gate mechanism, transports, bindings, CLI, MCP server and UI.
- **G2** A product adds a radio as a **pack** (spec data plus radio-specific Rust code). Adding a pack needs no change in rigpack.
- **G3** rigpack enforces the radio-safety invariants. A pack supplies the rules, and no pack, binding, client or configuration can bypass the invariants. rigpack refuses a pack whose declaration hooks differ from its protocol dictionary, or whose model_access hook gives a better model status than its version dictionary.
  The native pump proves the backup folder with a probe file before any open (R10.11).
- **G4** The abstractions fit four protocol shapes: live per-memory command protocols, block-clone serial protocols, packet protocols over USB, and protocols that write a transformed image. The two synthetic packs cover all four shapes between them. The Hytera product confirms the shapes with a real radio before 1.0.
- **G5** jayt switches to rigpack layer by layer, with its conformance suite unchanged and green.
- **G6** rigpack covers every mechanism that the radios of both products need, listed in the capability matrix (R19), without an implementation for any one radio.

## Non-goals

- No facts about real radios in rigpack: no Yaesu, Hytera or other vendor data, commands, layouts or fixtures. Those live in the products.
- No reference to an oracle in any tracked file: no name, path, file or tool name, document title, session or capture identifier, and no quoted text (ADR 0009).
- No support for radios of CHIRP or qdmr. Both projects are design references only, facts only, and no code or transcribed tables from them.
- No pack or spec loaded at run time. Packs are linked at compile time.
- No product of its own: rigpack ships no branded application, only libraries, shell crates, packages and the synthetic packs.
- No real radio in tests or CI.
- No firmware update. A device identity of a maintenance or update mode is recognised and refused.
- No release to crates.io, PyPI or npmjs without the owner's explicit go.

## Context

- **jayt** (sibling repository `../jayt`) is the Yaesu product. It has a Rust core, Python and JS bindings, a CLI with an MCP server, a Svelte UI and a web app. Its machine-readable spec uses Kaitai Struct layouts plus JSON dictionaries (`spec/`). jayt's `AGENTS.md`, `SPEC.md`, `docs/SAFETY.md` and `docs/adr/` set the conventions that rigpack inherits.
- **Share estimate** (jayt at `dc3404e`, details in [`notes.md`](notes.md)): about 25k of about 81k lines are radio-neutral after generalisation. Most of them are in the shells (CLI, MCP, bindings, JS, UI, tooling). In jayt-core, about 8k of 40k lines are radio-neutral.
- **What has to change in the seeded code:**
  - The spec is a global singleton of fixed jayt file names. It becomes a value that each pack embeds at compile time.
  - The walker's field types are a fixed set, and its regions and record sizes are fixed in the spec. Packs must be able to add field types and supply regions and record sizes at run time.
  - The session I/O assumes `;`-terminated ASCII frames and baud-based timing. Frame splitting becomes pluggable.
  - The gate's match kinds hard-code one wire layout. Packs supply matchers, and some radios also need a policy on the image itself.
  - The transport is a serial byte stream only. Packet and control-transfer transports are added.
- **The Hytera product** is planned in its own repository. It uses rigpack from its first line and is the first real consumer that is not Yaesu.
- **Oracles** (rules: ADR 0009; use through the factory: ADR 0042): the owner's private reference material for both radio families guides the design and the checks. The factory flows consult it: the oracle desk of a delivery run, the factory oracle checks and analysis runs in the oracle repositories. The mapping from a row to an oracle lives in the oracle repositories. `.local/` keeps only the locations and the deny-list environment. The capability matrix (`docs/CAPABILITIES.md`) states, in rigpack's own words, what both families need.

## Requirements

The requirements are OpenSpec capabilities in [`specs/`](specs/). Each rule has an ID `R<n>.<m>`, with scenarios and a `Tests:` line. `R<n>` below is the capability's number; a citation such as "SPEC R9" names that capability.

| ID | Requirement | Capability |
| --- | --- | --- |
| R1 | Repository and tooling | [`repository-tooling`](specs/repository-tooling/spec.md) |
| R2 | Seed, per layer | [`seed`](specs/seed/spec.md) |
| R3 | Kit schemas | [`kit-schemas`](specs/kit-schemas/spec.md) |
| R4 | Field codec | [`field-codec`](specs/field-codec/spec.md) |
| R5 | Lossless documents | [`lossless-documents`](specs/lossless-documents/spec.md) |
| R6 | Check framework | [`check-framework`](specs/check-framework/spec.md) |
| R7 | Pack interface | [`pack-interface`](specs/pack-interface/spec.md) |
| R8 | Protocol framework | [`protocol-framework`](specs/protocol-framework/spec.md) |
| R9 | Gate mechanism | [`gate`](specs/gate/spec.md) |
| R10 | Transports and driver | [`transports-driver`](specs/transports-driver/spec.md) |
| R11 | Synthetic packs | [`synthetic-packs`](specs/synthetic-packs/spec.md) |
| R12 | Bindings | [`bindings`](specs/bindings/spec.md) |
| R13 | CLI shell | [`cli-shell`](specs/cli-shell/spec.md) |
| R14 | MCP shell | [`mcp-shell`](specs/mcp-shell/spec.md) |
| R15 | UI shell | [`ui-shell`](specs/ui-shell/spec.md) |
| R16 | Tests and coverage | [`tests-coverage`](specs/tests-coverage/spec.md) |
| R17 | Releases | [`releases`](specs/releases/spec.md) |
| R18 | Switchover support for jayt | [`switchover`](specs/switchover/spec.md) |
| R19 | Capability matrix | [`capability-matrix`](specs/capability-matrix/spec.md) |
| R20 | Secret fields | [`secret-fields`](specs/secret-fields/spec.md) |
| R21 | Table edits | [`table-edits`](specs/table-edits/spec.md) |

## Design

### Crates and packages

| Path | Contents | Seeded from jayt |
| --- | --- | --- |
| `crates/rigpack-spec` | schema types, embedding helpers, schema versions | `spec.rs` |
| `crates/rigpack-codec` | field codec, regions, documents, diff, YAML, dump, normalise, check framework | `format/walker.rs`, `document.rs`, `diff.rs`, `yaml.rs`, `dump.rs`, `normalise.rs`, `check/mod.rs`, parts of `api/` |
| `crates/rigpack-proto` | machines, framers, block-clone and live-memory kinds, gate, image-level write policy | `protocol/session/mod.rs`, `session/io.rs`, `protocol/gate.rs` (mechanism) |
| `crates/rigpack-io` | transport traits, serial, USB, fake, transcript, capture, driver | `jayt-serial` |
| `crates/rigpack-cli` | CLI and MCP shell (library) | `jayt-cli` (structure) |
| `crates/rigpack-py`, `crates/rigpack-wasm` | binding helpers | `jayt-py`, `jayt-wasm` |
| `packages/rigpack-js`, `packages/rigpack-ui` | JS API and transports, Svelte UI shell | `packages/jayt-js`, `packages/ui` |
| `packs/toyclone`, `packs/toypacket` | synthetic packs with their `spec/` | new |
| `products/testkit` | test product: builds a CLI, MCP server, wheel and npm package from the two synthetic packs; never released | new |
| `conformance/` | synthetic fixtures, fake-radio transcripts, `MANIFEST.json` | new |
| `tools/` | ci, spec check, docs generator, fixtures, release, hooks | jayt `tools/` (generic parts) |

The `rigpack-*` crates that hold no I/O (`spec`, `codec`, `proto`) do not use `std::net`, a serial port, async or `unsafe`, as in jayt.

### Pack interface

A product crate depends on rigpack and on its pack crates, and it builds its binaries from a static pack list. A pack embeds its spec with `include_str!`. The kit therefore never parses a spec that came from outside the binary. This keeps jayt's rule that nothing at run time can widen a gate. The exact trait split is the builder's choice and is recorded in an ADR before K1.

### Safety model

The kit owns the mechanism and the invariants of R9 and R10. The pack owns the rules: allowlists, write set, deny list, writable image ranges, and model and firmware checks. A rule change is a change in the product's spec and needs the owner's approval in that product's repository.

## Constraints

- Rust stable `1.100.0` (`rust-toolchain.toml`), edition 2021, `clippy -D warnings`, `rustfmt`. Errors through `thiserror`, each with an offset and a region name.
- Licence MIT.
- TypeScript strict, ESM only. Python 3.9+ API, abi3 wheels. Python text I/O always names its encoding.
- Python tooling through uv only. JS through pnpm.
- Conventional Commits. Factory runs (radio-cps-factory, profile `product`, descriptor `.archon/factory.json`) sign with the automation identity, push without force and open a PR after the owner approved their specification (ADR 0011). Agents in an interactive session commit locally without a signature, ask before a push or a PR, and the owner re-signs before the push. The owner merges.
- The repository is public (ADR 0034). Nothing goes to public registries without the owner's go.
- Data policy as in jayt: no real codeplugs, images, captures, vendor material, or anything from either product's oracle.
- Oracle checks run as factory checks outside the rigpack tree, with the location taken from an environment variable. No rigpack run or session runs uv, python, git or a build inside an oracle tree; an analysis run of an oracle repository works in its own worktree there and writes nothing into rigpack (ADR 0042). Results are recorded as pass/fail counts without naming the source.

## Glossary

| Term | Meaning |
| --- | --- |
| kit | rigpack: the libraries, shells and tooling in this repository |
| product | an application repository that uses the kit (jayt, the Hytera product) |
| Hytera product | placeholder name for the planned Hytera tool. Replace it with the project's real name in every file once its development starts |
| pack | a crate that adds one radio family to a product: its spec and radio-specific code |
| shell | a radio-neutral front end in the kit: CLI, MCP server, bindings, UI |
| test product | `products/testkit`: the kit's own product built from the synthetic packs, used only in tests |
| seed | the copy of one layer of jayt's radio-neutral code, taken at one jayt commit per layer |
| frozen path | a jayt file whose radio-neutral code moved to the kit. It may only change for a bug fix that is also ported to the kit |
| switchover | the change of jayt from its own copy of a layer to the kit's |
| block-clone machine | a protocol machine that reads or writes an image in address blocks |
| live-memory machine | a protocol machine that reads or sets one item per command |
| image-level write policy | the check of an image change against a pack's writable ranges, before any frame is built |
| lossless | every byte of a file is accounted for, and a rebuild is byte-identical |
| oracle | the owner's private reference implementation and notes for one radio family. Consulted, never referenced (ADR 0009, ADR 0042) |
| capability matrix | `docs/CAPABILITIES.md`: the mechanisms that the radios of both products need, with their coverage (R19) |

## Risks

| Risk | Likelihood | Impact | Mitigation |
| --- | --- | --- | --- |
| The synthetic packs shape an API that does not fit the Hytera product | medium | high | The Hytera product starts on the kit after K1. Versions stay below 1.0 until the Hytera product reads a radio through the kit. Breaking changes are allowed before 1.0. |
| jayt and the kit drift apart during the transition | high (happened: 152 jayt commits after the codec seed, no freeze yet) | medium | Seed and freeze per layer, catch-up before each freeze (ADR 0010). Frozen paths with the `Kit-Port:` CI check (R18). Layer-by-layer switchover. |
| A switchover changes jayt's safety behaviour | low | high | jayt's gate tests and conformance suite must pass unchanged. Each switchover needs the owner's go. |
| The generalised gate is harder to audit than jayt's | medium | high | 100% gate branch coverage, an ADR for the matcher model, and the image-level policy as a separate, small module. |

## Assumptions

- A1 jayt's conventions (AGENTS.md, ADRs, test tiers, coverage floors) carry over unchanged unless this spec says otherwise.
- A2 The kit's crates use the `rigpack-` prefix.

## Open questions

- **Q1** ~~Does the kit keep a Python reference twin of the gate with a differential corpus, as jayt has (`tools/protocol_gate.py`)? Decided by the owner before K2. Blocks the first slice: no.~~ Closed: yes (owner, 2026-11-22). See R9 and the K2 plan row.
- **Q2** ~~Which USB crate for native USB bulk, and how WebUSB fits the JS transports. The builder proposes it in an ADR in K2.~~ Closed: ADR 0013, accepted by the owner (2026-11-22): nusb behind a feature, packet transport with typed control operations, WebUSB in K3.
- **Q3** ~~When does jayt M6 merge (the seed commit)?~~ Closed: M6 merged on 2026-11-10, the codec layer is seeded from jayt `645c729`. Later layers: ADR 0010.

## Plan

| Milestone | Content | Ends with |
| --- | --- | --- |
| K0 | Repository skeleton and tooling (R1), proposed ADRs: kit and packs, compile-time packs, seed and switchover, schema ownership, safety model, crate layout. | `tools/ci.sh` green; ADRs accepted by the owner |
| K1 (first slice) | Seed (R2), the kit schemas (R3) and the codec layer: `rigpack-spec`, `rigpack-codec` (R4 to R7, R20) with the `toyclone` file formats and fixtures; the capability matrix (R19) | lossless round trip of every `toyclone` fixture; check fixtures pass; coverage floor met |
| K1 catch-up | Codec-layer drift since the seed ported or planned (`docs/SEED.md`); codec-layer freeze installed in jayt (owner's go there) | jayt CI refuses a frozen-path change without `Kit-Port:` |
| S1 | jayt switchover of the codec layer, at a time the owner picks. The Hytera product starts on the kit | jayt suite green on the kit's codec |
| K2 | Comms-layer seed and catch-up (R2), `rigpack-proto`, `rigpack-io` (R8 to R10) with the Python reference gate twin and the differential corpus (R9), both synthetic packs complete (R11) | frame sequences and error injection pass; gate refusal tests and the differential corpus replay against the Python reference gate pass |
| S2 | jayt switchover of the comms layer | jayt suite green, gate tests unchanged |
| K3 | Shell-layer seed and catch-up (R2), table edits (R21), bindings, CLI and MCP shells (R12 to R14), releases (R17) | test product builds wheel, npm package and CLI from the synthetic packs |
| K4 | UI shell (R15) | end-to-end UI test passes |
| S3 | jayt switchover of the shells | jayt suite green |
| 1.0 | The Hytera product reads a radio through the kit; schemas frozen for 1.0 (ADR 0041: every kit schema in `spec/schema/` is frozen at major 1, with its version and sha256 digest in the frozen record `spec/schema/frozen.json`, which the freeze check enforces) | tagged `v1.0.0` |

## Build handoff

- **First slice:** K1, for the `toyclone` file formats only. No radio I/O. K0 prepares the repository.
- **The builder may decide alone:**
  - module and file names inside the crate layout;
  - the trait split of the pack interface (with an ADR);
  - libraries within the stated stack (with an ADR when a choice is hard to reverse);
  - the made-up facts of the synthetic packs;
  - the fixture design.
- **These must come back to the owner:**
  - acceptance of every ADR;
  - any change to the safety invariants (R9, R10) or to the gate semantics;
  - schema changes after 1.0 (ADR 0041): the owner approves every kit schema change, whatever its class, editorial changes included. The approval is an approval line in the frozen record, in the same commit as the schema change. A factory run never counts as that approval. A breaking change also needs a new major version and a superseding or amending ADR;
  - any real radio fact in the kit;
  - any change in the jayt or Hytera repositories;
  - every seed SHA;
  - every push or PR outside a factory run, every merge, release or registry publication;
  - the Q1 decision.

## Verification

- Each requirement's acceptance criterion runs in `tools/ci.sh` (unit tier) or `tools/ci.sh --integration`.
- The owner accepts the ADRs of K0 and each switchover (S1 to S3).
- At the end of every milestone, the factory's oracle checks run against the capability matrix, plus an analysis run per oracle where needed (ADR 0042, which replaces this part of ADR 0009). The result goes into `notes.md` as pass/fail counts.
- Before 1.0, the coordinator reviews the schemas against the four protocol shapes of G4. The review uses written paper specs from public facts, and those paper specs are not committed.
