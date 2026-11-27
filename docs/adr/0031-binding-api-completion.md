# 0031. Binding API completion

**Status:** accepted (owner, 2026-11-27)
**Date:** 2026-11-27

## Context

SPEC R12 lists what the binding API offers: lookup and search over the dictionaries, spec version, command
description, link settings, port classification, machines and the six edit functions. R13 lists the CLI subcommands,
R14 the MCP tool groups. The K3 end criterion needs every function of the binding API dictionary to be `available`
and every shell to export it. The verdict line of SPEC.md says K3 is open: the planned binding-API functions with the
Python edit functions (row e) and the MCP lookup tool group (row g) are missing.

What exists today:

- Six functions are `planned`: `dict_lookup`, `dict_search`, `command_describe`, `link_settings`, `spec_version` and
  `classify_ports`. `SpecVersionResult` is still `planned`, so redefining it breaks no user.
- The six edit functions (channel lists, channels get, set and delete, settings get and set) are `available`, but carry
  a `shells` restriction. Python, the CLI and MCP do not export them yet.
- The ADR 0028 session core (`rigpack_io::run_session`, the wasm/JS `Session` with `start` and `step(event)`) is the
  one loop for radio access. The `machines` section of the dictionary still describes raw members (`start`, `feed`,
  `tick`, `disconnected`) that no binding exports.
- ADR 0021 says that the lookup, channels and settings MCP tools are not registered. ADRs 0022 and 0023 define the
  MCP tiers and their gating.
- The `radios()` descriptor takes its values from the pack's dictionary since ADR 0030.
- The jayt seed (commit a781aa1) has the product-side code for most of these functions. It carries radio facts, so it
  is generalised, never copied.

## Decision drivers

- Spec first: data is defined once, in a pack's dictionaries. Kit code holds no second copy of a table (AGENTS.md).
- Safety: nothing may widen a gate or produce a sendable frame without the gate (G3, `docs/SAFETY.md`). There is one
  gate evaluation and one session loop.
- Every shell gets every function, unless an ADR says otherwise (R12, R13, R14).
- Small steps, each with tests in both tiers (R16), the coverage floors unchanged.
- No new third-party dependency.
- The seed split follows rigpack's rule: no radio fact enters the repository.

## Considered options

1. **Rules for ports and link settings in new pack trait items.** Typed in Rust, but a second place for data that the
   protocol dictionary already holds for the transport. Rejected.
2. **Rules in the pack's protocol dictionary** (an optional `ports` block, an optional `transport.flow_control`).
   One source, checked by the Rust loader, visible to every shell. Chosen.
3. **Export raw protocol machines to the bindings** to meet "machines" in R12. It creates a second loop beside
   `run_session`. Rejected.
4. **Meet "machines" by the session core** and rewrite the dictionary section. Chosen.
5. **Keep the edit tools out of MCP**, as ADR 0021 does. The tools then stay missing from the shell that agents use.
   Rejected: they change documents, not radios, so the read-only tier fits them.

## Decision

### 1. Data sources

All lookup data comes from the packs' compiled dictionaries. No lookup data lives in kit code. Nothing is loaded at
run time.

**`dict_lookup` and `dict_search`** run over each pack's embedded spec files: fields, enums, check, protocol,
conversion, normalisation, undecoded and version, where the pack has them.

- `DictEntry.dictionary` is `<pack id>/<file stem>`. `section` is the top-level array that holds the entry. `entry` is
  the entry object, unchanged.
- The lookup key matches, exactly and case-insensitively, an entry's `key`, or the identifier field that the schema
  names for that section (for example a check rule's code or a gate rule's id).
- Search splits the query on whitespace. An entry matches when every word occurs, case-insensitively, in its key, name
  or doc text. Each hit is `{dictionary, section, key, doc}`.
- `limit` is clamped to 1 to 200 and defaults to 50.
- A new optional argument `pack` restricts the lookup or search to one pack. An unknown pack is a `request` error.
- Results come in the product's pack order, then file order, then entry order.
- The logic lives once, in a sans-IO module of rigpack-codec. No shell carries a copy of a dictionary table.

