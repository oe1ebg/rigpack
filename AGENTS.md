# AGENTS.md

Guidance for AI coding agents (Claude Code and others) working in this repository.

## What this is

rigpack is a radio-neutral library and shell kit. Products (jayt for Yaesu, a later Hytera product) add
radios to it as compile-time **packs**. rigpack supplies the field codec, lossless documents, check framework,
protocol machines, the safety gate mechanism, transports, bindings, a CLI, an MCP server and a UI.

`openspec/project.md` is the authority for scope, milestones and what the builder may decide alone. Read it before you
start. The requirements (R1-R21) are the capabilities in `openspec/specs/`: each rule has an ID `R<n>.<m>`, scenarios
and a `Tests:` line. `openspec/notes.md` is the decision log: append to it, never rewrite history. A citation such as
"SPEC R9" names requirement R9 of the specification in `openspec/`.

## Repository layout (see `docs/ARCHITECTURE.md`; project status is the verdict line of `openspec/project.md`)

```
spec/            schemas (spec/schema/) and docs generator
conformance/     synthetic fixtures and fake-radio transcripts shared by every implementation
crates/          Rust workspace: rigpack-spec, rigpack-codec (with the sans-IO lookup module: dict_lookup, dict_search, spec_version, command_describe; ADR 0031; the `apply` module, `Kit::apply`, ADR 0053; and `doc_schema`, the generated document schema and the validation of an export, ADR 0033 WP6), rigpack-proto (with the sans-IO link module: the port rules, `classify_ports`, `link_settings`; ADR 0031 step 2), rigpack-io, rigpack-cli, rigpack-py (the file API, the lookup and link functions and the ten edit functions, the radio functions `ports`, `identify`, `read` (with `mode`, also `prepared`), `read_diagnostic`, `read_record`, `device_info`, `files_list`, `files_export`, `write` and `restore`, and the pcapng functions `capture_export` and `capture_import`, which are not binding-dictionary functions; `write` takes `confirm_variant`, `allow_unverified`, `clone`, `allow_secret_change`, `operator_values`, `host_name`, `adapter_address` and `expected_plan` (ADR 0044 S2); `read` and `write` also take `secret` or `secret_env` (the per-run secret of ADR 0040 WP-A4, never through the arguments); `restore` takes `allow_unverified` and `operator_values`),
                 rigpack-wasm (the file API, the ten edit functions, the four lookup functions and the two link functions `classifyPorts` and `linkSettings` (ADR 0031 step 2), plus access to a radio through the session core of rigpack-io: identify, read and write, with the write options `confirmVariant`, `allowUnverified`, `clone`, `allowSecretChange`, `operatorValues`, `hostName`, `adapterAddress` and `expectedPlan`, the read `mode` and, for both, the per-run `secret`; no restore run, no live get or set), and rigpack-conformance (dev-only, never published). rigpack-cli has the file subcommands, the lookup subcommands (lookup, search, describe, version, link), the document schema subcommands (schema, validate), the edit subcommands (channels with the actions list, get, set, delete, add, duplicate, move and set-many; settings) and
                 the radio subcommands ports, identify, read (with `--mode` and `--wire-log`), read-diagnostic (`--region`, `--backup-dir`), read-record (`--id`, `--sub`), device-info (`--include-private`, `--wire-log`; the declared device-info list of P47, private entries left out unless asked), files (`list`, `export` with `--entry` and `--out-dir`; the session is read-only, `delete` and `write` are refused), write (with `--confirm-variant`, `--allow-unverified`, `--clone`, `--allow-secret-change`, repeatable `--operator-value KEY=VALUE`, `--host-name`, `--adapter-address` and `--expected-plan DIGEST` (ADR 0044 S2); `read` and `write` also take one secret source per run, `--secret-prompt`, `--secret-stdin` or `--secret-env NAME`, with no value option, no default variable and no file), restore (a file, `--radio`, repeatable `--set KEY=VALUE`, repeatable `--operator-value KEY=VALUE` (P52), `--live`, `--backup-dir`, `--allow-unverified`, `--host-name`, `--adapter-address`, `--wire-log`; a `--port` is never picked) and report (R13.12: one support report file, `report FILE --out OUT` or `report --radio ID --out OUT` with `--model`, `--port`, `--backup-dir`, `--force` and the secret sources of `read`; schema `support_report`; the report holds the pack id and spec_version, the kit version, the identity and model status, the public device-info entries, the check findings without texts, the unseen undecoded ranges, the unexplained frames and the exchange log, and no frame bytes, secrets, private device-info values, message texts or decoded values; a failed session still writes it, with the failure and the null parts; `--json` prints source and output only) and capture decode, capture import and capture export (pcapng, P50), the `observe` line of the `--capture` file (R13.13: a packet of an observed USB endpoint, skipped by replay and `capture decode`), and the mcp subcommand (the MCP server, with the lookup group, the doc tools and the read tools `radio_read_diagnostic`, `radio_read_record`, `radio_device_info` (with `include_private`), `radio_files_list` and `radio_files_export` in the read-only tier; the file tier has the tools `capture_export` and `capture_import`; the write tier has the tools `radio_restore_plan` and `radio_restore` and the write-plan options `confirm_variant`, `allow_unverified`, `clone`, `host_name` and `adapter_address`; `operator_values` on `radio_write_plan` and `radio_restore_plan`; the MCP server takes no secret and refuses a read, write or restore whose identity has a required unlock slot)
packages/        pnpm workspace: rigpack-js (the module is handed over once by the product through `initRigpack(glue, source?)`; a product installs the package as a pnpm git dependency at the kit commit, ADR 0036; the file API, the ten edit functions, the four lookup functions (`dictLookup`, `dictSearch`, `specVersion`, `commandDescribe`) and the two link functions (`classifyPorts`, `linkSettings`), plus identify, read (with `mode`) and write (with `confirmVariant`, `allowUnverified`, `clone`, `allowSecretChange`, `operatorValues`, `hostName`, `adapterAddress` and `expectedPlan`) over the session core, with the transports `nodeSerial`, `webSerial`, `webUsb` and `webBluetooth` (ADR 0038); no restore run, no live get or set); rigpack-ui (the UI shell: Svelte over logic modules, with two runtime dependencies, the SVAR grid `@svar-ui/svelte-grid` and the SVAR core `@svar-ui/svelte-core`, for the channel editor of the advanced shell (ADR 0045, `docs/UI-EDITOR.md`); source-exported with the exports `.`, `./logic` and `./tokens.css` (the `--rp-` design tokens), the `App` and the advanced shell over a Svelte-free shared UI state; the API object has an optional `write` and the Platform an optional `requestBackup` (a backup folder the user chooses), and only the advanced shell has the one write panel of the kit (dry run, typed model name, live run with `expectedPlan`; no restore, live get or live set; ADR 0044), a simplified shell with a landing page and guided tasks from the product (no write, restore, live get or live set), a shell switch over the one UI state and an optional host interface for recent files and preferences; with an e2e test in Chromium over a harness page (Playwright); the advanced shell takes the optional mount options `navigation` (typed product entries for a list or a product view) and `views` (product views with `session`, `api` and `platform` props), described in `docs/PRODUCT-UI.md`; the npm tarball of the test product is `pnpm pack` of rigpack-js built from `products/testkit/wasm` (ADR 0029))
packs/           synthetic packs: toyclone, toypacket (with its Bluetooth-only variant toypacketble, wasm test product only)
examples/        product/: a worked example of a pack (toyexample) and a product in the shape of their own repository, outside the kit workspace (git dependencies at one tag, its own fixture generator); an integration test builds it
products/        testkit/py: the test product's Python wheel; testkit/wasm: its WebAssembly crate (never released);
                 testkit/cli: its CLI and MCP binary rigpack-testkit (never released); the npm tarball of the test product is `packages/rigpack-js` built from `products/testkit/wasm` (ADR 0029), there is no separate testkit npm package
tools/           repo-internal scripts and their tests; tools/release/ holds the staged release workflow (ADR 0029)
openspec/        the requirements: project.md (charter), specs/ (21 capabilities), changes/, notes.md (decision log)
docs/            ARCHITECTURE, SAFETY, DEVELOPMENT, PACKS, adr/
```

