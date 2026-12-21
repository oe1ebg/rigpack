## Why

The requirements of rigpack lived in one file, `SPEC.md`, as 21 table rows (R1 to R21). A row held a rule and its acceptance test in free text. A row had no ID per rule, no scenario and no link to the tests that prove it. In rigpack "spec" already means the pack spec (`spec/`, `packs/*/spec`, `rigpack-spec`), so the name `SPEC.md` also caused confusion.

This change moves every requirement to OpenSpec. In the texts of this repository OpenSpec is called "the requirements". A folder in `openspec/specs/` is a capability. Each rule gets an ID `R<n>.<m>`, a SHALL sentence, at least one scenario with WHEN and THEN, and a `Tests:` line. `SPEC.md` is removed. Its other content (verdict, goals, context, design, constraints, glossary, risks, plan, build handoff) moves to `openspec/project.md`. The decision log `SPEC.notes.md` moves to `openspec/notes.md`. ADR 0051 "The requirements live in OpenSpec" records the decision.

## What Changes

- Add 21 capabilities with 185 requirements, one capability per old requirement R1 to R21. Each capability keeps its old number as the prefix of its IDs.
- Add `openspec/project.md`, the charter, from `SPEC.md` (all sections; the requirements table is now an index of the 21 capabilities).
- Move `SPEC.notes.md` to `openspec/notes.md`, content unchanged, plus one line for this change. The `merge=union` rule in `.gitattributes` follows.
- Remove `SPEC.md`.
- Update every text that named the two files: `AGENTS.md` (with a new section "Requirements (OpenSpec)"), `README.md`, `docs/SAFETY.md`, `docs/SWITCHOVER.md` and the tests in `tools/tests/`.
- Where the old text and the code differ, the requirement follows the code. The code does not change (see "Conflicts").
- Citations of the form "SPEC R16", "SPEC G3" and "SPEC K2" stay as they are. They name the specification in `openspec/`.

## Capabilities

### New Capabilities

- `repository-tooling` (R1)
- `seed` (R2)
- `kit-schemas` (R3)
- `field-codec` (R4)
- `lossless-documents` (R5)
- `check-framework` (R6)
- `pack-interface` (R7)
- `protocol-framework` (R8)
- `gate` (R9)
- `transports-driver` (R10)
- `synthetic-packs` (R11)
- `bindings` (R12)
- `cli-shell` (R13)
- `mcp-shell` (R14)
- `ui-shell` (R15)
- `tests-coverage` (R16)
- `releases` (R17)
- `switchover` (R18)
- `capability-matrix` (R19)
- `secret-fields` (R20)
- `table-edits` (R21)

### Modified Capabilities

None.

## Impact

- No code under `crates/`, `packages/`, `packs/`, `products/`, `conformance/` or `spec/` changes.
- `SPEC.md` is gone. The verdict and status line, the goals, the plan and the build handoff are in `openspec/project.md`. The decision log is `openspec/notes.md`.
- Tests in `tools/tests/` read the new files. Each test keeps its intent. The requirement rows they pinned are now the text of the capability files.
- Accepted ADRs still say `SPEC.md` and `SPEC.notes.md`. They are not edited (never edit an accepted ADR). The same holds for `CHANGELOG.md` and for the archived change.
- The factory descriptor `.archon/factory.json` is a protected path. It has no `spec_files` key, so the factory default (`SPEC.md`) applies until the owner changes it (see "Owner steps").
- The tooling (`just reqs`, `just reqs-validate`, `openspec/config.yaml`, `tools/tests/test_requirements.py`, ADR 0051 and the CI check) comes in a sibling change.

## Mapping of the old requirements

One row per sentence of the old text or of the old acceptance criterion. Where a requirement states a rule that the old row did not have, the row says "added" and names the source.