**`command_describe(pack, frame)`** reports what a pack's dictionary says about a command and what the gate would do
with it.

- When `frame` is the key of a protocol step, item or framing, the result's `command` is that dictionary entry, doc
  and evidence included.
- When `frame` is lower-case hex of a whole frame, the result also carries `read_path` and `write_path`. Each is a
  verdict: `admitted` or `denied`, the matching rule id (`deny` wins), and the opt-in that a rule requires, named but
  not enabled.
- The verdicts come from a new read-only explain function in the gate module of rigpack-proto. The admitting path uses
  the same function, so there is one evaluation and no copy.
- An unknown pack or an unknown key is a `request` error. The reported id is the compiled pack's `GatePack::ID`. The
  caller's `pack` argument only selects a compiled pack.

Constraints on the explain function (G3, owner's conditions):

- It never constructs or returns a gated frame, and it produces nothing that can be sent.
- It has no effect on any later session, opens nothing and changes no state.
- It runs on the compiled rules only, so nothing widens a gate.
- It changes neither the gate's semantics nor the set of frames it admits. The admitting path and the explain function
  give the same verdict for every frame.
- The gate keeps 100% line and region coverage.
- Delivery step 1 therefore touches the gate module, a safety path, and is an opus order.

**`classify_ports(ports)`** is pure and sans-IO. Port rules are a new optional `ports` array in
`spec/schema/protocol.schema.json` (version 0.3.4 to 0.3.5, with `versions.json` updated), not a pack trait. A rule
has:

- `match`: any of `usb_vendor` and `usb_product` (4 hex digits), `name_pattern` and `description_contains`;
- `class`: one of `programming`, `candidate` or `excluded`;
- `reason`, `evidence` and `source`.

The function checks every pack's rules in product order and spec order. The class is that of the first pack whose rule
matches, and `packs` lists every matching pack. A port that no rule matches is `unclassified`. `offered` is true for
`programming` and `candidate` only. Made-up rules: toyclone gets one `programming` rule. toypacket, which has a USB
link and no serial link, gets one `excluded` rule. CLI and MCP results show no USB ids (the existing ports-result rule
stays).

Auto-selection: the CLI and MCP pick a port automatically only when exactly one port is `programming` for the chosen
pack. Otherwise they need an explicit port. The identify and model checks before any write stay unchanged.

**`link_settings(pack)`** comes from the pack's protocol `transport` entry:

| Result field | Source |
| --- | --- |
| `default_baud` | `rate` |
| `allowed_bauds` | `rate_search.rates` when present, else `[rate]`, plus the rate of `rate_change` when present |
| `data_bits`, `parity`, `stop_bits` | the same-named fields |
| `flow_control` | new optional `transport.flow_control` (`none`, `software` or `hardware`, default `none`), added in the 0.3.5 bump |
| `details` | `inter_frame_ms` |

A pack without a serial transport (toypacket) returns the error kind `unsupported`, which is added to the function's
errors in the binding API dictionary. Values come only from the pack's dictionary, as `radios()` does since ADR 0030.

**`spec_version`** redefines `SpecVersionResult`:

- `kit_version`: the rigpack crate version;
- `binding_api_version`: the `schema_version` of the binding API dictionary;
- `schemas`: a map of each kit schema name to its version, embedded from `versions.json` at compile time, not copied;
- `packs`: a list of `{id, display_name, schema_version, spec_version}` from each pack descriptor.

### 2. Shell matrix

All twelve functions (the six `planned` ones and the six edit functions) go to every shell group.

| Function | Python | wasm/JS | CLI | MCP |
| --- | --- | --- | --- | --- |
| `dict_lookup` | yes | yes | `lookup` | `lookup_key` |
| `dict_search` | yes | yes | `search` | `lookup_search` |
| `command_describe` | yes | yes | `describe` | `lookup_command` |
| `link_settings` | yes | yes | `link` | `lookup_link` |
| `spec_version` | yes | yes | `version` | `lookup_version` |
| `classify_ports` | yes | yes | classes in `ports` | classes in `radio_list_ports` |
| channel lists | yes | yes | `channels list` | `doc_channel_lists` |
| channels get | yes | yes | `channels get` | `doc_channels_get` |
| channels set | yes | yes | `channels set` | `doc_channels_set` |
| channels delete | yes | yes | `channels delete` | `doc_channels_delete` |
| settings get | yes | yes | `settings get` | `doc_settings_get` |
| settings set | yes | yes | `settings set` | `doc_settings_set` |

Python means rigpack-py and the test product's wheel. wasm/JS means rigpack-wasm, the test product's wasm crate and
rigpack-js.

The CLI edit subcommands write their result to a file the user names, or to stdout. They never change the input file.

Proposed R13 wording (the owner accepts it with this ADR): "The CLI has the file subcommands, the radio subcommands,
the `mcp` subcommand, the lookup subcommands `lookup`, `search`, `describe`, `version` and `link`, and the edit
subcommands `channels` (list, get, set, delete) and `settings` (get, set). Edit subcommands write to a named file or
to stdout and never change their input. `ports` shows the port class."

When step 3 ends, the `shells` key is removed from the six edit functions. No function keeps a `shells` restriction.
Any future restriction needs an ADR.

### 3. MCP

New tools in the read-only tier: `lookup_key`, `lookup_search`, `lookup_command`, `lookup_version` and `lookup_link`.
`radio_list_ports` gains the classes.

The edit tools `doc_channel_lists`, `doc_channels_get`, `doc_channels_set`, `doc_channels_delete`, `doc_settings_get`
and `doc_settings_set` take a document value, or a file path to read, and return the edited document as a value. They
write no file and open no port. For that reason they are read-only-tier tools: they change documents, not radios.

The tool table stays fixed when the server starts, with closed input schemas. The tiers and gating are those of ADRs
0021, 0022 and 0023. On acceptance this ADR supersedes in part ADR 0021's line that the lookup, channels and settings
tools are not registered. The index row of 0021 changes only at acceptance.

### 4. Machines and port classification in R12

The R12 item "machines" is met today by the ADR 0028 session core: the wasm/JS `Session` (`start`, `step(event)`), and
in Python and the CLI the identify, read and write calls pumped by `run_session`. What is missing is the dictionary:
the `machines` section still describes raw members (`start`, `feed`, `tick`, `disconnected`) that no binding exports.
Step 1 rewrites that section to describe the session object. Raw protocol machines are not exported by any binding,
because exporting them would create a second loop. The R12 item "port classification" is met by `classify_ports` in
step 2.

### 5. Seed split (jayt commit a781aa1)

No file is copied verbatim, because each one carries radio facts. Each implementation run gets the files attached as
its seed and records its mappings in `docs/SEED.md`.

| Seed file (jayt) | Class | rigpack target |
| --- | --- | --- |
| `crates/jayt-core/src/lookup.rs` | generalised | The index and match mechanism goes to the rigpack-codec lookup module. All content is left out. |
| `crates/jayt-core/src/lookup.rs`, fn `cat_describe` and test `cat_describe_reports_command_and_gate_verdicts` | generalised | `command_describe` in the same module, over the gate's explain function. Tests are rewritten against toyclone and toypacket. No radio fact. |
| `crates/jayt-core/src/api/mod.rs`, fn `cat_describe` | generalised | The glue of `command_describe` in the shells. |
| `crates/jayt-cli/src/mcp.rs`, fn `cat_describe` | generalised | The `lookup_command` tool in the MCP lookup group. |
| `spec.rs` | left out | Only the version-reporting structure is generalised, for `spec_version`. |
| `api/mod.rs` | generalised | Glue in the shells. |
| `api/tests.rs` | rewritten | Tests against toyclone and toypacket. |
| CLI `mcp.rs`, `mcp_tests.rs` and `tests/mcp.rs` | generalised | The lookup group and its tests. |
| Python `api.rs`, `lib.rs`, `__init__.py` and `_jayt.pyi` | generalised | The rigpack-py surface. |
| `serial.py` | generalised | The classification order, the `offered` flag and the reason go into the core over pack rules. Vendor and product ids and baud rates are left out. |

`command_describe` has a counterpart in the seed, `cat_describe`. The step 1 seed paths therefore include
`crates/jayt-core/src/lookup.rs`, `crates/jayt-core/src/api/mod.rs` and `crates/jayt-cli/src/mcp.rs`. The ADR writes
no model, command or value of a real radio.

### 6. Delivery steps

Each step lists its requirements and its tests in both tiers: unit tests next to the code, and integration tests in
`tests/integration` through rigpack-conformance. The conformance cases in `conformance/` cover toyclone and toypacket.
Each step extends the test that every `available` function is exported by every listed shell. The coverage floors of
R16 stay unchanged.

| Step | Content | Tests |
| --- | --- | --- |
| 1 (opus order, safety path) | The core for lookup, search, `spec_version` and `command_describe`, with the gate's explain function. The Python and wasm/JS exports. The dictionary status and shape changes. The rewrite of the `machines` section. | Unit: lookup rules, limit clamp, pack filter, ordering, explain verdicts equal the admitting path for every frame of both packs, the gate's 100% coverage. Integration: conformance cases over both packs for the four functions through Python and wasm/JS. |
| 2 | `ports` and `flow_control` in protocol schema 0.3.5 with rules in both packs. `classify_ports` and `link_settings` in the core, Python and wasm/JS. Port classes in the CLI `ports` and MCP `radio_list_ports`, with the single-candidate auto-selection. | Unit: rule matching, multi-pack order, `offered`, `unsupported` for toypacket, loader checks of the new blocks. Integration: conformance cases for classes and link settings over both packs, auto-selection with one and with several candidates. |
| 3 | The six edit functions for Python, the CLI and MCP. The MCP lookup group. The removal of `shells`. The results-schema bumps. | Unit: each subcommand and tool, closed input schemas. Integration: the CLI subcommands against the synthetic fixtures, the MCP stdio test lists the lookup group and the edit tools in the read-only tier. |

### 7. Schema and dictionary changes

| File | Old | New | Step |
| --- | --- | --- | --- |
| `spec/schema/protocol.schema.json` (`ports`, `transport.flow_control`), with both packs' `protocol.json` updated | 0.3.4 | 0.3.5 | 2 |
| `spec/schema/cli_results.schema.json` (port classes) | 0.1.0 | 0.1.1 | 2, 3 |
| `spec/schema/mcp_results.schema.json` (port classes, lookup and edit results) | 0.1.0 | 0.1.1 | 2, 3 |
| Binding API dictionary: `SpecVersionResult`, `machines`, `unsupported`, status to `available` | bumped with its shape change | next version | 1 to 3 |
| `spec/schema/binding_api.schema.json` | unchanged | changes only if a step needs it, then with a bump | any |

### 8. Dependencies

None. The three steps need no new third-party dependency. Port data comes from the serial-port crate already in use.

### 9. K3 close

K3 is marked done after step 3 when all of these are true:

- every function in the binding API dictionary is `available` and has no `shells` restriction;
- an export test proves that Python, wasm and JS export every `available` function;
- the MCP stdio test lists the lookup group and the edit tools in the read-only tier;
- the CLI subcommands run against the synthetic fixtures;
- `tools/ci.sh` with the integration tier and coverage passes;
- the test product builds its wheel, npm package and CLI from the synthetic packs.

The K3 check then updates the verdict line of SPEC.md.

## Consequences

- Every shell gets lookup, description, link settings, version, port classes and the edit functions from one core.
  No shell holds a table.
- The gate gains a read-only explain function. The admitting path shares its evaluation, so the verdicts cannot drift
  from the real behaviour. A mistake there is a safety bug, hence the opus order and the 100% coverage.
- Packs may carry port rules and a flow control value. A product adds them with its radios, under its own owner
  approval. Auto-selection becomes stricter: several programming ports need an explicit choice.
- The CLI grows beyond the R13 list, and R13 gets the wording above when the owner accepts the ADR.
- ADR 0021 is superseded in part on acceptance. Its index row changes then, not before.
- Protocol schema 0.3.5 and the results schemas 0.1.1 are additive, so existing packs stay valid.
- No raw machine is exported, so there is still exactly one session loop.