Export and import take pack options (ADR 0047): CLI `export` and `import` with repeatable `--option NAME=VALUE`; MCP
`file_export` and `file_import`, the Python `export` and `build` and the JS `exportDocument` and `build` with `options`.

The `machines` section of `spec/dictionary/binding_api.json` describes the session object of the session core
(`start` and `step` of the wasm/JS `Session`); no binding exports a raw protocol machine, because that would be a second
loop. `command_describe` shows gate verdicts through the read-only `Gate::explain` (empty session, no gated frame), by
one generic function in `rigpack-io` (`explain.rs`) that the radio entries store.

## Commands

- Runbook: `just` lists the recipes. They are thin wrappers over `tools/`, `cargo` and `pnpm`. Put logic in `tools/`.
- Tests: `tools/ci.sh` runs the unit tier (what CI runs on every PR: Ubuntu and Windows). `tools/ci.sh --integration` adds the integration tier. `tools/ci.sh --coverage` enforces the floors. Steps for components that do not exist yet are skipped.
- Tool tests: `uv run --group dev pytest tools/tests -q`.
- Python tooling is **uv only**. Never `pip install` into the system Python.
- Rust: stable toolchain from `rust-toolchain.toml`, `cargo test --workspace`, `cargo clippy --workspace -- -D warnings`, `cargo fmt --check`.
- JavaScript (from K3): `pnpm install`, `pnpm -r build`, `pnpm -r test`.
- Setup and pinned dev tools: `docs/DEVELOPMENT.md` and `tools/build_deps.json`. Never vendor third-party code.
- Hooks: `just hooks` installs local pre-commit hooks. Never bypass them with `--no-verify`.