| Old text | Capability | Requirements |
| --- | --- | --- |
| R1 text s1: documents list | `repository-tooling` | R1.1 |
| R1 s1: Justfile, uv, pnpm, rust-toolchain.toml | `repository-tooling` | R1.2 |
| R1 s1: tools/ci.sh modes | `repository-tooling` | R1.3 |
| R1 s1: local pre-commit hooks | `repository-tooling` | R1.4 |
| R1 s2: hooks run every deny list of the local brief | `repository-tooling` | R1.5 |
| R1 s2: block radio files, vendor material, captures | `repository-tooling` | R1.6 |
| R1 Accept s1: ci.sh passes on a fresh clone | `repository-tooling` | R1.3 |
| R1 Accept s2: deny-list word / radio-file extension blocks | `repository-tooling` | R1.5, R1.6 |
| R1 Accept s3: ADR index check passes | `repository-tooling` | R1.7 |
| R2 s1: Seed per layer (ADR 0010) | `seed` | R2.1 |
| R2 s2: copy radio-neutral modules without history; layers and K-steps | `seed` | R2.1 |
| R2 s3: seed commit message and SEED.md record SHA and mapping | `seed` | R2.2 |
| R2 s4: SEED.md lists drift before freeze | `seed` | R2.3 |
| R2 s5: radio-specific code not copied | `seed` | R2.4 |
| R2 Accept s1: list of every seeded file with jayt source path | `seed` | R2.2 |
| R2 Accept s2: grep for radio model names finds only synthetic packs | `seed` | R2.4 |
| R3 text 1: Kit schemas in spec/schema/ (field dictionary, regions, document base, protocol, findings, binding API) | `kit-schemas` | R3.1 |
| R3 text 2a: generalised from jayt's schemas | `kit-schemas` | R3.1 |
| R3 text 2b: extension points for pack field types | `kit-schemas` | R3.2 |
| R3 text 2c: extension points for pack match kinds | `kit-schemas` | R3.3 |
| R3 text 3: Every schema is versioned | `kit-schemas` | R3.4 |
| R3 Accept 1: Every synthetic-pack dictionary validates | `kit-schemas` | R3.5 |
| R3 Accept 2: A schema change without a version bump fails spec_check | `kit-schemas` | R3.6 |
| R4 text 1: decode and encode records from a field dictionary | `field-codec` | R4.1 |
| R4 text 2a: integers 8 to 64 bits, both byte orders, signed and unsigned | `field-codec` | R4.2 |
| R4 text 2b: bits and flags; enums with raw fallback; bitmaps | `field-codec` | R4.3 |
| R4 text 2c: BCD in both orders | `field-codec` | R4.4 |
| R4 text 2d: scale and offset | `field-codec` | R4.5 |
| R4 text 2e: fixed-width text, four encodings, padding byte | `field-codec` | R4.6 |
| R4 text 2f: structs, counted arrays, unions, layout variants | `field-codec` | R4.7 |
| R4 text 3: Packs register extra field types through a trait | `field-codec` | R4.8 |
| R4 text 4: sizes and regions fixed or supplied at run time | `field-codec` | R4.9 |
| R4 Accept 1: Unit tests per type, both directions | `field-codec` | R4.1, R4.2, R4.3, R4.4, R4.5, R4.6, R4.7 (scenarios) |
| R4 Accept 2: Property test encode(decode(x)) == x | `field-codec` | R4.10 |
| R4 Accept 3: A pack-registered type round-trips | `field-codec` | R4.8 |
| R4 Accept 4: run-time record size decodes only fields that fit | `field-codec` | R4.9 |
| R5 text 1: file is a gap-free tiling of regions | `lossless-documents` | R5.1 |
| R5 text 2: undecoded bits kept as unknown_hex | `lossless-documents` | R5.2 |
| R5 text 3a: Documents are JSON values | `lossless-documents` | R5.3 |
| R5 text 3b: YAML conversion | `lossless-documents` | R5.4 |
| R5 text 3c: diff by meaning | `lossless-documents` | R5.5 |
| R5 text 3d: dump | `lossless-documents` | R5.6 |
| R5 text 3e: normalisation | `lossless-documents` | R5.7 |
| R5 Accept 1a: parse -> build byte-identical | `lossless-documents` | R5.8 |
| R5 Accept 1b: export(lossless) -> import -> build byte-identical | `lossless-documents` | R5.9 |
| R5 Accept 2: diff of two fixtures with one edit lists exactly that edit | `lossless-documents` | R5.5 (scenario) |
| R6 text 1: generic finding codes | `check-framework` | R6.1 |
| R6 text 2: Packs add rules with their own codes | `check-framework` | R6.2 |
| R6 text 3: Each finding has a code, an offset and a region | `check-framework` | R6.3; added: the path rule for a finding about a document (source: the `Finding` type in `rigpack-codec`) |
| R6 Accept 1: mutants produce the expected codes and offsets | `check-framework` | R6.4 |
| R7 text s1: a pack is a Rust crate that implements the pack traits | `pack-interface` | R7.1 |
| R7 text s2: supplies an id and display name | `pack-interface` | R7.2 |
| R7 text s2: its embedded spec (`include_str!`) | `pack-interface` | R7.3 |
| R7 text s2: content detection, container parse and build hooks | `pack-interface` | R7.4 |
| R7 text s2: extra field types, check rules | `pack-interface` | R7.5 |
| R7 text s2: protocol machines and gate matchers | `pack-interface` | R7.6 |
| R7 text s3: a product builds from a static list of packs | `pack-interface` | R7.7 |
| R7 Accept s1: no public API accepts a spec, pack or allowlist at run time | `pack-interface` | R7.8 |
| R7 Accept s2: two synthetic packs build into a test CLI without change | `pack-interface` | R7.9 |
| R8 text s1: `rigpack-proto`, sans-IO, no async, no I/O | `protocol-framework` | R8.1 |
| R8 text s1: `Machine` trait with start, feed, tick, disconnected | `protocol-framework` | R8.2 |
| R8 text s1: returning actions Send, Wait, Progress, SaveBackup, Done, Failed | `protocol-framework` | R8.3 |
| R8 text s1: plus transport settings | `protocol-framework` | R8.4 |
| R8 text s2: pluggable framers terminator, length-prefixed, fixed-size | `protocol-framework` | R8.5 |
| R8 text s3: block clone kind (plan from spec, hooks are code) | `protocol-framework` | R8.6 |
| R8 text s3: live memory kind (one command per item) | `protocol-framework` | R8.7 |
| R8 Accept s1: machines reproduce recorded frame sequences exactly | `protocol-framework` | R8.8 |
| R8 Accept s2: timeout, NAK, short answer, checksum error, disconnect end in the documented Failed reason | `protocol-framework` | R8.9 |
| R9 text 1: "Gate mechanism: the read path admits only the pack's `read_allowlist`, the write path its `write_set` plus the read path, `deny` wins as in jayt, and opt-ins are declared." | `gate` | R9.1 (read path), R9.2 (write path), R9.3 (deny wins), R9.4 (opt-ins declared) |
| R9 text 2: "Match kinds: literal, portable regex, and a structured matcher (...)" | `gate` | R9.5 |
| R9 text 3: "Packs may add matchers." | `gate` | R9.6 |
| R9 text 4: "Image-level write policy: before a write machine builds frames, rigpack checks the image change ..." | `gate` | R9.7 |
| R9 text 5: "A frame can reach a transport only as a value that the gate created." | `gate` | R9.8 |
| R9 accept 1: "For every synthetic pack, a test proves that every command outside the allowlist and every set form is refused ..." | `gate` | scenarios of R9.1 (command outside allowlist; set form on the read path) and R9.2 (set form outside `write_set`) |
| R9 accept 2: "An image change outside the writable ranges is refused before any frame is built." | `gate` | scenario of R9.7 |
| R9 accept 3: "100% branch coverage of the gate." | `gate` | R9.9 |
| R9 accept 4: "A repo-internal Python reference gate in `tools/` is driven only by ... and carries no command string of its own." | `gate` | R9.10 (driven only by the dictionary), R9.11 (no command string) |
| R9 accept 5: "A fixed-seed differential corpus ... is generated ... by `tools/make_fixtures.py` and listed in `MANIFEST.json`." | `gate` | R9.12 (generated), R9.13 (listed in the manifest) |
| R9 accept 6: "For every corpus frame and configuration whose decision rests on a pack refinement ... (Rust admits are a subset of twin admits)." | `gate` | R9.14 |
| R9 accept 7: "For every other frame and configuration, the decision and the admitting or deny entry are exactly equal." | `gate` | R9.15 |
| R9 accept 8: "An integration test replays the corpus against the Rust gate." | `gate` | R9.16 |
| R10 text 1: "Transports and driver (`rigpack-io`): transport traits for byte streams and for packets, with control transfers." | `transports-driver` | R10.1 |
| R10 text 2: "Implementations: serial; USB bulk behind a feature; a fake transport with a virtual clock; transcript record and replay; error injection." | `transports-driver` | R10.2 (serial), R10.3 (USB bulk behind a feature), R10.4 (fake, virtual clock), R10.5 (transcript record and replay), R10.6 (error injection) |
| R10 text 3: "The driver enforces the write rules: dry run by default; a live write needs an explicit flag; a full backup read before every write, stored in the folder the user names or in the product's default backup folder, which must accept files; refusal on a model, image-size or firmware mismatch; read-back and compare after the write." | `transports-driver` | R10.7 (dry run), R10.8 (explicit flag), R10.9 (full backup before every write), R10.10 (named or default backup folder), R10.11 (folder accepts files), R10.12 (mismatch refusal), R10.13 (read-back and compare) |
| R10 accept 1: "A write without the live flag sends nothing." | `transports-driver` | scenario of R10.7 (also reflected in the scenario of R10.8) |
| R10 accept 2: "A live write whose backup folder does not accept files is refused before any frame." | `transports-driver` | scenario of R10.11 |
| R10 accept 3: "A read-back difference ends with the documented error." | `transports-driver` | scenario of R10.13 |
| R10 accept 4: "Each rule has a test with the fake radios." | `transports-driver` | R10.14 |
| R11 text s1: packs in `packs/`, made-up facts | `synthetic-packs` | R11.1 |
| R11 text s1: deterministic fixtures from `tools/make_fixtures.py` | `synthetic-packs` | R11.2 |
| R11 text s2: toyclone serial block-clone, ident handshake, block read/write with checksum and ack | `synthetic-packs` | R11.4 |
| R11 text s2: toyclone fixed-layout image | `synthetic-packs` | R11.5 |
| R11 text s2: toyclone live-memory get and set | `synthetic-packs` | R11.6 |
| R11 text s3: toypacket packet radio, USB-bulk-like transport, binary frames, length and checksum header | `synthetic-packs` | R11.7 |
| R11 text s3: toypacket image with directory of runtime-sized tables, UTF-16 names | `synthetic-packs` | R11.8 |
| R11 text s3: toypacket transformed image on write | `synthetic-packs` | R11.9 |
| R11 text s4: both have fake radios | `synthetic-packs` | R11.10 |
| R11 Accept s1: regenerating reproduces every file byte for byte | `synthetic-packs` | R11.2 |
| R11 Accept s1: `MANIFEST.json` matches | `synthetic-packs` | R11.3 |
| R11 Accept s2: each pack passes R4 to R10 | `synthetic-packs` | R11.11 |
| R11 Accept s3: a test for every row of the capability matrix (R19) | `synthetic-packs` | R11.12 |
| R12 text s1: Python (PyO3, abi3) and wasm/JS (wasm-bindgen) crates that a product instantiates with its packs | `bindings` | R12.1, R12.2, R12.3; added: a binding loads no pack at run time (source: `AGENTS.md`, "rigpack holds no radio facts") |
| R12 text s2: The API follows the kit's binding API schema: detect ... machines | `bindings` | R12.4 (file functions), R12.5 (lookup, channels and settings get and set), R12.6 (port classification), R12.7 (machines); added: a port class is a hint and never a permission (source: `docs/SAFETY.md`) |
| R12 text s3: TypeScript types are generated from the schemas | `bindings` | R12.8 |
| R12 text s4: Transports: WebSerial, Node serial, WebUSB, Web Bluetooth | `bindings` | R12.9 |
| R12 Accept s1: A test product with both synthetic packs builds a wheel and an npm package | `bindings` | R12.10 |
| R12 Accept s2: The conformance harness runs over both | `bindings` | R12.11 |
| R13 header: `rigpack-cli`, a library | `cli-shell` | R13.1 |
| R13 text s1: The CLI has the file subcommands, the radio subcommands, the `mcp` subcommand | `cli-shell` | R13.3 |
| R13 text s1 (cont.): the lookup subcommands ... | `cli-shell` | R13.4 |
| R13 text s1 (cont.): the edit subcommands `channels` ... `settings` | `cli-shell` | R13.5 |
| R13 text s2: Edit subcommands write to a named file or to stdout and never change their input | `cli-shell` | R13.6 |
| R13 text s3: `ports` shows the port class | `cli-shell` | R13.7; added: a port class is a hint and never a permission (source: `docs/SAFETY.md`) |
| R13 text s4: jayt's exit codes and `--json` | `cli-shell` | R13.8 (exit codes), R13.9 (`--json`); added: the exit code numbers (source: the exit code constants of `rigpack-cli`) |
| R13 text s5: A product sets the binary name and the packs | `cli-shell` | R13.1 |
| R13 text s5 (cont.): a pack may add subcommands | `cli-shell` | R13.2 |
| R13 Accept s1: The test CLI runs every subcommand against the synthetic fixtures and fake radios | `cli-shell` | R13.10 (also scenarios of R13.3) |
| R13 Accept s2: `write` without the live flag sends nothing | `cli-shell` | R13.11 |
| R14 text s1: the jayt tool groups (files, lookup, radio read, radio write) and tiers | `mcp-shell` | R14.1 (groups), R14.2 (tiers); added: a tool description starts with its tier, and the tool tables hold exactly the tools of their tier (source: ADR 0021) |
| R14 text s2: `--read-only` is the default | `mcp-shell` | R14.3 |
| R14 text s3: The write tools need `--allow-write` and a plan token | `mcp-shell` | R14.4 (`--allow-write`), R14.5 (plan token); added: the exit 2 on a bad flag set (source: the flag handling of the MCP subcommand in `rigpack-cli`); added: a plan token comes from a dry run, is used once and expires (source: ADR 0021) |
| R14 text s3 (parenthesis): `--backup-dir` is an optional override of the default backup folder | `mcp-shell` | R14.6 |
| R14 text s4: Packs may add tools in a declared tier | `mcp-shell` | R14.7; added: what a read-only tool and a write-tier tool of a pack may be (source: ADR 0021) |
| R14 Accept s1: A stdio test lists the tools per flag | `mcp-shell` | R14.8 |
| R14 Accept s2: proves that every write tool is refused before any frame reaches the transport without its preconditions | `mcp-shell` | R14.9 |
| R15 text s1: UI shell (packages/rigpack-ui, Svelte): file open with findings first | `ui-shell` | R15.1 |
| R15 s1: channel grid | `ui-shell` | R15.2 |
| R15 s1: settings form generated from the dictionary | `ui-shell` | R15.3 |
| R15 s1: byte view coloured by region kind | `ui-shell` | R15.4 |
| R15 s1: diff view | `ui-shell` | R15.5 |
| R15 s1: export and import | `ui-shell` | R15.6 |
| R15 s1: read panel | `ui-shell` | R15.7 |
| R15 s2: radio list and read options from pack descriptors | `ui-shell` | R15.8 |
| R15 s3: products own their apps (web, Tauri) | `ui-shell` | R15.9 |
| R15 s4 part: two shells, advanced by default, simplified | `ui-shell` | R15.10 |
| R15 s4 part: kit owns ...; product supplies ... | `ui-shell` | R15.11 |
| R15 s4 part: product themes through tokens | `ui-shell` | R15.12 |
| R15 s4 part: WCAG 2.2 AA target | `ui-shell` | R15.13 |
| R15 s4 part: one write panel under ADR 0044 | `ui-shell` | R15.14, R15.15 |
| R15 s4 part: simplified shell has no write control | `ui-shell` | R15.16 |
| R15 s4 part: restore, live get, live set out of UI | `ui-shell` | R15.17 |
| R15 Accept s1: component tests | `ui-shell` | scenarios of R15.10 (component tests per shell) and Tests lines |
| R15 Accept s2: e2e opens fixture, edits channel and setting, exports | `ui-shell` | R15.18 |
| R15 Accept s3: ADR 0043 criteria: component tests per shell, e2e edit flow per shell | `ui-shell` | R15.10 (scenario) |
| R15 Accept s3: shell switch keeps edits, selection, undo | `ui-shell` | R15.10 (scenario) |
| R15 Accept s3: second theme through tokens only | `ui-shell` | R15.12 |
| R15 Accept s3: keyboard-only run | `ui-shell` | R15.13 |
| R15 Accept s4: ADR 0044 one refusal test per precondition (10 listed) | `ui-shell` | R15.19 |
| R15 Accept s4: Chromium case writes, digest, backup order, plan dropped | `ui-shell` | R15.20 |
| R16 s1: jayt's two tiers in every language | `tests-coverage` | R16.1 |
| R16 s2: every read, write, radio path tested in both tiers | `tests-coverage` | R16.2 |
| R16 s3: 90% line floors codec, proto, io | `tests-coverage` | R16.3 |
| R16 s3: 100% of gate branches | `tests-coverage` | R16.4 |
| R16 Accept s1: ci.sh --coverage enforces floors | `tests-coverage` | R16.3, R16.4 |
| R16 Accept s2: unit tier under 5 minutes | `tests-coverage` | R16.5 |
| R17 s1: semver tags signed by owner | `releases` | R17.1 |
| R17 s1: GitHub Releases | `releases` | R17.2 |
| R17 s1: npm packages to GitHub Packages; Cargo pins a tag | `releases` | R17.4 |
| R17 s2: every Action pinned to a SHA | `releases` | R17.5 |
| R17 Accept s1: a tag builds every artefact | `releases` | R17.3 |
| R17 Accept s2: CI job fails on unpinned action | `releases` | R17.5 |
| R17 Accept s3: docs/RELEASING.md describes flow | `releases` | R17.6 |
| R18 s1: docs/SWITCHOVER.md lists frozen paths, steps | `switchover` | R18.1 |
| R18 s2: layer frozen once seeded and caught up; others free | `switchover` | R18.2 |
| R18 s3: jayt gets list in AGENTS.md and ci.sh check on Kit-Port | `switchover` | R18.3 |
| R18 s4: jayt changes made in jayt with owner's go | `switchover` | R18.3 |
| R18 Accept s1: per layer jayt conformance and ci.sh --integration pass | `switchover` | R18.4 |
| R18 Accept s2: every frozen-path fix has a rigpack commit | `switchover` | R18.5; added: the `pending` trailer (source: `docs/SWITCHOVER.md`) |
| R19 s1: matrix, one row per mechanism, generic words | `capability-matrix` | R19.1 |
| R19 s2: row names layer, requirement, milestone, toy test | `capability-matrix` | R19.2 |
| R19 s3: rows derived via delivery runs, oracle desk, factory checks, ADR 0042 | `capability-matrix` | R19.3 |
| R19 s4: row-to-oracle mapping lives in oracle repos | `capability-matrix` | R19.3 |
| R19 Accept s1: every row has requirement and milestone | `capability-matrix` | R19.4 |
| R19 Accept s2: at 1.0 every row covered with passing toy test | `capability-matrix` | R19.5 |
| R19 Accept s3: milestone oracle check finds nothing missing | `capability-matrix` | R19.6 |
| R20 text 1: secret field or region is redacted in every export | `secret-fields` | R20.1 |
| R20 text 2: lossless export writes a separate secrets document | `secret-fields` | R20.2 |
| R20 text 3a: Import merges the secrets document | `secret-fields` | R20.3 |
| R20 text 3b: takes the secrets from a given original file | `secret-fields` | R20.4 |
| R20 text 3c: or refuses | `secret-fields` | R20.5 |
| R20 text 4: Secrets never appear in logs, errors or findings | `secret-fields` | R20.6 |
| R20 Accept 1: Tests for the three import cases | `secret-fields` | R20.3, R20.4, R20.5 (scenarios) |
| R20 Accept 2: grep of every export, log and finding finds no secret | `secret-fields` | R20.6 (scenario), R20.1 |
| R21 text 1a: add, delete and reorder entries of a table | `table-edits` | R21.1 |
| R21 text 1b: every reference renumbered | `table-edits` | R21.2 |
| R21 text 1c: derived values recomputed | `table-edits` | R21.3 |
| R21 text 1d: as described by the dictionary (sort rules) | `table-edits` | R21.4 |
| R21 Accept 1: each edit kind, toy fixture equals expected, byte for byte | `table-edits` | R21.5 |
| R21 Accept 2: a dangling reference is refused with a finding | `table-edits` | R21.6 |

