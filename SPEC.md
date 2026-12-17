# rigpack

**Status:** draft · **Owner:** the repository owner · **Updated:** 2026-12-06
**Verdict:** K0 done, K1 done, K2 done in rigpack (comms seed, gate, driver, partial write, live set; catch-up recorded, no drift up to jayt 46dd161), the comms freeze in jayt waits (ADR 0010); K3 done (built: table edits R21, conversion and build from defaults F18, F19, the Python and wasm/JS bindings, the CLI and MCP shells, the test product's wheel, npm package and CLI, releases R17 under ADR 0029; the binding API is complete in every shell, ADR 0031); capability rows F1-F23, P1-P20, F24, F25, F26, F27, F28, F29, P21, P22, P23, P24, P25, P26, P27, P28, P29, P30, P31, P32, P33, P34, P35, P36 and P37 covered; no capability row of ADR 0032 stays planned, so the done criterion of ADR 0032 applies; the ADR 0032 rows are covered by the 1.0 oracle check, and the 24 capability rows of ADR 0033 (F30-F38, P38-P52) covered; of the capability rows F39-F50 (from the functional survey of the UI workstream) F40, F42, F44 and F50 are covered and the others are planned for 1.0; capability rows P53, P54, P55 and P56 (the Bluetooth transport, ADR 0037) covered; ADR 0035 (in-use records in byte accounting) accepted; ADR 0036 (the JS packages as git dependencies of a product) accepted; ADR 0037 (the Bluetooth transport) accepted; shell catch-up recorded (R2, no drift up to jayt a781aa1), the shell freeze in jayt waits (ADR 0010); next: the milestone check after ADR 0033, the schema review before 1.0, the 1.0 schema freeze, the switchovers in jayt (owner), and 1.0; K4 done (the UI shell rigpack-ui, with an end-to-end test in Chromium)

## Summary

rigpack lets a radio programming project add a radio family by supplying that radio's facts and its radio-specific code. In return, the project gets lossless codeplug handling, safe radio transfer, a command line, AI tool access, libraries and a GUI without writing them again. The first consumers are jayt (Yaesu) and a planned Hytera product. Each product stays its own repository and build.

## Goals

- **G1** One implementation of the radio-neutral layers that jayt and the Hytera product both need: field codec, lossless documents, check framework, protocol machines, safety gate mechanism, transports, bindings, CLI, MCP server and UI.
- **G2** A product adds a radio as a **pack** (spec data plus radio-specific Rust code). Adding a pack needs no change in rigpack.
- **G3** rigpack enforces the radio-safety invariants. A pack supplies the rules, and no pack, binding, client or configuration can bypass the invariants.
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
- **Share estimate** (jayt at `dc3404e`, details in `SPEC.notes.md`): about 25k of about 81k lines are radio-neutral after generalisation. Most of them are in the shells (CLI, MCP, bindings, JS, UI, tooling). In jayt-core, about 8k of 40k lines are radio-neutral.
- **What has to change in the seeded code:**
  - The spec is a global singleton of fixed jayt file names. It becomes a value that each pack embeds at compile time.
  - The walker's field types are a fixed set, and its regions and record sizes are fixed in the spec. Packs must be able to add field types and supply regions and record sizes at run time.
  - The session I/O assumes `;`-terminated ASCII frames and baud-based timing. Frame splitting becomes pluggable.
  - The gate's match kinds hard-code one wire layout. Packs supply matchers, and some radios also need a policy on the image itself.
  - The transport is a serial byte stream only. Packet and control-transfer transports are added.
- **The Hytera product** is planned in its own repository. It uses rigpack from its first line and is the first real consumer that is not Yaesu.
- **Oracles** (rules: ADR 0009; use through the factory: ADR 0042): the owner's private reference material for both radio families guides the design and the checks. The factory flows consult it: the oracle desk of a delivery run, the factory oracle checks and analysis runs in the oracle repositories. The mapping from a row to an oracle lives in the oracle repositories. `.local/` keeps only the locations and the deny-list environment. The capability matrix (`docs/CAPABILITIES.md`) states, in rigpack's own words, what both families need.

## Requirements

| ID | Requirement | Acceptance criterion |
| --- | --- | --- |
| R1 | **Repository and tooling** as in jayt: `AGENTS.md`, `README.md`, `docs/ARCHITECTURE.md`, `docs/SAFETY.md`, `docs/PACKS.md`, `docs/adr/` (MADR, index), `Justfile`, `tools/ci.sh` (unit tier, `--integration`, `--coverage`), uv for Python, pnpm for JS, local pre-commit hooks, `rust-toolchain.toml`. The hooks run every deny list named in the local brief (`.local/`, git-ignored) and block real radio files, vendor material and captures. | `tools/ci.sh` passes on a fresh clone. A staged file with a deny-list word, or a file with a radio-file extension, blocks the commit. The ADR index check passes. |
| R2 | **Seed, per layer** (ADR 0010). Copy the radio-neutral modules of one layer from jayt `main` into rigpack, without git history: the codec layer in K1 (jayt `645c729`), the comms layer at the start of K2, the shell layer at the start of K3. The seed commit message and `docs/SEED.md` record each layer's jayt SHA and the mapping of jayt paths to rigpack paths. Before a layer is frozen, `docs/SEED.md` lists every change jayt made to its seeded paths since the seed: ported, planned, or not radio-neutral. Radio-specific code is not copied. | A test or script lists every seeded file with its jayt source path. A grep over the repository for radio model names finds only the synthetic packs. |
| R3 | **Kit schemas** in `spec/schema/`: field dictionary, regions and undecoded ranges, radio document base, protocol (frames, commands, sequences, `read_allowlist`, `write_set`, `deny`, `opt_ins`), findings, binding API. They are generalised from jayt's schemas, with extension points for pack field types and pack match kinds. Every schema is versioned. | Every synthetic-pack dictionary validates. A schema change without a version bump fails `tools/spec_check.py`. |
| R4 | **Field codec** (`rigpack-codec`): decode and encode records from a field dictionary. Types: integers of 8 to 64 bits in both byte orders, signed and unsigned; bits and flags; enums with a raw-number fallback; BCD in both orders; bitmaps; scale and offset; fixed-width text in ASCII, UTF-8, UTF-16LE and UTF-16BE, with a configured padding byte; structs; counted arrays; unions; layout variants per model. Packs register extra field types through a trait. Record sizes and regions can be fixed in the spec or supplied by the pack at run time. | Unit tests per type, both directions. Property test: encode(decode(x)) == x for every field type. A pack-registered type round-trips. A record with a run-time record size decodes only the fields that fit. |
| R5 | **Lossless documents**: a file is a gap-free tiling of regions (`structure`, `decoded`, `unused`, `zero`, `unknown`). Undecoded bits are kept as `unknown_hex`. Documents are JSON values, with YAML conversion, diff by meaning, dump and normalisation, as in jayt. | For every synthetic fixture: `parse -> build` and `export(lossless) -> import -> build` are byte-identical. A diff of two fixtures with one known edit lists exactly that edit. |
| R6 | **Check framework**: generic finding codes (`structure`, `unknown-bytes`, `known-undecoded`, `value`, `unknown-version`, `round-trip`). Packs add rules with their own codes. Each finding has a code, an offset and a region. | The synthetic check fixtures (mutants) produce the expected codes and offsets. |
| R7 | **Pack interface**: a pack is a Rust crate that implements the rigpack pack traits. It supplies an id and display name, its embedded spec (`include_str!` at compile time), content detection, container parse and build hooks, extra field types, check rules, protocol machines and gate matchers. A product builds its binaries and bindings from a static list of packs. | A test shows that no public API accepts a spec, a pack or an allowlist at run time. The two synthetic packs build into a test CLI without any change in rigpack. |
| R8 | **Protocol framework** (`rigpack-proto`, sans-IO, no async, no I/O): the `Machine` trait with `start`, `feed`, `tick` and `disconnected`, returning actions (`Send`, `Wait`, `Progress`, `SaveBackup`, `Done`, `Failed`, plus transport settings). Pluggable framers: terminator, length-prefixed, fixed-size. Two machine kinds: **block clone** (the plan comes from the spec, hooks are code) and **live memory** (one command per item). | The synthetic packs' machines reproduce their recorded frame sequences exactly. A timeout, NAK, short answer, checksum error and disconnect each end in the documented `Failed` reason. |
| R9 | **Gate mechanism**: the read path admits only the pack's `read_allowlist`, the write path its `write_set` plus the read path, `deny` wins as in jayt, and opt-ins are declared. Match kinds: literal, portable regex, and a structured matcher (fields of a frame layout: command, address range, length bounds). Packs may add matchers. **Image-level write policy**: before a write machine builds frames, rigpack checks the image change against the pack's writable image ranges. A frame can reach a transport only as a value that the gate created. | For every synthetic pack, a test proves that every command outside the allowlist and every set form is refused before it reaches a transport. An image change outside the writable ranges is refused before any frame is built. 100% branch coverage of the gate. A repo-internal Python reference gate in `tools/` is driven only by a synthetic pack's protocol dictionary (`read_allowlist`, `write_set`, `deny`, `opt_ins`) and carries no command string of its own. A fixed-seed differential corpus of random and mutated frames under several gate configurations is generated with the other conformance fixtures by `tools/make_fixtures.py` and listed in `MANIFEST.json`. For every corpus frame and configuration whose decision rests on a pack refinement, every frame the Rust gate admits is also admitted by the twin with the same entry (Rust admits are a subset of twin admits). For every other frame and configuration, the decision and the admitting or deny entry are exactly equal. An integration test replays the corpus against the Rust gate. |
| R10 | **Transports and driver** (`rigpack-io`): transport traits for byte streams and for packets, with control transfers. Implementations: serial; USB bulk behind a feature; a fake transport with a virtual clock; transcript record and replay; error injection. The driver enforces the write rules: dry run by default; a live write needs an explicit flag; a full backup read before every write, stored in the folder the user names or in the product's default backup folder, which must accept files; refusal on a model, image-size or firmware mismatch; read-back and compare after the write. | A write without the live flag sends nothing. A live write whose backup folder does not accept files is refused before any frame. A read-back difference ends with the documented error. Each rule has a test with the fake radios. |
| R11 | **Synthetic packs** in `packs/`, with made-up facts and deterministic fixtures from `tools/make_fixtures.py`. `toyclone`: a serial block-clone radio with an ident handshake, block read and write with checksum and ack, a fixed-layout image, and live-memory get and set. `toypacket`: a packet radio over a USB-bulk-like transport with binary frames, a length and checksum header, an image with a directory of runtime-sized tables, UTF-16 names, and a transformed image on write. Both have fake radios. | Regenerating the fixtures reproduces every file byte for byte, and `MANIFEST.json` matches. Each pack passes R4 to R10. Between them, the two packs have a test for every row of the capability matrix (R19). |
| R12 | **Bindings**: Python (PyO3, abi3) and wasm/JS (wasm-bindgen) crates that a product instantiates with its packs. The API follows the kit's binding API schema: detect, check, info, export, build, diff, dump, regions, document to and from YAML, lookup, channels and settings get and set, port classification, machines. TypeScript types are generated from the schemas. Transports: WebSerial, Node serial, WebUSB, Web Bluetooth. | A test product with both synthetic packs builds a wheel and an npm package. The conformance harness runs over both. |
| R13 | **CLI shell** (`rigpack-cli`, a library): The CLI has the file subcommands, the radio subcommands, the `mcp` subcommand, the lookup subcommands `lookup`, `search`, `describe`, `version` and `link`, and the edit subcommands `channels` (list, get, set, delete) and `settings` (get, set). Edit subcommands write to a named file or to stdout and never change their input. `ports` shows the port class. The subcommands have jayt's exit codes and `--json`. A product sets the binary name and the packs, and a pack may add subcommands. | The test CLI runs every subcommand against the synthetic fixtures and fake radios. `write` without the live flag sends nothing. |
| R14 | **MCP shell**: the jayt tool groups (files, lookup, radio read, radio write) and tiers. `--read-only` is the default. The write tools need `--allow-write` and a plan token (`--backup-dir` is an optional override of the default backup folder). Packs may add tools in a declared tier. | A stdio test lists the tools per flag and proves that every write tool is refused before any frame reaches the transport without its preconditions. |
| R15 | **UI shell** (`packages/rigpack-ui`, Svelte): file open with findings first, channel grid, settings form generated from the dictionary, byte view coloured by region kind, diff view, export and import, read panel. The radio list and the read options come from pack descriptors, not from code. The products own their apps (web, Tauri). UI workstream (ADR 0030, ADR 0043): two shells over one session, the advanced shell by default and a simplified, task-oriented shell; the kit owns tokens, widgets, generic editors, feature screens, both shells and the session, and a product supplies navigation content, terms, specialist editors, task definitions, branding and the platform; a product themes the UI through the design tokens; the target is WCAG 2.2 AA, tested and never claimed as met; the advanced shell has the one write panel of the kit under ADR 0044 (a dry run, the typed model name and the live run with the expected plan; the core stays the only authority), the simplified shell has no write control, and restore, live get and live set stay out of the UI. | Component tests. An end-to-end test with the synthetic packs opens a fixture, edits one channel and one setting, exports, and gets the expected document. UI workstream criteria (ADR 0043): component tests per shell; an end-to-end edit flow in each shell; a shell switch that keeps edits, selection and undo history; a second theme through tokens only; a keyboard-only run. Write panel (ADR 0044): one refusal test per precondition of decision 7 in both tiers over the synthetic packs and fake radios (no live confirmation, stale plan, double submission, no usable folder, store failure, identity mismatch, gate refusal, disconnect, read-back difference, missing secret), and a Chromium case that writes over a fake radio, checks the digest and the backup order, and drops the plan after a document change. |
| R16 | **Tests and coverage**: jayt's two tiers (unit and integration) in every language. Every read, write and radio path has tests in both tiers. Floors: 90% line coverage for `rigpack-codec`, `rigpack-proto` and `rigpack-io`; 100% of the gate branches. | `tools/ci.sh --coverage` enforces the floors. `tools/ci.sh` (unit tier) finishes in under 5 minutes on a laptop. |
| R17 | **Releases**: semver tags signed by the owner; GitHub Releases; npm packages to GitHub Packages; Cargo consumers pin a tag. Every GitHub Action is pinned to a full commit SHA. | A tag builds every artefact. A CI job fails on an action that is not pinned to a SHA. `docs/RELEASING.md` describes the flow. |
| R18 | **Switchover support for jayt**: `docs/SWITCHOVER.md` lists jayt's frozen paths per layer and the steps to switch each layer. A layer's paths are frozen once the kit has seeded and caught up that layer (ADR 0010); paths of layers not seeded yet stay free. jayt gets the frozen-path list in its `AGENTS.md` and a `tools/ci.sh` check that fails on a commit that touches a frozen path without a `Kit-Port:` trailer. Those jayt changes are made in the jayt repository with the owner's go. | For each layer: jayt's full conformance suite and `tools/ci.sh --integration` pass with that layer from rigpack. Every fix in a frozen jayt path has a matching rigpack commit. |
| R19 | **Capability matrix** `docs/CAPABILITIES.md`: one row per mechanism that the radios of either product need, in generic words without radio names. Each row names the layer, the requirement, the milestone and a toy test. The rows are derived through delivery runs and their oracle desk, and checked by the factory's oracle checks (plus analysis runs where needed), ADR 0042. The row-to-oracle mapping lives in the oracle repositories. | Every row has a requirement and a milestone. At 1.0, every row has the status **covered** and a passing toy test. The milestone oracle check of ADR 0042 at each milestone finds no mechanism that is missing from the matrix. |
| R20 | **Secret fields**: a field or region marked secret in the dictionary is redacted in every export. A lossless export writes secrets to a separate secrets document. Import merges the secrets document, takes the secrets from a given original file, or refuses. Secrets never appear in logs, errors or findings. | Tests for the three import cases. A grep of every export, log and finding of the secret test fixtures finds no secret value. |
| R21 | **Table edits**: add, delete and reorder entries of a table, with every reference to them renumbered and derived values recomputed, as described by the dictionary (reference fields, sort rules, derived-field rules). | For each edit kind, a toy fixture edited through the API equals the expected fixture byte for byte. A reference that would dangle is refused with a finding. |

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
- At the end of every milestone, the factory's oracle checks run against the capability matrix, plus an analysis run per oracle where needed (ADR 0042, which replaces this part of ADR 0009). The result goes into `SPEC.notes.md` as pass/fail counts.
- Before 1.0, the coordinator reviews the schemas against the four protocol shapes of G4. The review uses written paper specs from public facts, and those paper specs are not committed.