## Working rules

### Spec first, code second

- "Spec" in rigpack means the pack spec (`spec/`, `packs/*/spec`, `rigpack-spec`, `tools/spec_check.py`, `just spec`). OpenSpec is called "the requirements", and a folder in `openspec/specs/` is a capability.
- Every schema, byte layout, enum, unit and protocol command is defined **once**. Code loads or embeds it. It never carries a second copy of a table.
- Semantic checks of a pack's dictionaries (keys, references, tiling, field types, check rules, protocol and gate rules) live once, in the Rust loaders. `tools/spec_check.py` checks schema validity, `schema_version` compatibility and the schema versions.
- A change that bumps a schema version also changes the files that pin the versions: `spec/schema/versions.json` (the pinned schema versions and their sha256s), the generated `conformance/*/lookup/spec_version.json` (regenerate them, never edit by hand), `crates/rigpack-spec/src/schema.rs` (definition counts and sample results) and `tools/tests/test_spec_check.py`. List them in the affected paths of such a change.
- Evidence marks on every pack spec statement: **[C]** confirmed, **[E]** empirical, **[?]** guess. Promote only with evidence.
- Lossless: `parse -> build` and `export(lossless) -> import -> build` are byte-identical for every fixture.

### Requirements (OpenSpec)

- The requirements live in `openspec/specs/<capability>/spec.md`. Read the capability before you change its behaviour: `just reqs list --specs`, `just reqs show <capability>`.
- A change to behaviour that a requirement states starts with a change folder `openspec/changes/<issue>-<slug>/`. It holds a proposal, delta specs (`## ADDED|MODIFIED|REMOVED|RENAMED Requirements`), tasks, and a design that links an ADR when the change makes a decision. A MODIFIED requirement repeats the whole requirement with all its scenarios.
- Implement the change, add the tests that the scenarios need and tick the tasks. Then run `just reqs-validate` and `just reqs archive <name> --yes` in the same pull request, so main never holds an active change.
- A refactor, a tooling change, a CI change or a docs change needs no change folder.
- A requirement has an ID `R<n>.<m>` that is never renumbered, a sentence with SHALL, at least one scenario with WHEN and THEN, and one `Tests:` line.
- A change to R9 or R10 (gate, transports, driver) needs the owner.
- When the code and a requirement disagree, stop and say so. Do not pick one silently.

### rigpack holds no radio facts

- No model name, magic byte, command, layout, file signature or menu data of a real radio is allowed in this repository. Only the synthetic packs (`toyclone`, `toypacket`) carry made-up facts.
- Packs are Rust crates linked at compile time. Nothing is loaded at run time: no pack, spec or allowlist comes from a file, an environment variable, a configuration or an MCP client.
- Real-radio signatures for the data check go through the documented hook (`RIGPACK_EXTRA_SIGNATURES` or git-ignored `.local/signatures.json`), never into the repository.

### Radio safety (hard rules)

- rigpack enforces the invariants. Packs supply the rules. See `docs/SAFETY.md`.
- A frame reaches a transport only as a value that the gate created. The read path admits only the pack's `read_allowlist`. The write path admits its `write_set` plus the read path. `deny` wins.
- Every radio session runs on the one session core of rigpack-io, with `rigpack_io::run_session` as its native pump. There is no second loop.
- A pack's id comes only from `GatePack::ID`, never from a caller.
- A port class is a hint, never a permission. `identify` and `read` without a port use the one port that the radio's own pack classes as programming; a write never picks a port.
- Dry run is the default. A live write needs an explicit live flag. A full backup is read before every write and stored in the folder the user names or in the product's default backup folder, which must accept files (otherwise the write is refused). The write is refused on a model, image-size or firmware mismatch. The driver reads back and compares after every write.
- Nothing at run time may widen a gate. Widening a rule is a change in the product's spec and needs the owner's approval in that repository. Changing an invariant or the gate semantics needs the owner's approval here.
- CI never talks to a radio. It uses the fake radios in `conformance/`. A live session against a real radio needs the owner's go in that session.