## Conflicts

Where the old text and the code differ, the requirement follows the code. The code is not changed.

| Requirement | Old text | Behaviour of the code |
| --- | --- | --- |
| R6 | "generic finding codes (`structure`, `unknown-bytes`, `known-undecoded`, `value`, `unknown-version`, `round-trip`)" | `check::codes::ALL` lists 13 generic codes: also `unverified-model`, `unknown-model`, `dangling-reference`, `ineligible-target`, `table-full`, `min-live`, `min-members` (and `field-not-editable`, edit API only). R6.1 lists only the six of the row. |
| R6 | "Each finding has a code, an offset and a region" | `Finding.offset` is optional: a finding about a document has no offset and a `path` instead. R6.3 states this. |
| R21 | "add, delete and reorder entries ... every reference ... renumbered" | The delete policy per reference is `refuse`, `clear`, `drop`, `gap` or `fallback`. A delete usually clears a reference, it does not refuse. The edit API also has duplicate, set and set-many, not named in the row. |
| R21 | "A reference that would dangle is refused with a finding" | Holds for a set of a reference (`dangling-reference`) and for min-live, min-members, table-full, ineligible-target. A delete that clears a reference by policy is not refused. |
| R4 | "scale and offset" | The dictionary key is `bias`. The code also has half-step and zero-special values, an ASCII char map and a hex fallback for text that is not text, none named in the row. |
| R20 | "Import merges ..., takes the secrets from a given original file, or refuses" | A document that holds a secret in clear (no marker) imports without a source (test `a_secret_in_clear_in_a_document_imports_without_a_source`). Not in the row, not in the spec files. |
| R20 | "never appear in logs" | No codec test searches a log. The per-run secret of ADR 0040 is tested in `crates/rigpack-cli/tests/integration/secret.rs` (not linked from R20.6). |
| R7 | A pack "supplies ... protocol machines and gate matchers" through the pack traits | The `Pack` trait (`rigpack-codec`) holds only the file side (id, name, spec, formats, field types, check rules, options). Protocol machines and gate matchers come through other traits in `rigpack-proto`: `BlockHooks`, `ItemHooks`, `GatePack`, `DriverPack`. docs/PACKS.md says so. |
| R7 | "no public API accepts a spec, a pack or an allowlist at run time" shown by a test | No single test covers this. `nothing_is_loaded_at_run_time` in `crates/rigpack-cli/src/tests.rs` scans only `rigpack-cli` sources and skips `backup_dir.rs` and `secret.rs`, which read environment variables (backup folder, `--secret-env NAME`; not a spec, pack or allowlist). |
| R8 | Reasons: timeout, NAK, short answer, checksum error, disconnect | The code has seven `Reason` codes: also `unexpected-answer` and `image-size`. The integration test pins the five and also two `timeout` sequences (six error sequences). |
| R8 | "The synthetic packs' machines reproduce their recorded frame sequences" | `crates/rigpack-proto/tests/integration/main.rs` replays only the toyclone sequences; the toypacket machines are tested in `packs/toypacket/tests/integration/radio.rs`. |
| R8 | Framers: terminator, length-prefixed, fixed-size | The code also has a padded framer (idle gap, padding) as a variant of the length-prefixed kind; the text does not name it. |
| R8 | Actions list | The code also has `Configure` (the transport settings) and `Serve`; the text names transport settings only in general. |
| R11 | "Each pack passes R4 to R10"; "a test for every row of the capability matrix" | No test checks these two statements as such. `tools/check_capability_matrix.py` checks a need list against the matrix status values; it does not run the named toy tests. |
| R9.3 | "`deny` wins" | Deny wins unless every admitting entry is in the deny entry's `except` list (SAFETY invariant 1; `deny_wins_and_is_lifted_only_when_every_admitter_is_excepted` in `crates/rigpack-proto/src/tests/gate.rs`). A USB vendor deny entry always wins (no `except`). |
| R9.1, R9.2 | "the read path admits only the pack's `read_allowlist`, the write path its `write_set` plus the read path" | The gate also admits from other compiled-in lists: `credential_allowlist` (unlock and re-lock frames, only in a gate built with the per-run secret, ADR 0040) and the USB `vendor_control` table (ADR 0015). Only enabled entries admit (opt-ins, targets, session bounds narrow). |
| R9.6 | "Packs may add matchers." | ADR 0012 rejected pack matchers that admit frames by themselves (option 2) and chose pack refinements (option 3): a named compiled-in predicate ANDed with the entry's kit matcher, which can only narrow; not allowed in deny entries. SAFETY: "A pack refinement can only narrow an entry". |
| R9.9 | "100% branch coverage of the gate." | `tools/coverage_floors.json`: the Rust gate (`crates/rigpack-proto/src/gate/*.rs`) and the write policy have 100% line and region coverage (not branch); the Python twin `tools/protocol_gate.py` has 100% branch. SAFETY invariant 10 says the same. |
| R9.10 | twin "driven only by a synthetic pack's protocol dictionary (`read_allowlist`, `write_set`, `deny`, `opt_ins`)" | The twin also reads the layouts, the image policy, the `vendor_control` table, `request_framing` and the credential section of the same dictionary (`tools/tests/test_protocol_gate.py`). It implements no refinement. Not a contradiction of "only the dictionary", but the list of four is incomplete. |
| R9.12-R9.16 | one corpus | There are three corpora: `conformance/toyclone/gate/corpus.json`, `conformance/toyclone/gate/vendor_corpus.json` (exact equality, no subset case) and `conformance/toypacket/gate/corpus.json`; all three are in `MANIFEST.json`. The toyclone corpus is replayed by the pack's integration tier (`packs/toyclone/tests/integration/main.rs`), not by `crates/rigpack-proto/tests/integration` (whose header comment says so; `tools/make_fixtures.py` line ~1939 still says the corpus is replayed in `crates/rigpack-proto/tests/integration`). |
| R10.1 | "with control transfers" | No public API takes the raw fields of a control transfer. A transport takes typed `Control` values and only `GatedVendorRequest` values that the gate created (ADR 0015, SAFETY invariant 1). |
| R10.2 | list of implementations | The code also has Bluetooth transports (ADR 0037, 0038) not in the R10 list. Row incomplete, no contradiction. |
| R10.10, R10.11 | "The driver enforces ... stored in the folder the user names or in the product's default backup folder, which must accept files"; accept: "refused before any frame" | The driver checks only that the backup directory is given and exists (`backup-dir-missing`, `crates/rigpack-io/src/driver/flow.rs`). The default folder (`default_backup_dir`) is resolved and the accept-files probe (`crates/rigpack-cli/src/backup_dir.rs`, write and remove a probe file) is done by the shells. An existing folder that does not accept files, given to the driver directly, fails with `backup-io` when the backup is saved, after the backup read frames (`a_backup_file_that_cannot_be_written_stops_the_run`), so "before any frame" holds through the shells, not in the driver. |
| R10.12 | "refusal on a model, image-size or firmware mismatch" | A model mismatch is not always refused: a difference only in pack-declared variant fields is written when the operator confirms it (ADR 0027, `--confirm-variant`), and declared `model_compatibility` pairs are written as is or converted (SAFETY invariant 6, P45). The driver also refuses more: `model-unverified`, `model-unknown`, `model-write-not-allowed`, `firmware-below-minimum`, `backup-unknown`. |
| R10.13 | "read-back and compare after the write"; "A read-back difference ends with the documented error." | The compare leaves out the layout's volatile ranges and pack-declared per-bit masks and commit-rewritten ranges (SAFETY invariant 7, ADR 0032, ADR 0039). A live set reads back on a fresh read-path session, except the link item, which gets no read-back (ADR 0017). |
| R13.5 | edit subcommands `channels` (list, get, set, delete) | `channels` also has add, duplicate, move and set-many (`crates/rigpack-cli/src/edit_cmd.rs`). The requirement keeps the old list and says the code has more. |
| R12.7 | "machines" is part of the API | `binding_api.json` (`machines`) and AGENTS.md say no binding exports a raw protocol machine; the "machines" are the session object (`start`, `step`). Python tests assert no machine and no function takes frames. |
| R12.1, R12.2 | Binding API lists "lookup, channels and settings get and set" | Bindings also have radio functions (identify, read, write, restore in Python, no restore in wasm/JS), capture functions, schema and validate. SPEC.md does not list them; no requirement here covers them (they belong to other rows or to ADRs). |
| R12.9 | transports of the binding | Python has no transport list; the four transports are in the JS package only. |
| R14.1 | tool groups: files, lookup, radio read, radio write | The code also has doc tools (document edit tools) and extension tools, and a `radio_restore_plan` and `radio_restore` pair in the write tier. |
| R14.4 | `--allow-write` | The server also refuses `--allow-operate` and `--read-only` together with `--allow-write` (exit 2). Not in the row. |
| R13.8 | jayt's exit codes | The code defines 0 ok, 1 failed, 2 usage, 3 written different, 4 refused. The row does not list the numbers; the list in R13.8 comes from `rigpack_cli` constants. |
| R17 | npm packages to GitHub Packages | ADR 0029: met by products, not rigpack; rigpack publishes nothing (docs/RELEASING.md). R17.4 says products publish, kit publishes no package. |
| R17 | A tag builds every artefact | Release workflow is staged in tools/release/release.yml and a copy exists in .github/workflows/release.yml; docs/RELEASING.md (State of the workflow) says the staged text was awaiting a copy. Not re-checked against the live file. Artefacts are workflow artifacts of the test product, not release assets. |
| R16 | 100% of the gate branches | tools/coverage_floors.json uses 100% lines and regions for the gate files and 100% branch only for tools/protocol_gate.py; no per-branch measure for Rust. |
| R16 | unit tier under 5 minutes | No test or check measures it. |
| R16 | floors for codec, proto, io only | Floors exist for more groups (spec, usb, serial, toypacket, wasm, js, ui, testkit python). Not a contradiction. |
| R18 | jayt gets list, ci.sh check | Done in the jayt repository; rigpack has no check of it (R18.3, R18.4 are "no test"). docs/SWITCHOVER.md describes tools/kit_frozen_paths.json and tools/check_kit_port.py of jayt. |
| R15 | read panel, "UI is read only" history | Row already updated for ADR 0044; matches write panel behaviour. |
| R15 | Accept "Component tests" | Tests live in packages/rigpack-ui/tests/{unit,integration,e2e} (names are not *.test.ts next to src). |
| R1 | docs/ARCHITECTURE.md ... "as in jayt" | Fine. The Justfile `hooks` recipe is `just hooks` (AGENTS.md); hook ids: deny-list, secret-scan, action-pins, adr-index, spec-check, fixtures, no-radio-data. Secret scan skips when betterleaks is missing. |
| R2 | seed commit message records the SHA | Not checkable now (history); docs/SEED.md records it. R2.2 tests only SEED.md. |

## Owner steps

1. Accept ADR 0051 "The requirements live in OpenSpec".
2. Review every R9.x and R10.x row of the mapping word by word. They are the gate and driver wording and they are safety rules.
3. Decide R9.6 "Packs may add matchers" against ADR 0012. ADR 0012 chose pack refinements, which only narrow a kit matcher and are not allowed in deny entries. The old text says packs may add matchers. The requirement keeps the old wording until you decide.
4. Change `.archon/factory.json` (protected path, owner only). Before the next factory run after this change is on main, set `"spec_files": ["openspec/project.md", "openspec/specs/*/spec.md"]` and `"requirement_pattern": "[RGK][0-9]+(?:\\.[0-9]+)?[a-z]?"`.
5. Check `.github/**` and `.pre-commit-config.yaml` for any mention of `SPEC.md` or `SPEC.notes.md`. This change found no mention of either file name there. It found only citations of the form "SPEC R16" and "SPEC R17" in `.github/pull_request_template.md`, `.github/workflows/ci.yml` and `.github/workflows/release.yml`. They stay valid. `.archon/factory.json` has no `spec_files` key today, so the factory default (`SPEC.md`) applies until step 4 is done.
