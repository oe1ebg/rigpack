# Seed

The kit's first code is a copy of the radio-neutral modules of jayt, generalised (SPEC R2, ADR 0004, ADR 0010).
This file covers the codec layer first, then the comms layer (K2, part 1). The shell layer (K3) gets its own seed SHA here.
The freeze and the switchover steps per layer are in [SWITCHOVER.md](SWITCHOVER.md).

- **Source:** jayt at commit `645c729`, read with `git show` from the sibling repository. No history was copied.
- **Method:** the seeded files were copied, then every use of the global spec, of a fixed file name, of a radio
  name and of a vendor program was removed or turned into data. The unit tests are new: they use a small synthetic
  pack (`crates/rigpack-codec/src/testkit.rs`, dictionaries in `crates/rigpack-codec/testdata/demo/`) and in-test
  dictionaries. No jayt test that uses a real-radio spec or fixture was copied.
- **Check:** a grep over `crates` and `spec` for the real radio, vendor and program names that the local brief lists finds nothing.

## Mapping

| jayt path | rigpack path | What changed |
| --- | --- | --- |
| `crates/jayt-core/src/error.rs` | `crates/rigpack-spec/src/error.rs` | In the spec crate, because `Spec::new` returns it. Dropped the template and country errors; added `FieldType` (error of a pack's field type, location added by the codec). |
| `crates/jayt-core/src/spec.rs` | `crates/rigpack-spec/src/spec.rs`, `schema.rs`, `lib.rs` | No global `spec()`, no `DICTIONARY_FILES`. `Spec::new(&'static [(name, content)])` and `embed_spec!`. Validates each dictionary against its kit schema (own validator, `validate.rs`) and schema version. Checks unique keys, references, fields inside their record and gap-free regions. Plans (field order, enum maps, residual masks) moved into `Spec`. Menu, protocol and radio-specific fields dropped. Added `secret`, `copy_of`, layout `models`, field `bias`, `char_map`, `union`, `params`. |
| `crates/jayt-core/src/format/walker.rs` | `crates/rigpack-codec/src/format/walker.rs` | Functions became methods of `Codec` (spec plus field types). See "Generalised" below. |
| `crates/jayt-core/src/format/mod.rs` | `crates/rigpack-codec/src/format/mod.rs` | The per-format `match` became the `Format` trait. Added copy-region helpers. |
| `crates/jayt-core/src/document.rs` | `crates/rigpack-codec/src/document.rs` | Export and import options carry pack parameters and the secrets source instead of country and region. `Decoded` carries secrets. `export`, `info`, `secrets` live here; the per-format dispatch is gone. |
| `crates/jayt-core/src/diff.rs` | `crates/rigpack-codec/src/diff.rs` | Identity keys and section order are options (`DiffOptions`). Takes views from the pack's `Format`. |
| `crates/jayt-core/src/yaml.rs` | `crates/rigpack-codec/src/yaml.rs` | Unchanged apart from test values (made-up radio names). |
| `crates/jayt-core/src/dump.rs` | `crates/rigpack-codec/src/dump.rs` | Views come from `Format::views`; the embedded-image and SD-body logic is gone. Views have an explicit `derived` flag and optional run-time regions. Secret regions are never dumped. |
| `crates/jayt-core/src/normalise.rs` | `crates/rigpack-codec/src/normalise.rs` | Only the idea was kept: its content (transmit-frequency derivation, country tables, menu cells) is radio-specific. New generic rule kinds `nearest_value`, `clamp`, `truncate`, driven by the pack's `normalisation.json`. |
| `crates/jayt-core/src/check/mod.rs` | `crates/rigpack-codec/src/check/mod.rs` | Framework only: `Finding`, `Report`, `Ctx`, `CheckRule` trait, engine, generic codes, round-trip rule, `finish`. |
| `crates/jayt-core/src/check/view.rs` | `crates/rigpack-codec/src/check/view.rs` | Unchanged apart from comments and test numbers. |
| `crates/jayt-core/src/check/testkit.rs` | `crates/rigpack-codec/src/testkit.rs` | Rewritten: a synthetic pack "demo" (feature `testkit` or tests). |
| `crates/jayt-core/src/check/mount.rs` | `crates/rigpack-codec/src/check/accounting.rs` | Only the radio-neutral logic: zero and unknown ranges (placed by region and offset, or by field), enum and range values (sub-records included), size and tiling, version strings from `check.json`. The bitmap rules, the slot-usage logic and the radio-specific tables were left out. Generic rules take code and severity from the pack's `check.json` when it has an entry, else from defaults. |
| `crates/jayt-core/src/detect.rs` | `crates/rigpack-codec/src/detect.rs` | Only the `Detected` type and the exactly-one-hit rule. `radio`, image state and SD kind became `radio` plus `attributes`. |
| `crates/jayt-core/src/lib.rs` | `crates/rigpack-codec/src/pack.rs`, `lib.rs` | The `Pack` and `Kit` of ADR 0008 replace the `match` on format keys in `parse`, `build`, `import` and `check`. |
| `Cargo.toml` | `Cargo.toml` | Workspace with two crates and the dependencies that these crates need. |
| `spec/schema/common`, `fields`, `enums`, `undecoded`, `findings`, `check`, `normalisation`, `normalisation_case`, `version` `.schema.json` | `spec/schema/` same names | Radio names, programs, menu and ARS data removed. Every schema has `x-schema-version`; every dictionary has `schema_version`. `normalisation` is now a table of rules of free kind. |
| `spec/schema/radio.schema.json` | `spec/schema/document.schema.json` | Reduced to the radio-neutral base: `radio`, `pack`, `layout`, `source`, `unknown_hex`, `vendor`. A pack's schema extends it. |
| (new) | `spec/schema/pack.schema.json`, `versions.json` | Pack descriptor; the table of schema versions and hashes. |

## Generalised (SPEC R4)

- Integer types: `u8`, `s8` and every `u`/`s` of 16, 24, 32, 40, 48, 56 and 64 bits in both byte orders. Values
  are `i128` inside the codec; `u64` values above `i64::MAX` work.
- `bcd_be` next to `bcd_le`; `bitmap` with `lsb0` or `msb0`; `scale` and a new `bias`.
- Text: ASCII, UTF-8, UTF-16LE, UTF-16BE. `padding` is `U+XXXX` or a byte `0xNN`. Text is decoded strictly: bytes that
  are not text of the encoding stay `{"hex": ...}`, so the round trip is lossless (jayt decoded UTF-8 and UTF-16
  lossily).
- Structs and counted arrays: a `record` field with `element` and `count` (as before). Unions: type `union` with a tag
  field and cases, with its own `unknown_hex` for undecoded bits. Layout variants per model: layouts have `models`,
  regions list their layouts, records differ per layout.
- Run-time record sizes and regions: `Format::regions` override, `Codec::decode_record_sized` and
  `encode_record_sized`, `View.regions`.
- Pack field types: the `FieldType` trait, looked up by name; `Kit::validate` refuses a type that nobody registers.
- Secrets (SPEC R20): `secret` on fields and regions; `secrets` module; redaction in export, dump and errors.
- Data stored twice: region `copy_of`, with `apply_copies` and `copy_mismatches`.

## Added after the first slice (K1, second part)

- `b64z` (capability F21): `walker::b64z_encode` / `b64z_decode` are back (zlib stream, base64; any valid stream is
  accepted, compare decoded bytes). A region may say `doc_form: "b64z"`; `walker::unknown_entry_for` then writes its
  `unknown_hex` entry as `{"b64z": ...}`, and `apply_unknown_hex` reads either form. `flate2` and `base64` are
  workspace dependencies again (versions as in jayt; `cargo deny check` passes).
- `empty_text` on a text field (capability F8): the placeholder text of an empty slot decodes to `null`, and `null`
  encodes as the placeholder.
- `count_from` on a counted field (counted arrays whose count is stored in another field): the document list has
  only the live elements; the count field has no `doc_key` and is written from the list length; stale bytes after the
  live elements are kept in `<doc_key>_tail_hex`.
- Model status (capability F22): `version.json` has a `models` list with a `verified` flag. `Detected` carries
  `model`, `model_status` (`verified`, `unverified`, `unknown`) and `model_offset`. The check engine adds a warning
  with the generic code `unverified-model` or `unknown-model` (rules `model_status`, `model_unknown`).
- Generic byte accounting: see the mapping row for `check/accounting.rs`.
- A numeric part of a dotted path selects a list element (`channels.3.unknown_hex`), so a lossless export can add keys
  inside list entries.
- Schemas: `fields` (`empty_text`, `count_from`, region `doc_form`, `bit_order: msb0`), `version` (`models`) and
  `document` (`b64z` in an `unknown_hex` entry) moved to 0.1.1. Dictionaries that say 0.1.0 stay valid (before 1.0 the
  minor must match, the patch may differ).
- Schema `fields` moved to 0.1.2 for the region `volatile` object (F23). Dictionaries at 0.1.0 and 0.1.1 stay valid.

## Radio-flavoured behaviour that was changed

- Byte `0xDF` was always the degree sign in ASCII text. Now it is the per-field `char_map`
  (`{"0xDF": "°"}`); without a map such a byte makes the field `{"hex": ...}`.
- ASCII text always trimmed trailing zero bytes. Now it trims the field's padding (default zero).
- UTF-8 and UTF-16 decoding was lossy. Now strict, with the hex fallback.
- `Detected` had `image_state` and `sd_kind`; now a generic `attributes` map.
- The views of a decoded body and of an embedded image in `dump` were code. Now `Format::views`.
- `diff` ordered sections by one vendor's section names and used `band` plus `index`, `name` plus `offset` as identity. Now
  options, with `slot`, `id`, `index`, `name` as the default identity.
- A `spec_version` match between `fields.json` and `version.json` is kept; `version.json` lists `radios` as free names.

## Not seeded, on purpose

- Every per-radio format module, `convert.rs`, `defaults.rs`, `edit.rs`, `lookup.rs`, `menu.rs`,
  `link.rs`, `ports.rs`, `api/`: radio-specific, or later layers (K3).
- The per-radio check rule modules. The per-radio rules are radio-specific. The generic part of `check/mount.rs` is
  in `check/accounting.rs` (see the mapping); its bitmap and slot-usage rules are not (the toyclone pack has its own
  bitmap rule as an example).
- `protocol/` and its schemas (`protocol*`, `binding_api`, `menu`): K2 and K3.
- Walker: `py_dumps`, `radio_digest` (a digest of a vendor program's entry),
  `raw_get`/`raw_put` (used only by a vendor-file converter), `text_bytes`, `ascii_doc`, `utf16le_text`, `enum_out`.
- All jayt tests that read the real spec or fixtures.

## Dependencies

`serde`, `serde_json`, `thiserror`, `sha2`, `saphyr-parser`, `flate2`, `base64` and `regex` are in jayt's workspace, too.
`regex` serves the patterns of the kit schemas; `flate2` and `base64` serve `b64z`. A JSON Schema crate (`jsonschema`) was tried first: it pulls in `borrow-or-share`
(licence MIT-0, not in `deny.toml`), so `cargo deny` failed. `rigpack-spec/src/validate.rs` is a small validator for
the draft 2020-12 subset that the kit schemas use, and a unit test fails when a schema uses a keyword outside it. If
the owner prefers the crate, the licence list needs MIT-0.

## ADR 0008: what did not fit

- `Format` needs `import` (document to bytes) for the lossless round trip, and `views` and `identify_loose` for `dump`,
  `diff` and `check` of truncated files. All three have defaults.
- `Format::detect(&[u8])` has no spec argument, as in the ADR: a format that needs sizes from the spec reads its pack's
  static spec.
- `Kit::new` does not validate; `Kit::validate` does (as the ADR's test-time check).
- The walker needs the pack's field types, not only the spec, so its functions are methods of `Codec`
  (`Codec::new(spec, FieldTypes)`), and `Pack::codec()` builds one. The ADR says every codec function takes `&Spec`.
- `FieldType::decode` and `encode` get the bytes of one element, and a pack reports a problem with
  `Error::field_type`; the codec adds offset and region.

## Not done yet

- Conversion (F18), templates (F19) and the protocol layers are K2 and K3. Table edits (R21) are built (see "Table edits (R21)").
- Check findings for a counted field with `count_from` do not look inside the list (enum and range checks skip such
  fields).

## Drift since the seed

jayt changes to the seeded codec paths between `645c729` and jayt `main` `4b0e5c6` (2026-11-22), read with
`git diff`. The walker, document, diff, dump, YAML, normalisation and check files did not change. The codec layer is
frozen in jayt only after every row below is ported or planned (ADR 0010).

| jayt change | Kind | Decision |
| --- | --- | --- |
| `spec.rs`: the dictionaries are embedded by a separate spec crate | structure | Not needed: rigpack embeds one `Spec` per pack already (`embed_spec!`). |
| `spec.rs`: operator hints on protocol sequences (what the person at the radio does, in order) | radio-neutral | Ported: capability P17 (the `hints` of a sequence, protocol schema 0.3.0 and later), covered by `the_clone_sequences_carry_operator_hints`. |
| `lib.rs`: import returns notes next to the bytes | radio-neutral | Built: `Kit::import_with_notes` returns the notes of the format next to the bytes (ADR 0050); template merge, build from defaults and conversion add them too. |
| field schema: `volatile` byte ranges of a region (bytes that change between two reads of an idle radio) | radio-neutral | Ported: capability F23, fields schema 0.1.2; the read-back compare (R10) uses it in K2. |
| `protocol.schema.json`: operator hints | radio-neutral | Ported: P17, the optional `hints` of a sequence, covered by `the_clone_sequences_carry_operator_hints`. |
| `binding_api.schema.json` and new result schemas (detect, check report, diff, dump, info, convert, build result, machine results, MCP results) | radio-neutral shapes, some radio fields | Ported: the detect and check-report shapes as kit schemas `detect.schema.json` and `check_report.schema.json` 0.1.0, with `ok` (no error finding) added to the check report. Left out: `image_state` and `sd_kind` (radio-specific; the general form is the `attributes` map), the CLI line shapes with `file` (R13, K3), the absent-key-as-null convention and the strict-mode meaning of `ok` (binding API, R12, K3). The other schemas (`binding_api`, diff, dump, info, convert, build result, machine results and MCP results) are ported in the shell-layer seed (K3, see Shell layer below). |

## Comms layer (K2)

The radio-neutral protocol framework of jayt, generalised (SPEC R2, R8, ADR 0010). This is part 1 of K2: the machines,
the framers and the protocol schema. The gate and the write policy followed in part 2, the I/O crate (`rigpack-io`) in part 3,
the driver in part 4.

- **Source:** jayt at commit `ab883f2` (2026-11-22), read with `git show` from the sibling repository. No history was copied
  and the jayt tree was not written.
- **Method:** only the files below were used as sources (five of `jayt-core` for the machines, six of `jayt-serial` for the transports, four of `jayt-serial` for the driver). The driver of part 4 was written from the rule order of SPEC R10 and ADR 0014 for the radio-neutral parts only; no radio-specific code was copied. The ideas were kept (sans-IO machines, events in and
  actions out, one wait in force, timings from the spec, a shared receive buffer) and the code was rewritten around
  a generic `Machine` trait, three framers and two machine kinds. Every command string, terminator, model code,
  baud table and frame layout of a real radio was left out or turned into data (`protocol.json`). The unit tests are new:
  they use a synthetic demo protocol (`crates/rigpack-proto/src/testkit.rs`).

### Mapping (comms)

| jayt path | rigpack path | What changed |
| --- | --- | --- |
| `crates/jayt-core/src/protocol/frames.rs` | `crates/rigpack-proto/src/framer.rs`, `crates/rigpack-proto/src/plan.rs` | The per-radio frame codecs were dropped. What stays is the idea of a frame cut from a byte stream: three pluggable framers (terminator, length-prefixed, fixed-size) chosen by the spec's `framing` entry. |
| `crates/jayt-core/src/protocol/mod.rs` | `crates/rigpack-proto/src/lib.rs` | Module list and re-exports. The `gate` module is not seeded: the gate was built new in K2 (see Not seeded). |
| (new, no jayt source) | `crates/rigpack-proto/src/error.rs` | New file. The error type `ProtoError` of the comms layer (plan loading and machine failures). |
| `crates/jayt-core/src/protocol/session/mod.rs` | `crates/rigpack-proto/src/action.rs`, `crates/rigpack-proto/src/machine.rs` | The `Machine` trait and the actions. `Send` carries plain frame bytes (jayt's `Sent` is made by the gate); `Wait` is a deadline on the caller's clock instead of a countdown; `Configure` replaces the baud action; the backup is `SaveBackup` without a callback. Failure reasons are a closed enum with stable codes. |
| `crates/jayt-core/src/protocol/session/io.rs` | `crates/rigpack-proto/src/machine.rs`, `crates/rigpack-proto/src/block_clone.rs`, `crates/rigpack-proto/src/live_memory.rs` | The shared core (framer, the wait in force, the way a run ends) and two generic machine kinds. The per-radio flows became pack hooks. |
| `crates/jayt-core/src/protocol/session/params.rs` | `crates/rigpack-proto/src/plan.rs`, `spec/schema/protocol.schema.json`, `packs/toyclone/spec/protocol.json` | Timings and plans are read from `protocol.json` (kit schema 0.1.0) and validated at load. Nothing is searched by the text of a step. |
| (new, no jayt source) | `crates/rigpack-proto/src/testkit.rs` | New file. The synthetic demo protocol the unit tests use (feature `testkit` or tests). |
| `crates/jayt-serial/src/transport.rs` | `crates/rigpack-io/src/transport.rs`, `crates/rigpack-io/src/error.rs` | Two traits (ADR 0013) instead of one: a byte-stream transport and a packet transport. Every send takes a `GatedFrame` by value; no raw send, no raw control transfer, no access to the inner port. `Control` is a closed typed enum (line, modem lines, timeout, reset). One error enum. |
| `crates/jayt-serial/src/serial.rs` | `crates/rigpack-io/src/serial.rs` | The serial transport over `serialport` (no system library), built over a boxed port so a test double can stand in. The line settings come from the spec's `Action::Configure`; an unsupported data-bits or stop-bits value is refused by name. |
| `crates/jayt-serial/src/fake.rs` | `crates/rigpack-io/src/fake.rs` | A stream fake and a packet fake with a virtual clock, scripted by a transcript. Radio-neutral error injection (drop, replace, truncate, xor, disconnect) and three ways to deliver bytes. |
| `crates/jayt-serial/src/transcript.rs` | `crates/rigpack-io/src/transcript.rs`, `spec/schema/transcript.schema.json` | The transcript format is a generic kit schema (0.1.0). Load, save and replay into a fake; a recorder lives in `capture.rs`. |
| `crates/jayt-serial/src/capture.rs` | `crates/rigpack-io/src/capture.rs` | A recorder and a debug capture around any transport; the capture lines carry the gate path and the admitting entry of each sent frame (P12) and parse back into a transcript. |
| `crates/jayt-serial/src/hex.rs` | `crates/rigpack-io/src/hex.rs` | Lowercase hex with a strict decoder whose error gives the character offset. |
| (new, no jayt source) | `crates/rigpack-io/src/lib.rs`, `crates/rigpack-io/src/tests/mod.rs`, `crates/rigpack-io/tests/integration/main.rs`, `crates/rigpack-io/tests/integration/harness.rs` | New files. Module list, unit tests (data-free, a serial test double) and the integration tier with a test-only session harness. |
| (new, no jayt source) | `crates/rigpack-proto/src/tests/mod.rs`, `crates/rigpack-proto/src/tests/plan.rs`, `crates/rigpack-proto/src/tests/clone.rs`, `crates/rigpack-proto/src/tests/framer.rs`, `crates/rigpack-proto/src/tests/live.rs` | New files. Unit-test modules for the plan loader, the block-clone machine, the framers and the live-memory machine. They are written new and use the synthetic demo protocol only. |
| `crates/jayt-serial/src/driver.rs` | `crates/rigpack-io/src/driver/mod.rs`, `crates/rigpack-io/src/driver/session.rs` | Part 4. The session driver: generic over the pack type (`DriverPack`), the rule order of ADR 0014, a session loop over a gated machine on a stream transport (line control, `inter_frame_ms`, deadlines on the transport's clock), no retry after a disconnect in the write, a bounded reconnect through an `Opener` on an injected `Clock`. |
| `crates/jayt-serial/src/backup.rs` | `crates/rigpack-io/src/driver/backup.rs` | Part 4. The backup file named by pack id and SHA-256, with a JSON sidecar, flushed before the write; never overwritten with other content. |
| `crates/jayt-serial/src/identity.rs` | `crates/rigpack-proto/src/driver_pack.rs`, `crates/rigpack-io/src/driver/mod.rs` | Part 4. The identity (model, firmware, size) comes from the pack (`DriverPack::identity`); the kit compares it in a fixed order with one error code per value. |
| `crates/jayt-serial/src/plans.rs` | `crates/rigpack-io/src/driver/mod.rs` | Part 4. The dry-run plan: identity, image size, the three sessions with their block counts from the pack's block plan, the missing live preconditions. |
| `crates/jayt-serial/src/live.rs` | `crates/rigpack-io/src/driver/live.rs` | The live get and the live set through the driver (ADR 0017): stream and packet transports, the pack's live machines (`DriverPack::live_get_machine`, `live_set_machine`), one run of the session loop per session. The live set keeps the backup, the identity check, the pre-flight gate and the read-back on both transport kinds. The restore run is in `crates/rigpack-io/src/driver/restore.rs`, over stream and packet transports. |
| (new, no jayt source) | `crates/rigpack-io/src/driver/readback.rs`, `packs/toyclone/src/driver.rs`, `packs/toyclone/src/fake_radio.rs`, `crates/rigpack-io/src/tests/driver.rs`, `crates/rigpack-io/tests/integration/driver.rs` | Part 4. New files. The read-back compare without the volatile spans; the toyclone driver pack and its stateful fake radio; the unit and integration tests of the driver. |

### Not seeded

- The per-radio session modules (one per radio family). They are radio-specific; the generic parts are in the machine kinds above.
- `protocol/gate.rs` and the image-level write policy: not seeded. The gate and the write policy were built new in K2 (SPEC R9, ADR 0012), with no jayt source.
- The operator hints of the sequences (capability P17) are ported (the `hints` of a sequence); the rate search and the rate change in a session (P6) were built in K2 part 7, with no jayt source (schema 0.3.2, `Driver::search_rate`).
- Nothing of the comms layer is planned any more: `driver.rs`, `backup.rs`, `identity.rs`, `plans.rs` and `live.rs` are mapped above (`crates/rigpack-io/src/driver`, a safety path).
- All jayt tests that use a real-radio spec or fixture.

### Catch-up and freeze

The catch-up from the seed `ab883f2` is recorded on 2026-11-24, read-only: jayt's origin/main is `46dd161`. `git rev-list ab883f2..46dd161` lists 2
commits: `9179b2a` (a chore(factory) commit) and the merge `46dd161`. `git diff --name-only ab883f2 46dd161` lists
only `.archon/radio-cps-factory.json`. None of the 15 seeded comms paths changed, so there is no change to port, plan
or mark not radio-neutral.

The freeze list is in [SWITCHOVER.md](SWITCHOVER.md#comms-layer-k2). The freeze itself (ADR 0010) is a jayt-side
change and waits for the owner's go in jayt.

## Table edits (R21)

The table edit module (`crates/rigpack-codec/src/edit.rs`, with the loader rules in
`crates/rigpack-spec/src/tables.rs`) was written new from SPEC R21 and ADR 0016. Nothing in it was copied from jayt.

Check: jayt `origin/main` at commit `46dd161` on 2026-11-24, read-only with git inspection. No jayt file was copied or
written. The one file of interest is `crates/jayt-core/src/edit.rs`. It holds document edits for the binding API
(`channels_get`, `channels_set`, `channels_delete`, `settings_get`, `settings_set`). Entries are addressed by slot,
index or position through the radio-schema annotation `x-entry-address`, and a value must keep its JSON kind.

It has no add, no reorder, no reference renumbering and no generic derived-value rules. Its derived-value recompute is
radio-specific.

Result: nothing was seeded for R21. The table edits were built new. jayt's `edit.rs` is a candidate for the K3
shell-layer seed (R12, channels and settings get/set).

## Shell layer (K3)

The result and binding-API schemas of jayt, generalised (SPEC R3, R12), and the structure of its command line (SPEC
R13). Part 1 of K3 is the schemas and the binding API dictionary; part 2 is the CLI library `rigpack-cli` with the file
subcommands; part 3 is its radio subcommands `ports`, `read`, `write` and `capture decode`; part 4 is its MCP server (five
files); part 5 is the Python binding `rigpack-py` with the test product's wheel (29 files); part 6a is the WebAssembly binding `rigpack-wasm`, the first pnpm workspace and the file API of the package `rigpack-js` (29 files of `jayt-wasm`, `jayt-js` and the workspace root). Part 7 is the release part (R17, ADR 0029): four files of jayt at `a781aa1`, through the seed-source input. The radio layer of the JavaScript package and the UI follow.

- **Source:** jayt at commit `a781aa1`.
- **Method:** the factory's seed-source input, read-only: read-only copies of the jayt files at that commit (nine
  schema and dictionary files in part 1, five files of `crates/jayt-cli` in part 2, eight files of `crates/jayt-cli` in part 3, five files of `crates/jayt-cli` in part 4, 29 files of `crates/jayt-py` in part 5, 29 files of `crates/jayt-wasm`, `packages/jayt-js` and the workspace root in part 6a). No history was copied and no jayt
  tree was written. Only the shape of each file was kept. The schemas were rewritten around
  the kit's own results (`rigpack-codec`, `rigpack-io`); each has `x-schema-version` 0.1.0 and a row in
  `spec/schema/versions.json`.

### Mapping (shell)

| jayt path | rigpack path | What was generalised |
| --- | --- | --- |
| `spec/schema/binding_api.schema.json` | `spec/schema/binding_api.schema.json` | The dictionary schema without samples, examples, `if`/`then` rules or the radio-specific machine classes; every function has a `status` (`available` or `planned`). |
| `spec/dictionary/binding_api.json` | `spec/dictionary/binding_api.json` | A pack-neutral dictionary: the R12 functions, the error kinds of the kit, shapes and the generic machine members. The functions with no kit operation yet are `planned`. |
| `spec/schema/build_result.schema.json` | `spec/schema/build_result.schema.json` | Bytes as lowercase hex with their SHA-256; notes in the ADR 0018 object form instead of strings. |
| `spec/schema/convert.schema.json` | `spec/schema/convert.schema.json` | The result of a conversion with the pack and the format of the target, not a radio name. |
| `spec/schema/diff.schema.json` | `spec/schema/diff.schema.json` | The radio is a pack-spelled string; no CLI path form. |
| `spec/schema/dump.schema.json` | `spec/schema/dump.schema.json` | Adds the region list row; the region kinds are the kit's. |
| `spec/schema/info.schema.json` | `spec/schema/info.schema.json` | An open object with the standard facts of the kit; every per-radio fact is left to the format. |
| `spec/schema/machine_results.schema.json` | `spec/schema/machine_results.schema.json` | Rewritten for the driver reports of `rigpack-io` (dry run, written, unchanged, read, live get and set, driver error) instead of the machine action records. |
| `spec/schema/mcp_results.schema.json` | `spec/schema/mcp_results.schema.json` | One definition per tool with a group and a tier; radio-specific values are pack-defined strings or open objects. |
| `crates/jayt-cli/Cargo.toml` | `crates/rigpack-cli/Cargo.toml` | A library crate (no binary, `publish = false`) with an `integration` feature. It depends on `rigpack-spec`, `rigpack-codec`, `serde_json` and `clap`, and on no transport crate. |
| `crates/jayt-cli/src/main.rs` | `crates/rigpack-cli/src/lib.rs`, `crates/rigpack-cli/src/builtin.rs`, `crates/rigpack-cli/src/args.rs`, `crates/rigpack-cli/src/inspect.rs`, `crates/rigpack-cli/src/export_cmd.rs`, `crates/rigpack-cli/src/import_cmd.rs`, `crates/rigpack-cli/src/convert_cmd.rs`, `crates/rigpack-cli/src/verify.rs`, `crates/rigpack-cli/src/util.rs` | Only the shape was kept: `run(args, out, err) -> u8`, the subcommand set, the exit codes and the split between text and `--json` output. The file is rewritten around a static `Product` and the compiled `Kit`, with an extension point described in rigpack's own argument description (ADR 0019). Every file subcommand calls the kit's operations and prints exactly the kit result with `--json`; import and convert check before they write. |
| `crates/jayt-cli/src/yaml_tests.rs` | `crates/rigpack-cli/src/tests.rs`, `crates/rigpack-cli/tests/integration/docs.rs` | The idea of testing the YAML form through the commands. The tests are new: unit tests make their inputs in memory from the synthetic packs; the integration tests compare the exports with the conformance sidecars. |
| `crates/jayt-cli/tests/cli.rs` | `crates/rigpack-cli/tests/integration/read.rs`, `crates/rigpack-cli/tests/integration/extension.rs`, `crates/rigpack-cli/tests/integration/common.rs`, `crates/rigpack-cli/tests/integration/main.rs` | The shape of a test that runs the command line in process and checks the exit code and the streams. The tests run the library entry point over the synthetic fixtures; `identify` is checked against the identify scenarios and `mcp` by its flag checks. |
| `crates/jayt-cli/tests/file_commands.rs` | `crates/rigpack-cli/tests/integration/convert.rs` | The idea of running the file subcommands over fixtures. The convert cases of `conformance/toyclone/convert/` replace the radio files. |
| `crates/jayt-cli/src/radio_cmds.rs` | `crates/rigpack-cli/src/radio.rs`, `crates/rigpack-cli/src/capture_cmd.rs` | Only the shape: the commands `ports`, `read` and `capture decode`, the exit-code table of the driver errors and the opener for a run. A radio is a `RadioEntry` that a product declares for one compiled pack type, so the id and the driver functions come from the pack. The transports are a `RadioIo` value that a test passes through `run_with`. Port classes, hints and the per-radio options are left out. |
| `crates/jayt-cli/src/radio_cmds/write.rs` | `crates/rigpack-cli/src/radio_write.rs` | The shape of the write command: a dry run by default, the refusal before any open, the report. A live write needs `--live` and `--backup-dir`; there is no typed confirmation and no radio allowlist. Every rule of the write is the driver's. |
| `crates/jayt-cli/src/progress.rs` | `crates/rigpack-cli/src/progress.rs` | The renderer: one updating line on a terminal, one line per phase and per ten percent on a plain stream, never on stdout. The unit is bytes of the session. |
| `crates/jayt-cli/src/radio_tests.rs` | `crates/rigpack-cli/src/tests.rs`, `crates/rigpack-cli/src/progress_tests.rs` | The idea of unit tests for the radio commands and the renderer, with no transport. The tests are new. |
| `crates/jayt-cli/src/write_tests.rs` | `crates/rigpack-cli/tests/integration/radio.rs` | The idea of running the write cases through the command. The cases are the recorded sessions of `conformance/toyclone/driver/` and `conformance/toypacket/driver/` behind the fake openers. |
| `crates/jayt-cli/tests/radio.rs` | `crates/rigpack-cli/tests/integration/common.rs`, `crates/rigpack-cli/tests/integration/radio.rs` | The shape of a run that puts a fake radio behind the shell, here only through the Rust API `run_with` and `RadioIo`. |
| `crates/jayt-cli/tests/write.rs` | `crates/rigpack-cli/tests/integration/radio.rs` | The shape of the live-write cases; the refusals come from the driver and the fake radios. |
| `crates/jayt-cli/tests/no_test_hook.rs` | `crates/rigpack-cli/tests/no_test_hook.rs` | The idea of a test that shows the real command line has no test transport. It checks the built-in help and the source of the crate for what could open one. |
| `crates/jayt-cli/src/mcp.rs` | `crates/rigpack-cli/src/mcp.rs` | The shape of the server: a hand-written tool table with closed input schemas and tier-prefixed descriptions, tools that run the command line in process with `--json`, and the output-file rule (a new file unless `force`). The tools are the file tools, `radio_list_ports`, `radio_identify` and `radio_read`; the product's own tools come through `Extension::mcp_tier`. The protocol runs on its own thread and the tools on the calling thread, on the one `RadioIo` that `mcp_with` lends. The server name, version and instructions come from the `Product`. |
| `crates/jayt-cli/src/mcp_write.rs` | `crates/rigpack-cli/src/mcp_write.rs` | The write tier: `radio_write_plan` is a dry run that returns a single-use plan token, `radio_write` spends it. The plan table is rigpack's own (256-bit tokens from the standard library, 600 seconds, at most 16, bound to port, radio, sha256 and options). The live write runs the `write` command with the server's backup directory; the token is the confirmation. Write-tier extension tools use the same flow. |
| `crates/jayt-cli/src/mcp_tests.rs` | `crates/rigpack-cli/src/mcp_tests.rs` | The idea of unit tests for the flags, the tool tables, the schemas and the argument checks. The tests are new and use no fixture. |
| `crates/jayt-cli/src/mcp_write_tests.rs` | `crates/rigpack-cli/src/mcp_write_tests.rs` | The idea of unit tests for the plan table and the order of the checks of `radio_write`. The tests are new; a counting `RadioIo` shows that no refusal opens anything. |
| `crates/jayt-cli/tests/mcp.rs` | `crates/rigpack-cli/tests/integration/mcp.rs` | The shape of a full stdio session. The sessions run in process through `mcp_with` over the synthetic fixtures and the fake radios of `conformance/`; every result is validated against the MCP result schema. |
| `crates/jayt-py/Cargo.toml` | `crates/rigpack-py/Cargo.toml`, `products/testkit/py/Cargo.toml` | Split in two: a library crate over the static `Product` of a product, and the `cdylib` `_testkit` of the test product (`test = false`). Both set `unsafe_code = "deny"`, the one place where the workspace `forbid` is lifted. The dependency is `rigpack-cli`, not a core crate. The feature `fake-radios` of the testkit crate is off by default. |
| `crates/jayt-py/pyproject.toml` | `products/testkit/py/pyproject.toml` | The distribution `rigpack-testkit`: maturin 1.15.0, a static version equal to the workspace version, no `serial` extra, no publish configuration, a dev group with pytest, coverage and jsonschema. |
| `crates/jayt-py/README.md` | left out | See the list below. |
| `crates/jayt-py/python/jayt/__init__.py` | `products/testkit/py/python/rigpack_testkit/__init__.py` | A re-export with a fixed `__all__`: the 11 available dictionary functions, `ports`, `read`, `write`, the exception classes and `__version__`. |
| `crates/jayt-py/python/jayt/_jayt.pyi` | `products/testkit/py/python/rigpack_testkit/_testkit.pyi` | Typed stubs of exactly the exported names; a unit test compares them with the native signatures. |
| `crates/jayt-py/python/jayt/errors.py` | `crates/rigpack-py/src/errors.rs` | One base class and one subclass per `error_kinds` entry, made at module init in Rust with a `kind` attribute; `offset` and `region` on parse errors, `code` and `exit_code` on driver and transport errors. |
| `crates/jayt-py/python/jayt/serial.py` | left out | See the list below. |
| `crates/jayt-py/python/jayt/py.typed` | `products/testkit/py/python/rigpack_testkit/py.typed` | An empty marker file. |
| `crates/jayt-py/src/api.rs` | `crates/rigpack-py/src/api.rs`, `crates/rigpack-py/src/radio.rs` | The file functions run the codec of the kit that the product compiled and convert plain data; the planned functions and the radio-specific ones are left out. `ports`, `read`, `write` and `identify` are new: they run as the own commands of the product through `rigpack_cli::run_with` and return their JSON results. |
| `crates/jayt-py/src/convert.rs` | `crates/rigpack-py/src/convert.rs` | Plain Python data to and from JSON values; adds the bytes-like argument rule (`bytes`, `bytearray`, `memoryview`). |
| `crates/jayt-py/src/error.rs` | `crates/rigpack-py/src/errors.rs` | The mapping of the codec errors to the exception classes. |
| `crates/jayt-py/src/lib.rs` | `crates/rigpack-py/src/lib.rs`, `products/testkit/py/src/lib.rs`, `products/testkit/py/src/fake.rs` | `init(module, product)` in the library, and the `#[pymodule]` with one static product in the testkit crate. The fake radios of the tests come only from the module `fake`, compiled with the feature `fake-radios`. |
| `crates/jayt-py/src/machines.rs` | left out | See the list below. |
| `crates/jayt-py/tests/conftest.py` | `products/testkit/py/tests/conftest.py` | Puts the test support on the path. |
| `crates/jayt-py/tests/contract.py` | `products/testkit/py/tests/support.py` | Rewritten: the dictionary has no samples, so the inputs are made in memory by the fixture generators of the repository and the results are validated against the kit schemas. |
| `crates/jayt-py/tests/support.py` | `products/testkit/py/tests/support.py` | The helpers shared by both tiers, rewritten around the synthetic packs. |
| `crates/jayt-py/tests/integration/conftest.py` | `products/testkit/py/tests/integration/conftest.py` | Marks every test of the folder `integration`. |
| `crates/jayt-py/tests/integration/corpus.py` | `products/testkit/py/tests/integration/corpus.py` | The corpus lists come from `conformance/MANIFEST.json` and from the directories, and must agree. |
| `crates/jayt-py/tests/integration/test_conformance_check.py` | `products/testkit/py/tests/integration/test_conformance_files.py` | The check mutants run in the file test, with the recorded findings. |
| `crates/jayt-py/tests/integration/test_conformance_files.py` | `products/testkit/py/tests/integration/test_conformance_files.py`, `products/testkit/py/tests/integration/test_conformance_convert.py` | Per fixture: detect, the two exports against their sidecars, the lossless round trip. The convert cases are a file of their own. |
| `crates/jayt-py/tests/integration/test_conformance_protocol.py` | `products/testkit/py/tests/integration/test_conformance_protocol.py` | The driver cases run through `_fake.read` and `_fake.write` and end as the case records; no machine runs in Python. |
| `crates/jayt-py/tests/integration/test_sdist_standalone.py` | left out | See the list below. |
| `crates/jayt-py/tests/integration/test_settings_enum.py` | left out | See the list below. |
| `crates/jayt-py/tests/unit/test_contract.py` | `products/testkit/py/tests/unit/test_package.py` | The contract checks against `binding_api.json`: the available functions are exported and the planned ones are not. |
| `crates/jayt-py/tests/unit/test_documents.py` | `products/testkit/py/tests/unit/test_files.py` | Documents, YAML and the plain-data conversion; the tests are new and data-free. |
| `crates/jayt-py/tests/unit/test_files.py` | `products/testkit/py/tests/unit/test_files.py` | Every file function over inputs made in memory. The tests of the radio arguments are new (`products/testkit/py/tests/unit/test_radio.py`). |
| `crates/jayt-py/tests/unit/test_machines.py` | left out | See the list below. |
| `crates/jayt-py/tests/unit/test_package.py` | `products/testkit/py/tests/unit/test_package.py` | Layout, version, exported names, stubs, the source rules of the two crates and the gate of the fake radios. |
| `crates/jayt-py/tests/unit/test_serial.py` | left out | See the list below. |
| `crates/jayt-wasm/Cargo.toml` | `crates/rigpack-wasm/Cargo.toml`, `products/testkit/wasm/Cargo.toml` | Split in two: a library crate (an rlib) over a static `rigpack_codec::Kit`, and the `cdylib` of the test product (`test = false`, wasm-pack's optimiser off). It depends on no transport and no shell crate, so it compiles for wasm32 (ADR 0025). Both set `unsafe_code = "deny"`. |
| `crates/jayt-wasm/src/lib.rs` | `crates/rigpack-wasm/src/lib.rs`, `crates/rigpack-wasm/src/api.rs`, `crates/rigpack-wasm/src/tests.rs`, `products/testkit/wasm/src/lib.rs` | The shape of the glue: plain values in and out, one thrown `{kind, message, offset, region}`. The file functions are a plain-data core with native unit tests; the glue converts and nothing else. The kit comes from `init(&'static Kit)`, called from the test product's start function. The machines, the radio-specific functions and the planned functions are left out. |
| `package.json` | `package.json` | A private workspace root with `packageManager` pnpm 12.15.0 and Node 26. |
| `pnpm-workspace.yaml` | `pnpm-workspace.yaml` | `packages/*` only (no `apps/*`), `autoInstallPeers: false`, and `allowBuilds` entries that are all false. |
| `packages/jayt-js/package.json` | `packages/rigpack-js/package.json`, `packages/rigpack-js/tests/unit/package.test.ts` | A private package `rigpack-js` with one export, no dependencies and no peer dependencies, no keywords, and the nine pinned dev tools, which include vite 8.3.7, the peer vitest needs; a unit test pins the manifest. No browser tier, no playwright, no serial exports (part 6a; the radio layer below adds the optional peer `serialport`, the browser tier and the transports). |
| `packages/jayt-js/README.md` | `packages/rigpack-js/README.md` | Rewritten in radio-neutral words: the kit's file functions, the errors, the build. |
| `packages/jayt-js/eslint.config.js` | `packages/rigpack-js/eslint.config.js` | The same rules; one build directory fewer. |
| `packages/jayt-js/tsconfig.json` | `packages/rigpack-js/tsconfig.json` | Strict ESM options, unchanged. |
| `packages/jayt-js/tsconfig.build.json` | `packages/rigpack-js/tsconfig.build.json` | Unchanged. |
| `packages/jayt-js/vitest.config.ts` | `packages/rigpack-js/vitest.config.ts` | Two projects, `unit` and `integration`, and no browser project; coverage is v8 with lcov output to `coverage/js/` of the repository. |
| `packages/jayt-js/scripts/build-wasm.mjs` | `packages/rigpack-js/scripts/build-wasm.mjs` | Takes the product crate as a required argument and runs wasm-pack once. The second (no-write) build, the wasm-opt step and the binaryen lookup are left out. |
| `packages/jayt-js/scripts/gen-types.mjs` | `packages/rigpack-js/scripts/gen-types.mjs` | The same generator over the kit's schemas (`https://rigpack.invalid/...` ids). |
| `packages/jayt-js/scripts/contract-ts.mjs` | `packages/rigpack-js/scripts/contract-ts.mjs` | Adapted to the kit's dictionary: no action records and no machine classes; the document type is the generated document type, not a union of radio documents; one options interface per available function with optional arguments. |
| `packages/jayt-js/scripts/types.config.json` | `packages/rigpack-js/scripts/types.config.json` | The kit's schemas: document, findings, detect, check report, info, build result, convert, diff and dump. |
| `packages/jayt-js/src/api.ts` | `packages/rigpack-js/src/api.ts` | The 11 available functions in camelCase over the kit's results, with the options of `build` and `convert` of ADR 0024; the planned functions and the radio-specific ones are left out. |
| `packages/jayt-js/src/errors.ts` | `packages/rigpack-js/src/errors.ts` | One `RigpackError` with the dictionary's kinds; a trap of the module is `internal`. |
| `packages/jayt-js/src/index.ts` | `packages/rigpack-js/src/index.ts` | Exports exactly the available functions, the error class and the generated types; no machines, no transports, no capture or driver. |
| `packages/jayt-js/src/types.ts` | `packages/rigpack-js/src/types.ts` | Only re-exports of generated types; the radio keys are left out. |
| `packages/jayt-js/src/wasm.ts` | `packages/rigpack-js/src/wasm.ts` | Loads the module once: bytes from disk in Node, `init()` in a browser. |
| `packages/jayt-js/tests/integration/files.test.ts` | `packages/rigpack-js/tests/integration/files.test.ts` | The fixtures of both synthetic packs: detect, the exports against their sidecars, the lossless build, the regions, the findings and the YAML round trip, through the package imported by its name. |
| `packages/jayt-js/tests/integration/convert.test.ts` | `packages/rigpack-js/tests/integration/convert.test.ts` | The convert cases of the corpus. |
| `packages/jayt-js/tests/support/conformance.ts` | `packages/rigpack-js/tests/support/conformance.ts` | The corpus lists come from `conformance/MANIFEST.json` and from the directories, and must agree. |
| `packages/jayt-js/tests/support/contract.ts` | `packages/rigpack-js/tests/support/contract.ts` | Reads only `spec/dictionary/binding_api.json`. |
| `packages/jayt-js/tests/support/shared-files.ts` | `packages/rigpack-js/tests/support/shared-files.ts`, `packages/rigpack-js/tests/support/synthetic.ts` | Assertions on one fixture with no format-specific branch; the data-free unit tier has its own made-up files. |
| `packages/jayt-js/tests/support/names.ts` | left out | See the list below. |
| `packages/jayt-js/tests/unit/api.test.ts` | `packages/rigpack-js/tests/unit/api.test.ts` | Every function over files made in memory; the tests are new and data-free. |
| `packages/jayt-js/tests/unit/contract.test.ts` | `packages/rigpack-js/tests/unit/contract.test.ts` | The contract checks against `binding_api.json`: the available functions are exported, the planned ones and the machine members are not, and the option-name table is the dictionary's. |
| `packages/jayt-js/tests/unit/errors.test.ts` | `packages/rigpack-js/tests/unit/errors.test.ts` | The error kinds and the mapping of what the module throws. |
| `packages/jayt-js/tests/unit/wasmPackages.test.ts` | `packages/rigpack-js/tests/unit/wasmPackage.test.ts` | The one built package: the glue exposes the eleven functions and the init plumbing and declares no class. |
| `tools/release.py` | `tools/release.py` | Only the five commands bump, check, notes, source-archive and checksums. The version places are the kit's four files and their lock entries; the archive is a deterministic `git archive` of a tag with a fixed gzip header; the product paths of the seed are gone. |
| `tools/tests/test_release.py` | `tools/tests/test_release.py`, `tools/tests/test_release_workflow.py` | New tests over temporary git repositories, with a PyYAML lint of the staged workflow whose command set comes from the tool itself. |
| `docs/RELEASING.md` | `docs/RELEASING.md` | A kit release: a draft with a source archive and checksums; the test product is built as workflow artifacts only; no package registry, no notices. |
| `.github/workflows/release.yml` | `tools/release/release.yml` | Staged outside the protected folder: one Linux proof build of the test product, one release job with write access that attaches only the source archive and `SHA256SUMS`; the pins are checked by `tools/check_action_pins.py`. |

### Left out

- The release part (part 7): the seed's `archive`, `desktop-assets` and `npm-retarget` commands, the notices job and
  `THIRD-PARTY-NOTICES`, the desktop bundles, the web viewer, the three-OS build matrix, the manual npm publish job and
  `workflow_dispatch`, `download-artifact`, the sdist note, and the product name and the `jayt-py` version paths.
- The webserial and node-serial transports and the `serialport` peer of the seed's JavaScript package (5e2), playwright and
  the browser test tier (5e2). They came with ADR 0028 step 2: see the radio layer below.
- The machines and action records of the seed's JavaScript package and its capture and driver modules: JavaScript gets no
  machine and no frame in 5e1 (ADR 0025, ADR 0013).
- The no-write web build, the wasm-opt/binaryen step, the country helpers (`tests/support/names.ts`), the planned
  functions, `THIRD-PARTY-NOTICES`, `apps/*`, and the radio model names, descriptions and keywords of the seed's package.
- The protocol machines of the seed's Python binding (`crates/jayt-py/src/machines.rs`, `tests/unit/test_machines.py`) and its
  Python serial loop (`python/jayt/serial.py`, `tests/unit/test_serial.py`) with the `serial` extra and pyserial: Python
  gets the results of `ports`, `read` and `write` from the path of the shell, never a machine or a frame, so there is
  one session loop (ADR 0024). The machines stay for the wasm binding.
- The radio-specific functions of the seed's binding (the command description, the tone tables, the per-radio link
  settings) and every function that the dictionary marks `planned`: they are absent, not stubs.
- `tests/integration/test_sdist_standalone.py`: the test product is never released, and its path dependencies are
  outside its folder (sdist standalone).
- `tests/integration/test_settings_enum.py`: the settings functions are planned.
- `README.md` of the seed's binding: the test product has no readme.
- The lookup, channels and settings tools of the MCP server (`dict_lookup`, `dict_search`, `command_describe`,
  `channels_get`, `settings_get`, `channels_set`, `channels_delete`, `settings_set`, `spec_version`): they are planned
  with the document edit operations.
- `radio_get_setting`, `radio_get_channel` and `radio_set_setting`: they need per-radio reads and narrow writes that
  rigpack does not have.
- The seed's radio names, its live-write radio list, its model confirmation text and its menu-item tools.
- `--allow-operate` of the seed's `mcp`: the server has two tiers only.
- The radio-specific options of the seed's CLI (`--baud`, `--plan`, `--ex`, `--cat`, `--opt-in`) and the per-radio
  values of `--radio`: a product declares its radios as entries, and the options of one radio belong to its pack.
- The typed `--confirm` of the seed's write: a live write needs `--live` and `--backup-dir` and nothing typed.
- The port classes from USB ids: `ports` lists names and the class `unclassified` until a pack classifies ports.
- The operator hints of the seed's commands.
- The container words of the seed's file handling.
- The live-write radio allowlist of the seed: no list of radios sits in the shell, and nothing at run time widens a gate.
- The script backends of the seed's transports: no option selects a scripted or fake transport; tests pass fakes through
  the Rust API only.
- `crates/jayt-cli/tests/rt_notes_surfaces.rs`: it is radio-specific.
- The per-radio options of the seed's CLI, such as the country and regional defaults and the per-radio format lists.

- Every model name, radio format key, menu, vendor program name, command code and USB id of the seed files.
- The radio enums and the per-radio variants of the tool results; they are pack-defined strings or `details` objects.
- The sample inputs and examples of the dictionary, which named formats of real radios.
- The machine action records and the per-pack machine classes (left to the bindings work, R12).
- The table-edit binding (R21), which follows with the bindings.
- The CLI seed files above were not copied: only their shape was used (see the rows for `crates/jayt-cli`).

### Catch-up and freeze (shell)

The catch-up from the seed `a781aa1` is recorded on 2026-11-27, read-only: jayt's origin/main at the time of the check is
`a781aa1`. `git rev-list a781aa1..a781aa1` lists 0 commits. This covers every shell part (1 to 7), the radio layer of the
JavaScript package and the three delivery steps of ADR 0030. No seeded shell path changed, so there is no change to port,
plan or mark not radio-neutral.

The freeze list is in [SWITCHOVER.md](SWITCHOVER.md#freeze-list-1). The freeze itself (ADR 0010) is a jayt-side
change and waits for the owner's go in jayt.

### Radio layer of the JavaScript package (ADR 0028, step 2)

The jayt transports and their tests are seeded at `a781aa1` (structure only: no radio fact, no model name, no write path).
The seed's JavaScript driver loop (`driver.ts`, `driver.test.ts`) is **not seeded**: ADR 0028 rejects a second session loop in
JavaScript, the pump of `packages/rigpack-js/src/radio/pump.ts` only answers the steps of the one session core in rigpack-io.
`capture.ts` and `capture.test.ts` are planned for a later order.

| jayt path | rigpack path | What changed |
|-----------|--------------|--------------|
| `packages/jayt-js/src/transport/node-serial.ts` | `packages/rigpack-js/src/radio/node-serial.ts` | Opens with the serial settings of the link, applies the controls the core admitted and reports its clock in milliseconds; `serialport` is an optional peer, imported only when a port is opened without an injected constructor. The write-path check and the byte write method are not ported: `send` takes only a `SendFrame` the pump issued. |
| `packages/jayt-js/src/transport/webserial.ts` | `packages/rigpack-js/src/radio/webserial.ts` | The same structure: structural browser types, software flow control refused at open, a rate change by reopen, one read kept pending. No write-path check, no byte write method. |
| `packages/jayt-js/tests/unit/node-serial.test.ts` | `packages/rigpack-js/tests/unit/node-serial.test.ts` | Rewritten over an injected port constructor and the nominal frame. |
| `packages/jayt-js/tests/unit/webserial.test.ts` | `packages/rigpack-js/tests/unit/webserial.test.ts` | Rewritten over a structural port fake. |
| `packages/jayt-js/tests/support/fakes.ts` | `packages/rigpack-js/tests/support/ports.ts`, `packages/rigpack-js/tests/support/radio.ts` | The fake radios themselves come from rigpack-io through the test module; the support files hold only structural port fakes and a scripted session. |
| `packages/jayt-js/tests/integration/protocol.test.ts` | `packages/rigpack-js/tests/integration/radio.test.ts` | The pump over the test module's fakes and the conformance corpus; no copy of transcript or harness logic. |
| `packages/jayt-js/tests/browser/protocol.test.ts` | `packages/rigpack-js/tests/browser/radio.test.ts` | Headless Chromium through playwright, shims of `navigator.serial` and `navigator.usb` over the test module's fakes. |
| `packages/jayt-js/src/driver.ts` | not seeded | ADR 0028: no JavaScript driver loop. |
| `packages/jayt-js/tests/unit/driver.test.ts` | not seeded | See `driver.ts`. |
| `packages/jayt-js/src/capture.ts` | planned | A later order. |
| `packages/jayt-js/tests/unit/capture.test.ts` | planned | A later order. |

The WebUSB transport (`src/radio/webusb.ts`) has no jayt counterpart: it is new and follows ADR 0013.

### Edit API (ADR 0030, delivery step 1)

Five more jayt files at `a781aa1`, read-only through the seed-source input: the document edit module, the get, set and
delete parts of the API module, and three tests. Only their shape was used. The code is generalised to the pack
dictionary (`tables`, `references`, `derived` of `fields.json`); no list name, setting name, enum, layout or model of a
real radio came over, and the tests run against the synthetic fixtures only.

| jayt path | rigpack path | What was generalised |
| --- | --- | --- |
| `crates/jayt-core/src/edit.rs` | `crates/rigpack-codec/src/edit_api.rs`, `crates/rigpack-codec/src/edit_api_tests.rs` | The six functions over a parsed file and its pack dictionary: lists are the dictionary's tables, settings are the fields of the `settings` section, field data (type, choices, range, unit, read-only) comes from the dictionary. A delete and a set that creates an entry go through `Kit::edit` (ADR 0016); a set on a live entry changes fields in place and rebuilds. |
| `crates/jayt-core/src/api/mod.rs` | `crates/rigpack-wasm/src/api.rs`, `crates/rigpack-wasm/src/lib.rs` | Only the get, set and delete parts: thin glue that builds the parsed file from a lossless document and returns plain data, the edited file as bytes under `data`. No edit rule sits in the glue. |
| `crates/jayt-core/tests/edit_lists.rs` | `crates/rigpack-codec/src/edit_api_tests.rs`, `conformance/toyclone/api_edits/`, `conformance/toypacket/api_edits/` | Rewritten against the demo pack (unit tier) and the two synthetic packs (conformance cases of the generators, replayed through the codec and through the built JavaScript package). |
| `crates/jayt-core/tests/delete_channels.rs` | `crates/rigpack-codec/src/edit_api_tests.rs`, `conformance/toyclone/api_edits/`, `conformance/toypacket/api_edits/` | The same, for delete and the dangling-reference refusal. |
| `crates/jayt-core/tests/settings_enum.rs` | `crates/rigpack-codec/src/edit_api_tests.rs`, `conformance/toyclone/api_edits/`, `conformance/toypacket/api_edits/` | The same, for enum and range settings. |

#### Left out of the edit API

- The schema-annotation-based list discovery of the seed: lists are the tables of the pack dictionary.
- The per-radio document schema lookup of the seed: the pack of the parsed file selects its own dictionary.
- The conversion-rule entry defaults of the seed: a new entry gets the `default` values of the field dictionary.
- Every radio list, setting, enum, layout and model name of the seed.
- The Python, CLI and MCP functions: not part of this step. They came with ADR 0031, delivery step 3 (see "Shell
  completion"), and the dictionary has no `shells` key any more.

### UI shell (ADR 0030, delivery step 2)

The 64 files of `packages/ui` of jayt at commit `a781aa1`, read-only through the seed-source input. No history was
copied. The files named "copied" were read for radio facts first and then taken over with only imports and names
adapted; the "generalised" ones keep their shape and take what they show from the API object (the functions of
rigpack-js, handed in by the host) and a neutral Platform. rigpack-ui imports types only from rigpack-js, loads no
module itself and has no write to a radio. Lists, columns, enums, radios and models come from the API object at run
time; the test data are the synthetic conformance files and made-up values in the unit fakes.

| jayt path | rigpack path | What changed |
| --- | --- | --- |
| `packages/ui/README.md` | `packages/rigpack-ui/README.md` | Rewritten. |
| `packages/ui/eslint.config.js` | `packages/rigpack-ui/eslint.config.js` | Adapted. |
| `packages/ui/package.json` | `packages/rigpack-ui/package.json` | Adapted: name, peer dependency on rigpack-js, no menu generator, no e2e script. |
| `packages/ui/src/App.svelte` | `packages/rigpack-ui/src/App.svelte` | Generalised: the API object and the Platform are props; findings come first; no convert tab; the radio tab is the read panel. |
| `packages/ui/src/app.css` | `packages/rigpack-ui/src/app.css` | Copied; adapted names only. |
| `packages/ui/src/browserPlatform.ts` | none (left out) | Left out: the products own their hosts and their Platform. |
| `packages/ui/src/bytemap.ts` | `packages/rigpack-ui/src/logic/bytemap.ts` | Logic module of the shell, copied or generalised as ADR 0030 section 7 says; imports and names adapted, no real-radio fact. |
| `packages/ui/src/channels.ts` | `packages/rigpack-ui/src/logic/channels.ts` | Logic module of the shell, copied or generalised as ADR 0030 section 7 says; imports and names adapted, no real-radio fact. |
| `packages/ui/src/components/BytesView.svelte` | `packages/rigpack-ui/src/components/BytesView.svelte` | Copied or generalised as ADR 0030 section 7 says; the data it shows comes from the API object. |
| `packages/ui/src/components/ChannelGrid.svelte` | `packages/rigpack-ui/src/components/ChannelGrid.svelte` | Copied or generalised as ADR 0030 section 7 says; the data it shows comes from the API object. |
| `packages/ui/src/components/ConvertPanel.svelte` | none (left out) | Left out: conversion between radios is not a function of the shell. |
| `packages/ui/src/components/DiffView.svelte` | `packages/rigpack-ui/src/components/DiffView.svelte` | Copied or generalised as ADR 0030 section 7 says; the data it shows comes from the API object. |
| `packages/ui/src/components/ExportImport.svelte` | `packages/rigpack-ui/src/components/ExportImport.svelte` | Copied or generalised as ADR 0030 section 7 says; the data it shows comes from the API object. |
| `packages/ui/src/components/FileBar.svelte` | `packages/rigpack-ui/src/components/FileBar.svelte` | Copied or generalised as ADR 0030 section 7 says; the data it shows comes from the API object. |
| `packages/ui/src/components/FindingsTable.svelte` | `packages/rigpack-ui/src/components/FindingsTable.svelte` | Copied or generalised as ADR 0030 section 7 says; the data it shows comes from the API object. |
| `packages/ui/src/components/Overview.svelte` | `packages/rigpack-ui/src/components/Overview.svelte` | Copied or generalised as ADR 0030 section 7 says; the data it shows comes from the API object. |
| `packages/ui/src/components/RadioPanel.svelte` | `packages/rigpack-ui/src/components/RadioPanel.svelte` | Copied or generalised as ADR 0030 section 7 says; the data it shows comes from the API object. |
| `packages/ui/src/components/SettingsForm.svelte` | `packages/rigpack-ui/src/components/SettingsForm.svelte` | Copied or generalised as ADR 0030 section 7 says; the data it shows comes from the API object. |
| `packages/ui/src/diffView.ts` | `packages/rigpack-ui/src/logic/diffView.ts` | Logic module of the shell, copied or generalised as ADR 0030 section 7 says; imports and names adapted, no real-radio fact. |
| `packages/ui/src/doc.ts` | `packages/rigpack-ui/src/logic/doc.ts` | Logic module of the shell, copied or generalised as ADR 0030 section 7 says; imports and names adapted, no real-radio fact. |
| `packages/ui/src/env.d.ts` | `packages/rigpack-ui/src/env.d.ts` | Copied. |
| `packages/ui/src/errors.ts` | `packages/rigpack-ui/src/logic/errors.ts` | Logic module of the shell, copied or generalised as ADR 0030 section 7 says; imports and names adapted, no real-radio fact. |
| `packages/ui/src/fileNames.ts` | `packages/rigpack-ui/src/logic/fileNames.ts` | Logic module of the shell, copied or generalised as ADR 0030 section 7 says; imports and names adapted, no real-radio fact. |
| `packages/ui/src/findings.ts` | `packages/rigpack-ui/src/logic/findings.ts` | Logic module of the shell, copied or generalised as ADR 0030 section 7 says; imports and names adapted, no real-radio fact. |
| `packages/ui/src/format.ts` | `packages/rigpack-ui/src/logic/format.ts` | Logic module of the shell, copied or generalised as ADR 0030 section 7 says; imports and names adapted, no real-radio fact. |
| `packages/ui/src/index.ts` | `packages/rigpack-ui/src/index.ts` | `mount` takes the API object and the Platform. |
| `packages/ui/src/logic.ts` | `packages/rigpack-ui/src/logic/index.ts` | The logic entry (`rigpack-ui/logic`). |
| `packages/ui/src/platform.ts` | `packages/rigpack-ui/src/logic/platform.ts` | Logic module of the shell, copied or generalised as ADR 0030 section 7 says; imports and names adapted, no real-radio fact. |
| `packages/ui/src/radio.ts` | `packages/rigpack-ui/src/logic/radio.ts` | Logic module of the shell, copied or generalised as ADR 0030 section 7 says; imports and names adapted, no real-radio fact. |
| `packages/ui/src/session.ts` | `packages/rigpack-ui/src/logic/session.ts` | Logic module of the shell, copied or generalised as ADR 0030 section 7 says; imports and names adapted, no real-radio fact. |
| `packages/ui/src/settingsForm.ts` | `packages/rigpack-ui/src/logic/settingsForm.ts` | Logic module of the shell, copied or generalised as ADR 0030 section 7 says; imports and names adapted, no real-radio fact. |
| `packages/ui/src/store.ts` | `packages/rigpack-ui/src/logic/store.ts` | Logic module of the shell, copied or generalised as ADR 0030 section 7 says; imports and names adapted, no real-radio fact. |
| `packages/ui/tests/integration/app.compare.component.test.ts` | `packages/rigpack-ui/tests/integration/flows.component.test.ts` | Rewritten over rigpack-js built from the test product. |
| `packages/ui/tests/integration/app.files.component.test.ts` | `packages/rigpack-ui/tests/integration/flows.component.test.ts` | Rewritten over the step 1 edit cases of both synthetic packs. |
| `packages/ui/tests/integration/app.radio.component.test.ts` | `packages/rigpack-ui/tests/integration/flows.component.test.ts` | Rewritten over the fake radios of the test module. |
| `packages/ui/tests/integration/componentHarness.ts` | `packages/rigpack-ui/tests/integration/support.ts` | Rewritten: the real API object and an in-memory Platform. |
| `packages/ui/tests/integration/flow.test.ts` | `packages/rigpack-ui/tests/integration/session.test.ts` | Rewritten over the edit cases of both synthetic packs. |
| `packages/ui/tests/integration/radioplan.test.ts` | none (left out) | Left out with the radio plan. |
| `packages/ui/tests/integration/radioread.test.ts` | `packages/rigpack-ui/tests/integration/flows.component.test.ts` | Rewritten as the read flow over the fake radios. |
| `packages/ui/tests/integration/writeflow.test.ts` | none (left out) | Left out with the write flow. |
| `packages/ui/tests/support/conformance.ts` | `packages/rigpack-ui/tests/integration/support.ts` | Rewritten: the conformance helpers live in the integration support module. |
| `packages/ui/tests/support/samples.ts` | `packages/rigpack-ui/tests/unit/support.ts` | Replaced by made-up fakes; no sample of a real radio. |
| `packages/ui/tests/support/writeHost.ts` | none (left out) | Left out: the write test host. |
| `packages/ui/tests/unit/App.component.test.ts` | `packages/rigpack-ui/tests/unit/App.component.test.ts` | Rewritten over the fake API object. |
| `packages/ui/tests/unit/BytesView.component.test.ts` | `packages/rigpack-ui/tests/unit/BytesView.component.test.ts` | Rewritten over the fake API object with made-up values. |
| `packages/ui/tests/unit/ChannelGrid.component.test.ts` | `packages/rigpack-ui/tests/unit/ChannelGrid.component.test.ts` | Rewritten over the fake API object with made-up values. |
| `packages/ui/tests/unit/ConvertPanel.component.test.ts` | none (left out) | Left out with ConvertPanel. |
| `packages/ui/tests/unit/DiffView.component.test.ts` | `packages/rigpack-ui/tests/unit/DiffView.component.test.ts` | Rewritten over the fake API object with made-up values. |
| `packages/ui/tests/unit/ExportImport.component.test.ts` | `packages/rigpack-ui/tests/unit/ExportImport.component.test.ts` | Rewritten over the fake API object with made-up values. |
| `packages/ui/tests/unit/FileBar.component.test.ts` | `packages/rigpack-ui/tests/unit/FileBar.component.test.ts` | Rewritten over the fake API object with made-up values. |
| `packages/ui/tests/unit/FindingsTable.component.test.ts` | `packages/rigpack-ui/tests/unit/FindingsTable.component.test.ts` | Rewritten over the fake API object with made-up values. |
| `packages/ui/tests/unit/Overview.component.test.ts` | `packages/rigpack-ui/tests/unit/Overview.component.test.ts` | Rewritten over the fake API object with made-up values. |
| `packages/ui/tests/unit/RadioPanel.component.test.ts` | `packages/rigpack-ui/tests/unit/RadioPanel.component.test.ts` | Rewritten over the fake API object with made-up values. |
| `packages/ui/tests/unit/SettingsForm.component.test.ts` | `packages/rigpack-ui/tests/unit/SettingsForm.component.test.ts` | Rewritten over the fake API object with made-up values. |
| `packages/ui/tests/unit/component-support.ts` | `packages/rigpack-ui/tests/unit/component-support.ts` | Rewritten over the fake API object. |
| `packages/ui/tests/unit/genMenu.test.ts` | none (left out) | Left out with the menu generator. |
| `packages/ui/tests/unit/models.test.ts` | none (left out) | Left out: it tests the model data of real radios. |
| `packages/ui/tests/unit/radio.test.ts` | `packages/rigpack-ui/tests/unit/radio.test.ts` | Rewritten for the read-only radio logic. |
| `packages/ui/tests/unit/radiostate.test.ts` | `packages/rigpack-ui/tests/unit/radio.test.ts` | Folded into the radio logic test; no read plan. |
| `packages/ui/tests/unit/session.test.ts` | `packages/rigpack-ui/tests/unit/session.test.ts` | Rewritten over the fake API object. |
| `packages/ui/tests/unit/small.test.ts` | `packages/rigpack-ui/tests/unit/format.test.ts`, `packages/rigpack-ui/tests/unit/errors.test.ts`, `packages/rigpack-ui/tests/unit/fileNames.test.ts`, `packages/rigpack-ui/tests/unit/findings.test.ts`, `packages/rigpack-ui/tests/unit/doc.test.ts`, `packages/rigpack-ui/tests/unit/store.test.ts` | Split into one test file per logic module. |
| `packages/ui/tests/unit/writeflow.test.ts` | none (left out) | Left out with the write flow. |
| `packages/ui/tsconfig.json` | `packages/rigpack-ui/tsconfig.json` | Adapted. |
| `packages/ui/vitest.config.ts` | `packages/rigpack-ui/vitest.config.ts` | Adapted: coverage to `coverage/ui/`. |

#### Left out of the UI shell

- ConvertPanel and its test: conversion between radios is not a function of the shell.
- The menu generator and its test: the settings form is built from `settingsGet` at run time.
- writeflow, radioplan and the write test host, with their tests: the shell has no write call, no live flag and no write plan.
- The browser Platform: the products own their hosts and their Platform.
- The e2e folder and the web app: Playwright and the end-to-end harness follow in step 3.
- The model names, read plans, extra keys, command-set options and baud rates of the seed: they come from the descriptors of `radios()` and from the link of a descriptor.

### UI end-to-end test (ADR 0030, delivery step 3)

The 13 files of the end-to-end tier of `packages/ui` of jayt at commit `a781aa1`, read-only through the seed-source input. No
history was copied. Only the shape of the Playwright configuration, of the page helpers and of the flow was taken over. The
page under test is a harness page of rigpack-ui (the App over the API object of rigpack-js and an in-memory Platform), served
by Vite in Chromium; the test data are the synthetic conformance files and the expected case `conformance/toyclone/ui_e2e/`.

| jayt path | rigpack path | What changed |
| --- | --- | --- |
| `packages/ui/playwright.config.ts` | `packages/rigpack-ui/playwright.config.ts` | Adapted: one Chromium project, a Vite web server on a fixed local port instead of a global build. |
| `packages/ui/tests/e2e/README.md` | `packages/rigpack-ui/tests/e2e/README.md` | Rewritten. |
| `packages/ui/tests/e2e/flow.spec.ts` | `packages/rigpack-ui/tests/e2e/edit-export.spec.ts` | Generalised: one flow on the synthetic image; the expected document and file come from the generator's case. |
| `packages/ui/tests/e2e/global-setup.ts` | none (left out) | Left out: there is no app build; the harness page is served from source. |
| `packages/ui/tests/e2e/radio.spec.ts` | none (left out) | Left out: no radio flow and no serial mock in this step. |
| `packages/ui/tests/e2e/radioplan.spec.ts` | none (left out) | Left out: the shell has no radio plan. |
| `packages/ui/tests/e2e/refused.spec.ts` | none (left out) | Left out: the shell has no write. |
| `packages/ui/tests/e2e/start.spec.ts` | `packages/rigpack-ui/tests/e2e/edit-export.spec.ts` | Generalised: the start screen check is the first step of the flow. |
| `packages/ui/tests/e2e/support/fixtures.ts` | `packages/rigpack-ui/tests/e2e/support/corpus.ts` | Generalised: reads the synthetic files and the expected case in Node. |
| `packages/ui/tests/e2e/support/flow.ts` | `packages/rigpack-ui/tests/e2e/edit-export.spec.ts` | Generalised: the steps of the flow are in the spec. |
| `packages/ui/tests/e2e/support/page.ts` | `packages/rigpack-ui/tests/e2e/harness/main.ts` | Generalised: files reach the page through the harness hook, not a file chooser. |
| `packages/ui/tests/e2e/support/serialMock.ts` | none (left out) | Left out: no serial mock. |
| `packages/ui/tests/e2e/support/test.ts` | `packages/rigpack-ui/tests/e2e/edit-export.spec.ts` | Generalised: the spec imports `test` from Playwright directly. |

#### Left out of the UI end-to-end test

- The serial mock: the test has no radio and no port.
- The radio plan, the refused write and every write: the shell has no write call.
- The product web app and its build: the harness page is served from source.
- The Firefox project: the test runs in Chromium only.
- Every radio name and every radio fact: the data are synthetic.

### Binding API completion (ADR 0031, delivery step 1)

The eight files of the lookup, version and describe functions of jayt at commit `a781aa1`, read-only through the seed-source
input. No history was copied. Only the structure was taken over: a lookup and a search that walk the dictionaries by file and
section, a version report, a command describe that joins a dictionary entry with a gate verdict, and the way the Python
binding exports them. Every dictionary the functions walk is a compiled-in dictionary of a pack; the test data are the two
synthetic packs.

| jayt path | rigpack path | What changed |
| --- | --- | --- |
| `crates/jayt-core/src/lookup.rs` | `crates/rigpack-codec/src/lookup.rs` | Generalised: lookup and search over each pack's embedded spec files, with one table of identifier fields; the module holds no dictionary content. |
| `crates/jayt-core/src/spec.rs` | `crates/rigpack-codec/src/lookup.rs` | Generalised: only the version-reporting structure; the versions come from the pack descriptors and the embedded version tables. |
| `crates/jayt-core/src/api/mod.rs` | `crates/rigpack-wasm/src/api.rs`, `crates/rigpack-io/src/explain.rs` | Generalised: the four functions over the product's kit; the gate verdicts of describe come from one generic function over the read-only explain function of the gate. |
| `crates/jayt-core/src/api/tests.rs` | `crates/rigpack-codec/src/lookup_tests.rs`, `crates/rigpack-wasm/src/tests.rs` | Generalised: the tests run on the demo pack and the synthetic packs. |
| `crates/jayt-py/src/api.rs` | `crates/rigpack-py/src/api.rs` | Generalised: the four functions over the product's static kit and radio entries. |
| `crates/jayt-py/src/lib.rs` | `crates/rigpack-py/src/lib.rs` | Adapted: the four functions join the function list. |
| `crates/jayt-py/python/jayt/__init__.py` | `products/testkit/py/python/rigpack_testkit/__init__.py` | Adapted: the four names are exported. |
| `crates/jayt-py/python/jayt/_jayt.pyi` | `products/testkit/py/python/rigpack_testkit/_testkit.pyi` | Adapted: the four signatures. |

#### Left out of the binding API completion

- Every dictionary entry, command code, model name and value of a real radio.
- The per-radio dictionary file names: the files are the kit's own (fields, enums, check, protocol and the others).
- The radio-specific lookup helpers: lookup keys and identifier fields come from the kit's schemas.
- The jayt-side tests that assert radio facts: the tests assert the synthetic packs' own values.

### Port classification and link settings (ADR 0031, delivery step 2)

The four files of the port classification and the link settings of jayt at commit `a781aa1`, read-only through the
seed-source input. No history was copied. Only the structure was taken over: a pure function that classifies described
ports under rules and a pure function that reads a link's serial settings, the way the port lister describes the ports of
the system, and the way the Python binding exports both. Every rule and setting is a made-up value of one of the two
synthetic packs' dictionaries.

| jayt path | rigpack path | What changed |
| --- | --- | --- |
| `crates/jayt-core/src/api/mod.rs` | `crates/rigpack-proto/src/link.rs`, `crates/rigpack-wasm/src/api.rs` | Generalised: the classification and the link settings are driven by the port rules and the transport of each pack's protocol dictionary, in the kit's pack order, with no table in the code. |
| `crates/jayt-py/python/jayt/serial.py` | `crates/rigpack-io/src/serial.rs` | Generalised: the system's ports are described as port descriptions (name, kind, USB ids, description), and nothing is opened. |
| `crates/jayt-py/src/api.rs` | `crates/rigpack-py/src/api.rs` | Generalised: both functions over the product's static kit. |
| `crates/jayt-py/python/jayt/_jayt.pyi` | `products/testkit/py/python/rigpack_testkit/_testkit.pyi` | Adapted: the two signatures and the `include_all` keyword of `ports`. |

#### Left out of the port classification and link settings

- USB vendor and product ids of real adapters: the rules carry made-up values only.
- Port names, baud rates, model and radio names of any real radio.
- The per-radio role texts that said what a port is for.
- The line-signal flag and the `usb_ids` of the link result: the result has the pack, the baud rates, the line format, the flow control and the details only.
- The serial run loop and the port opener: the session core of rigpack-io is the one loop.
- The jayt write refusal: the write gate and the explicit port of a write are rigpack's own.

### Shell completion (ADR 0031, delivery step 3)

The six files of the MCP server, its tests and the Python binding of jayt at commit `a781aa1`, read-only through the
seed-source input. No history was copied. Only the structure was taken over: the tool table with closed input schemas, the
way a tool returns a value, the way the Python binding exports a function and types it, and the way the tests list the
tools of a tier. Every function, argument and text is a rigpack one over the two synthetic packs.

| jayt path | rigpack path | What changed |
| --- | --- | --- |
| `crates/jayt-cli/src/mcp.rs` | `crates/rigpack-cli/src/mcp.rs`, `crates/rigpack-cli/src/lookup_cmd.rs`, `crates/rigpack-cli/src/edit_cmd.rs` | Generalised: the lookup group and the doc tools join the read-only tier of the fixed tool table. The lookup tools run the lookup subcommands. The doc tools run the one edit glue of the CLI and return the edited document as a value. |
| `crates/jayt-cli/src/mcp_tests.rs` | `crates/rigpack-cli/src/mcp_tests.rs`, `crates/rigpack-cli/src/edit_tests.rs` | Rewritten: the table, the closed schemas and the tools over documents made in memory. |
| `crates/jayt-cli/tests/mcp.rs` | `crates/rigpack-cli/tests/integration/mcp.rs`, `crates/rigpack-cli/tests/integration/shells.rs` | Rewritten: the stdio listing per tier and every lookup and api edit case of both synthetic packs through the tools and the subcommands. |
| `crates/jayt-py/src/api.rs` | `crates/rigpack-py/src/api.rs`, `crates/rigpack-py/src/lib.rs` | Generalised: the six edit functions over the product's static kit, with the same results as the wasm glue. |
| `crates/jayt-py/python/jayt/__init__.py` | `products/testkit/py/python/rigpack_testkit/__init__.py` | Adapted: the six names are exported. |
| `crates/jayt-py/python/jayt/_jayt.pyi` | `products/testkit/py/python/rigpack_testkit/_testkit.pyi` | Adapted: the six signatures. |

#### Left out of the shell completion

- Radio and model names in tool texts and argument enums.
- Command codes and example frames.
- Menu, list and setting names and example setting paths.
- The tone lookup tool and its tables.
- The country and region arguments.
- The per-format target lists of the import tool.
- The file-writing edit tools of jayt: rigpack's doc tools return values instead and write no file.