### Data policy and oracles

- Never commit real codeplugs, radio images, vendor material, captures, or anything derived from them. `conformance/` holds only synthetic data from `tools/make_fixtures.py`. `.gitignore` and `tools/check_no_radio_data.py` enforce this.
- rigpack's design is guided by the owner's private reference material for both radio families: the **oracles** (ADR 0009, ADR 0042). They are consulted, never referenced: no tracked file names an oracle, its paths, its file or tool names, its document titles or its session or capture identifiers, and no tracked file quotes it. They are consulted through the factory flows: the oracle desk of a delivery run, the factory oracle checks and analysis runs in the oracle repository. The coordinator may consult by hand only where no flow fits, under the same rules, and logs it in `openspec/notes.md`. The row-to-oracle mapping and the private inventories live in the oracle repositories. `.local/` keeps only the oracle locations and the deny-list environment (and the extra data signatures).
- What both families need is written down in rigpack's own generic words, without radio names, in `docs/CAPABILITIES.md` (SPEC R19). rigpack builds no implementation for any one radio.
- Oracle checks run as factory checks outside the rigpack tree. Never run uv, python, git or a build inside an oracle tree, in any rigpack run or session. An analysis run that belongs to an oracle repository works in its own worktree of that repository and writes nothing into rigpack. Record results as pass/fail counts without naming the source.
- `RIGPACK_DENY_LIST` combines both oracles' deny lists. It is set from the `.local/` brief (`source .local/deny_env.sh`). The `deny-list` pre-commit hook and CI use it. A hit blocks the commit.

### Conventions

- Rust 2021, `clippy -D warnings`, `rustfmt`. Errors through `thiserror`, each with an offset and a region name. No `unsafe` outside the Python and wasm glue. The `spec`, `codec` and `proto` crates are sans-IO.
- TypeScript strict, ESM only, types generated from the schemas. Python 3.9+ API, abi3 wheels.
- Python text I/O always names its encoding (`encoding='utf-8'`). `tools/ci.sh` turns `EncodingWarning` into an error.
- Tests (SPEC R16): two tiers in every language. **Unit** tests sit next to the code and are fast and data-free. **Integration** tests live in `tests/integration`, are marked, and run the shared conformance harness. **No file read or write path and no radio-handling path is merged without tests in both tiers.** A pack's integration tier uses `rigpack-conformance` (`files::run`, `replay`) and its public helpers and carries no copy of them.
- A `Format` builds its document envelope with `rigpack_codec::format::decoded_parse`.
- GitHub Actions are pinned to a full commit SHA (`uses: owner/repo@<sha> # vX.Y.Z`). A CI job rejects any other form. A PR that adds an action names the allowlist entry the owner has to add.
- Commits: Conventional Commits, one commit per logical step. `tools/ci.sh` must pass before each commit. The owner merges. No agent merges. An agent may enable auto-merge (`gh pr merge <n> --auto`) only during a night run the owner approved for this repository, and only for a factory pull request that touches no protected or safety path; GitHub's required checks and merge queue decide. Exception (owner decision 2026-12-17): when the owner approves the merge of a named PR directly in the dialog of the coordinating session, that session may put the PR in the merge queue, with green required checks and never with admin rights.
  - Factory runs (radio-cps-factory, ADR 0011) sign with the automation identity, push without force and open a PR after the owner approved their specification. The owner does not re-sign them.
  - In an interactive session: ask before you commit, push or open a PR. Commit locally without a signature (`git -c commit.gpgsign=false commit`). The owner re-signs before any push.
- The repository is public (ADR 0034). Nothing is published to crates.io, PyPI or npmjs without the owner's explicit go.

### Architecture Decision Records

- Every decision that is hard to reverse gets an ADR in `docs/adr/NNNN-short-title.md` (MADR: Context, Decision drivers, Considered options, Decision, Consequences, plus Status and Date).
- Write an ADR before the work that depends on it. It stays `proposed` until the owner accepts it. Never edit an accepted ADR's decision: supersede it.
- `docs/adr/README.md` is the index. `tools/check_adr_index.py` checks it.

## Subagents

- **haiku**: listings, grepping, running test suites and reporting results, the deny-list grep.
- **sonnet**: the default for real work: schemas, Rust modules against a written spec section, bindings, TypeScript, tests, docs, fixture generators.
- **opus** (the coordinator): planning, splitting work, safety-relevant code (gate, write path, MCP gating), and every decision that goes back to the owner.

Give each subagent the requirement ID, the exact spec section, absolute paths and the evidence standard. A subagent's findings are claims until checked. A subagent gets an oracle location only when its task needs it, and then together with the deny lists.
