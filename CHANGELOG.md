# Changelog

Generated from Conventional Commits by `release.py bump`; edit freely before committing.

Not yet released:

- **codec:** an add to a list whose record holds inline sub-records gives the doc_key fields of those sub-records, at any depth, their defaults; before, the add failed with "the edited document does not build". A field without a default is a request error. A duplicate keeps the values of its source.
- **codec:** a refused number of an `id_key` list gives one request error that names the list, the number and the range (a number in use, a negative place, a number outside the range, a value that differs from `at` or `slot`); lists without `id_key` keep their texts. The loader refuses an `id_key` that equals the doc_key of a field of an inline sub-record, and `IdKey::size` no longer overflows for a very wide range.
- **codec:** a table with identity `id` can declare `id_key` (fields schema 1.5.0, ADR 0059) for a list whose numbers the format gives. An add, a duplicate and a set take the number from `at`, from the entry or from the smallest free number; a move is a request error; the returned document is the document of the returned file. The capacity of a list comes from its own place only: when the table path selects no place and another table names the record, no place is the own place, also when the places have the same count.
- **toypacket:** the synthetic pack has a numbered file `tp_numbered` (`.tpq`): six places numbered 1 to 6.
- **codec:** the loader accepts every value form of a document for a constant and a fixed entry of a conversion rule, checks a `bytes` value as a hex string only, and accepts a calculated value with operands from one list and from paths outside a list.
- **codec:** the conversion runs the parts of conversion schema 1.1.0: number maps (one per source list), acceptance checks (`min`, `max`, `in`), `constants` and `fixed_entries`, `enum_fallback`, the text rule (`upper`, `charset`), calculated integers and the note texts of a rule with `{value}`. A conversion takes the options of the target pack (ADR 0047): `Kit::convert_with_options`, the CLI `convert --option NAME=VALUE`, the `options` of the MCP `convert` tool and of the Python and JS `convert`. `Kit::convert` and `Kit::convert_by_key` are unchanged. Rust code that builds `ConversionFilter` or the other public rule types must change: `equals` is now optional and the rule types have new fields. The loader refuses an inconsistent rule, naming the rule key, and a new property in a file of schema 1.0.x. A rule that is valid under 1.0.0 converts as before, except that a number written by a mapping or a calculated value is a step of the target field and inside its range (R5.19), and the loader refuses a constant or fixed number that the field cannot store exactly. ADR 0058.

## v0.3.0 - 2026-12-31

Development tag before 1.0, so that a product can pin a tag that carries the kit schemas at major 1 (the frozen
record of ADR 0041). It is not the 1.0 release: APIs can still change before 1.0.

### Changes a product must know

- **codec:** the capacity of a list comes from the list's own place only (ADR 0057). When several places of a layout store
  the record of a position or id list with different counts and the table path selects none of them, the list has no
  capacity from the file (before, the smallest count limited it, for example to 1). A pack may declare `capacity` on
  such a list, and the loader still refuses it on a slot table and on a list with one place or a place that its path
  selects. The settings edit functions name a setting by its path below `settings`: `settings.level` and `level` are
  the setting `level`, and a grouped setting is `audio.level`. A reference or a derived rule on such a field loads, and
  findings carry the prefix `settings.` once. The prefix is stripped only for a field of a settings record: a tagged
  reference, a member list and a delete that clears a prefixed setting follow the rules of the bare doc_key, and a table
  record keeps its full doc_key.
  A record is a settings record unless it is the record of a table, of a region with a count, or held by a field with a
  doc_key (as element or union case), or inline in one of these; the loader computes this once. The stale tail of a
  counted list is found by the last segment of the list path.
- **toypacket:** the synthetic pack has a dual file `tp_dual` (`.tpd`): a settings record with a prefixed and a grouped
  doc_key and a list of rows whose record a second region stores too. Edit cases replay the add to that list and the
  settings set by the names `squelch` and `audio.level`.
- **driver (breaking, pack interface):** the declaration check also compares the model status that the `model_access` hook returns with the status of the pack's version dictionary. A better status (verified for unverified or unknown, unverified for unknown) ends the run with a `pack` error that names `model_access`, before any line opens, any backup or any frame; an equal or worse status passes as before. `DriverPack` has the new required method `spec() -> &'static Spec`, with no default. One step for a product: implement `DriverPack::spec()` and return the pack's embedded `Spec` (the one its codec uses). ADR 0056.
- **errors:** an error no longer quotes file content (R20.10). Import and build name the document key path with the list
  entry (for example `channels[3].name`), the reason and the sizes, never the value. The same holds for capture text,
  transcript, pcapng, YAML and secrets documents. v0.2.0 could show in an error parts of a file (a capture line, a
  pcapng comment), field values of a document (a channel name, an enum name, a number, the model of a document in the
  template check), the declared `schema_version` of a transcript and, in an import with a secrets document, a secret
  number. The strict hex decoder says "uppercase digit" only for A to F, and a bad control line in a capture states its
  reason once. The last four errors that quoted a value now name the key and the reason: the unknown firmware version of
  the header check, an unknown layout, an unknown pack or format of a document schema or of a channel list request, and
  an unknown table of a directory entry. The errors of a table entry of a packet image name the table and the entry
  index. A pack can use `Codec::encode_entry_sized` for sized records.
- **proto:** the prepared read runs the `connect_step` and `discard_ms` of protocol schema 1.3.0. The connect frame comes first, once, with its own timeout; a failed connect step sends no enter and no leave frame. `discard_ms` is the longest time of a window that drops received bytes before the first frame, on serial and USB packet links. `PreparedHooks` has the provided methods `connect_frame` and `connect_answer`; the machine compares the hooks with the declaration in both directions.

- **gate:** the gate and the reference twin check the checksum kinds `ones16` and `inv_sum8_plus` of protocol schema 1.2.0
  instead of refusing them; a pack must declare schema 1.2.0 or later, and an unknown kind stays refused. The request-write
  reader checks the declared kind too. The new kinds only decide whether a frame matches a layout. toypacket has three
  made-up layouts of them.

- **driver:** an answer bound never widens a gate: identify and the restart probe of a restore run keep the read-path gate of the empty session when their machine reports a bound, a rebuilt gate keeps the target, the opt-ins and the subscriptions, and two reports of one bound keep the smaller value.

- **cli:** a product subcommand that opens a radio takes Ctrl-C and sends the leave frame. A product must opt in:
  declare `Extension::opens_radio`, implement `run_radio` and use an interruptible driver entry with `RadioIo::interrupt`.
  The Ctrl-C check also finds the subcommand when `--json` stands before it. Commands that do not opt in are unchanged.

- **cli:** `report` writes one support report file for a pack developer, from a radio file or from one read-only
  session with a radio (schema `support_report`): versions, identity, public device-info entries, check findings
  without texts, unseen undecoded ranges, unexplained frames and the exchange log, with no frame bytes, secrets,
  private values or decoded values; a range that may overlap a secret is withheld. A failed session still writes it, with the failure and the missing parts. The
  `--capture` file holds the packets of an observed USB endpoint as `observe` lines that replay skips, with the secret of the run masked.

- **restore:** the restore run works over packet radios (`Driver::restore_packets` and its interruptible form); the CLI,
  the MCP restore tools and Python restore accept them, with no port. In the packet restart wait a failed device open is
  waited out; streams are unchanged. toypacket has a made-up restore declaration.
- **driver:** live get, live set and the interruptible live set run over packet transports. A pack lists its set frames
  through `DriverPack::live_set_frames`, so the pre-flight gates them before any line opens. toypacket has made-up live
  items.
- **known limit (list capacity):** when a layout stores the record of a list in exactly one counted place and that
  place belongs to another list, the list still takes the count of that place as its capacity, and the loader refuses
  a declared `capacity` there. An add beyond that count is refused. A later version changes this.

### Schema versions

- `api_edit_case.schema.json` 1.1.0
- `binding_api.schema.json` 1.3.0
- `build_result.schema.json` 1.0.0
- `capture_import.schema.json` 1.0.0
- `check.schema.json` 1.0.0
- `check_report.schema.json` 1.0.0
- `cli_results.schema.json` 1.3.0
- `common.schema.json` 1.0.0
- `conversion.schema.json` 1.1.0
- `convert.schema.json` 1.0.0
- `detect.schema.json` 1.0.0
- `diff.schema.json` 1.0.0
- `document.schema.json` 1.0.0
- `document_validation.schema.json` 1.0.0
- `dump.schema.json` 1.0.0
- `edit_case.schema.json` 1.0.0
- `enums.schema.json` 1.0.0
- `fields.schema.json` 1.4.0
- `findings.schema.json` 1.0.0
- `info.schema.json` 1.0.0
- `lookup_case.schema.json` 1.0.0
- `machine_results.schema.json` 1.1.0
- `mcp_results.schema.json` 1.2.0
- `normalisation.schema.json` 1.0.0
- `normalisation_case.schema.json` 1.0.0
- `pack.schema.json` 1.0.0
- `port_case.schema.json` 1.0.0
- `protocol.schema.json` 1.3.0
- `schema_case.schema.json` 1.0.0
- `support_report.schema.json` 1.0.0
- `transcript.schema.json` 1.0.1
- `ui_e2e_case.schema.json` 1.0.0
- `undecoded.schema.json` 1.0.0
- `version.schema.json` 1.0.0

### Features

- **spec:** conversion schema 1.1.0, rules between two different channel lists; the schema only: the loader refuses a
  rule that uses a new rule part until a later version runs it (9b897ac0)
- **proto:** run the declared connect step and discard window of the prepared read (cb2da5c6)
- **spec:** protocol schema 1.3.0, the connect step and discard window of prepared_read (021d943c)
- **gate:** check the checksum kinds ones16 and inv_sum8_plus (19b391d5)
- **io:** narrow a read-path session bound to the size an answer announces (f2bf2124)
- **spec:** protocol schema 1.2.0, two more checksum kinds of a frame layout (76e3651d)
- **io:** add a prepared read mode that takes the expected size from the prepare answer (e00ab2fd)
- **proto:** declared enter, leave and block retry for the prepared read (447752bf)
- **cli:** add the support report and log observed packets in the capture (e8c80e6b)
- **codec:** accept the unset_value of a field in check, edit and conversion (f00244e6)
- **spec:** protocol schema 1.1.0, the mode and the block retry of prepared_read (3ee80473)
- **spec:** support_report schema 1.0.0, the support report of a pack (db1c66bb)
- **spec:** fields schema 1.4.0, the value that means not set (ADR 0052) (3658d8a0)
- **codec:** return import notes and accept a declared canonical form in the round trip (b0bec2b3)
- **spec:** table name with a substitute in the loader, the shells and the UI (acc2114a)
- **cli:** report the effects of a channels delete in the CLI and the MCP doc result (acbe9e0a)
- **spec:** schemas 1.3.0 for the table name and the delete effects (ADR 0048) (e9ec4fa5)
- **codec:** fire referrer dependency effects when a delete clears a reference (1b6d7105)
- **ui:** let a product add navigation entries and its own views to the advanced shell (4008b136)
- **ui:** add the simplified shell with landing page and guided tasks (08062ccf)
- **codec:** let a pack declare options for export and import (8209c867)
- **ui:** add membership, order and reference editors (41ea3b68)
- **codec:** build the eligible target rule and the references result key (b87f3a3d)
- **codec:** build the tagged reference rule of table edits (c78f7e75)
- **codec:** build the capacity and member minimum rules of table edits (6845f9b8)
- **ui:** grouped settings, findings view and shared states in the advanced shell (d88f7b25)
- **spec:** refuse the list rules of fields schema 1.2.0 until they are built (c7903ef2)
- **spec:** schemas for list limits, tagged references and eligible targets (3d28518d)
- **ui:** finish the channel editor of the advanced shell on SVAR components (8f3f3084)
- **ui:** add the channel editor to the advanced shell on SVAR components (2f78d056)
- **kit:** add list edits add, duplicate, move, set-many and presentation data (d9663f95)
- **spec:** schemas for the list edit functions and field presentation data (2ef19480)
- **spec:** let embed_spec! read the spec from a build output directory (5ebc1828)
- **ui:** add the write panel to the advanced shell with a confirmed plan (7a20ac5c)
- **io:** refuse a live write whose plan differs from the confirmed plan (edd62c64)
- **ui:** add design tokens, the advanced shell prototype and a component-base comparison (b13efc5e)
- **spec:** machine_results and mcp_results 1.1.0, plan_digest and plan-differs (d24b2785)
- **tools:** a load cap for tools/ci.sh in factory gate runs (988c1a44)
- **spec:** transcript 1.0.1, the redaction kind secret also covers a secret echoed by the radio (f445e565)
- **spec:** check every kit schema against the frozen record (ac7e8ba8)
- **spec:** raise every kit schema to 1.0.0 and write the frozen record (2a95bdc4)
- **shells:** take the per-run secret in CLI, Python and JS; MCP refuses unlock runs (da028729)
- **io:** redact the unlock secret in every output as <secret> (transcript 0.1.5) (bdd78204)
- **io:** list decoded event bodies in run reports, information only (e4b0262d)
- **gate:** credential frame class and unlock and re-lock steps (protocol 0.3.33) (ce7c68c9)
- **io:** read runs subscribe after open and cancel before leave behind an opt-in (de4076ae)
- **proto:** event body layout and subscriptions declaration (protocol 0.3.32) (c4bfc09b)
- **proto:** secret operator value and unlock declaration (protocol 0.3.31) (0e05d88d)
- **proto:** mirrored live item, MSB-first bit fields and short/long replies (48e4705c)
- **proto:** read-back record-class scope, verification read and verify-pass marker (e5605f4d)
- **codec:** value coding chosen by a selector field (fields schema 0.1.16) (9e2edbbe)
- **js:** reach Bluetooth-only packs over Web Bluetooth (7fbad622)
- **restore:** run the restore over packet radios (2ad1a600)
- **tools:** add a neutral capability-matrix check for the oracle checks (1e91cdab)
- **io:** identify, read and write a radio over the Bluetooth GATT transport (0759aaf7)
- **driver:** run live get and live set over packet transports (5e985a3a)

### Fixes

- **codec:** compute settings records once and find a list tail by its path (8b2d943a)
- **codec:** strip the settings prefix only for settings records; ADR 0057 (3fc212d6)
- **codec:** take list capacity from the own list and find settings by full path (97020dff)
- **io:** refuse a model_access hook whose status is better than the declared one (d4c60151)
- **shells:** end the MCP session without a panic when the input closes (bb7d021b)
- **codec:** import and build errors name the place and reason, never the value (round 5) (d2821110)
- **codec:** import and build errors name the place and reason, never the value (43b07882)
- **proto:** stop the prepared read after an interrupt during the connect step (8d4e5f11)
- **io:** keep the empty-session gate when an identify machine reports a bound (f7f599cd)
- **io:** a capture or document error must not quote the content of the file (c22f59f3)
- **cli:** let a product command that opens a radio take Ctrl-C (83777330)
- **io:** compare the model access hook with the dictionary too (44b74685)
- **proto:** send the leave frame after a lost or unusable enter answer (dc12c55e)
- **io:** send no second leave frame when a machine repeats its own (3266cb9e)
- **io:** refuse a run when any declaration hook differs from the protocol dictionary (65effc87)
- **cli:** allow the unused mut of the report test on Windows (e4932b51)
- **io:** send the leave frame when an ending drops the machine's unsent leave frame (6dcfe6dc)
- **cli:** withhold every unknown range that may overlap a secret in the report (5d08d033)
- **proto:** send the leave frame before the last progress of a prepared read (72864bca)
- **codec:** find the source field of a not-set value by the layout of the file (9485135e)
- **io:** refuse a write when the radio-owned hook differs from protocol.json (0fa58e29)
- **driver:** refuse a backup folder that accepts no file before any frame (88641d44)
- **ui:** show no document unit on a scaled range hint (1ea5780c)
- **ui:** show no document unit on a scaled substitute (93f1a789)
- **ui:** list only sources opened from a file in the recent-files list (7eb8a816)
- **spec:** load a record field without element as an opaque record (c8c2c8d8)
- **codec:** close review gaps in list limits, tagged references and eligible (e85af6ee)
- **ui:** settle open collection points, show target names in grid cells (9dcf9c11)
- **codec:** do not report an undecoded range that is placed by a derived field (b41a493e)
- **ui:** render one "Other" settings group and let the App cancel a pending open (c787671e)
- **ui:** keep the field id and the mouse selection in the channel editor (42781024)
- **ui:** repair grid keys, finding links, undo and bulk set of the channel editor (4447ad4c)
- **codec:** check edit places before casts and fix adds to id lists (c08841b3)
- **wasm:** refuse a null expectedPlan and pin a golden plan digest (f4b31d0d)
- **rigpack-ui:** show secret fields as the placeholder in the diff view (eb86b87d)
- **rigpack-ui:** keep secret values out of history, effect and error texts (5de4b70b)
- **rigpack-ui:** clear the edited mark when the edited file was saved (67cc92f2)
- **ui:** show redacted secret values as redacted and refuse their edit (f0fe2ada)
- **io:** redact the run's secret where a radio echoes it in a received frame (82894343)
- **release:** list each change once in a new CHANGELOG section (5aa12d0b)
- **ui:** e2e server on a free or configured port, not a fixed one (b5348b45)
- **ci:** add rustup targets for cached dev tools and bump yanked serde (76f3615e)
- **ci:** install the pinned Rust toolchain once before the parallel steps (e9151dea)
- **usb:** refuse reset and set-configuration early on the native Windows backend (1f17ad86)
- **rigpack-js:** take a SendFrame or VendorCall only once on every transport (b12095c2)
- **deps:** serde_json 1.0.157 for RUSTSEC-2026-0649 and RUSTSEC-2026-0650 (c0bc8cad)

### Performance

- **ci:** time each step, add --skip-text-checks and run independent steps in parallel (8be5eade)

### Refactoring

- **gate:** keep the checksum arithmetic inside the gate (5897d0ec)

### Documentation

- **spec:** say which errors name the key and the entry (0016d377)
- say which machines get the leave after an uncertain enter (9cd3f939)
- **adr:** accept ADR 0053, a configuration applied over a base image (91cfa0bd)
- **adr:** correct ADR 0053 with the owner decisions of 2026-12-26 (3507fa18)
- **examples:** fix the adapt steps of the example product (2e8105c3)
- **packs:** add a worked example of a pack and product outside the kit (37a6419d)
- **adr:** ADR 0053, a configuration document applied over a base image (3ef51114)
- **reqs:** correct the wording of R10.1, R10.12, R10.13 and R10.15 (63cab3d1)
- **reqs:** align the driver requirements with ADR 0015, 0027, 0032, 0037 and 0039 (3c3bd0ab)
- **gate:** cite the sources of R9.1 and R9.2, fix the proposal claim, add R9.19 twin test (9ca2c563)
- **reqs:** align the gate requirements with ADR 0012, 0015, 0040 and SAFETY (44d946f7)
- **reqs:** align the codec and protocol requirements with the code (a31ba3bd)
- **reqs:** align the shell and project requirements with the code (181d88b2)
- **adr:** mark ADR 0050 accepted (023e8e12)
- **adr:** accept ADR 0051 and record that the move is built (7f464187)
- **reqs:** move the requirements to OpenSpec and remove SPEC.md (0a31dd97)
- **adr:** accept 0049, a neutral channel profile mapped by packs (3c7647fe)
- **adr:** accept ADR 0048 (3469d5f2)
- **adr:** 0048 repair schema list, follow-up paths and secret refusal (a687bbe3)
- **adr:** 0048 table name declaration with a substitute (2add4cd9)
- **agents:** allow a merge that the owner approves in the dialog (336b8cab)
- **capabilities:** add planned rows F39 to F50 and the editor needs (dd40018b)
- **agents:** agents may enable auto-merge only in an owner-approved night run (deeef5dc)
- **spec:** name the format params as the place for clone stream facts (e0fe0f0d)
- **spec:** describe a block larger than the region it copies as two regions (ad504648)
- **adr:** accept ADR 0044 with the owner's choices (d0e9585c)
- **adr:** propose ADR 0044 for a radio write started from the UI (74697831)
- **adr:** accept ADR 0038 and ADR 0043 (2b88dc3f)
- **spec-notes:** record why the secrets-not-compared hint (#369) is not needed (945c77d8)
- **adr:** propose ADR 0043 for the two UI shells and the R15 delta (7f6d9b48)
- **adr:** accept ADR 0042, oracle use through the factory (cd1962f8)
- **adr:** propose ADR 0042, oracle use through the factory (786e035c)
- **ui:** audit and baseline of the UI shell for the UI workstream (557d2d5b)
- **spec:** word the 1.0 schema freeze and its change classes (66aa4aef)
- **adr:** propose ADR 0041 on freezing the kit schemas for 1.0 (a33a6d19)
- **adr:** mark ADR 0039 and ADR 0040 accepted (397b34f7)
- **adr:** propose ADR 0040 for secret unlock, registration, events, firmware patch (d50cc084)
- **notes:** record the kit schema review against the G4 shapes and 21 open needs (0e76e3a5)
- **usb:** document USB platform limits and give each one a clear error (cea2aeae)

### Tests

- **io:** run the leave and retry tests in both prepared read modes (94c0db9c)
- **driver:** gate unix-only folder test items, add JS and wasm probe tests (1da91807)
- **reqs:** add the tests four requirements name and state secret import in clear (d2729fb7)
- **codec:** give each import_notes test its own probe (42b88eee)
- **tools:** make the failing-parallel-step test of ci.sh independent of host load (42917a48)
- **docs:** find the write panel entry anywhere in SPEC.notes.md (f290d224)
- **ui:** compare source paths with forward slashes on Windows (b3fb2c7b)

### CI

- run the browser tests against a Playwright server and report their skips (668d97a2)
- **tools:** retry the download of the pinned secret scanner (ed06e34f)
- cache cargo and pnpm, run the JS tier, skip text checks on windows (19f294b4)

### Other

- **deps:** bump ws from 8.23.0 to 8.23.4 (25a82781)
- **deps:** bump minimatch from 11.0.10 to 11.0.31 (a1a2b5c0)
- **factory:** read the requirement IDs from openspec/ (9f8ddb3b)
- **reqs:** add the OpenSpec tooling for the requirements (fffa6fcb)
- **spec:** format the 1.3.0 schema-version arm (9ce98f5c)
- **factory:** unit check timeout 1200 s to 2400 s (b205ef93)
- **factory:** move to the factory descriptor .archon/factory.json (profile product) (68317e6f)
- **deps:** remove the stale RUSTSEC-2026-0543 ignore from deny.toml (0ab01172)
- **deps:** raise minimatch to 11.0.10 in the pnpm lockfile (a258750d)
- **factory:** protect the frozen schema record (02dbd93b)
- **factory:** add the third oracle and a capability-matrix check per oracle (769e7c13)

## v0.2.0 - 2026-12-07

Development tag before 1.0, so that products can pin the kit as a git dependency. Not a stable release: schemas and APIs
can still change before 1.0.

No shell reaches a real Bluetooth radio yet: this tag holds the Bluetooth transport and its schema, and the backends
follow in #270 and #271.

### Features

- **Capability matrix:** the ADR 0033 capability rows (F30-F38, P38-P52) are covered (`docs/CAPABILITIES.md`):
  - **Codec:** more container checksum kinds, variable-length file-only attributes per record, copies with declared
    authority and transforms, field dependency rules (edit API, bindings and UI), references by target name, link rings
    and self-index fields, more number scalings, keyed field masking, and a generated document schema per pack with
    validation of an export (CLI `schema` and `validate`).
  - **Reads:** padded fixed-size frames, diagnostic region, prepare-sized and record reads, a read-only file-management
    session, a declared device-info list whose private entries stay out of output, pcapng export and import of
    transcripts with a crash-safe wire log, and a USB interface and endpoint table per product id.
  - **Write safety:** the declared leave frame after any failure once the mode was entered, refusal of writes to
    unverified models without an explicit flag, model compatibility pairs, radio-owned parts laid into the image, a
    secret guard, the sent payload and plan kept before the first write frame, and operator-supplied per-write values
    (also for restore).
- **Interrupt:** read, write, identify and restore can be interrupted in the shells that offer them: Python and the CLI
  (Ctrl-C), and wasm/JS (identify, read and write, by an `AbortSignal`). A write that was sent is still read back.
- **In-use records (ADR 0035):** a counted region can declare which records are in use; byte accounting skips the
  value and field-range checks of unused records.
- **Spec:** `copy_of` may name a region of an embedded format.
- **JS packages (ADR 0036):** a product uses `rigpack-js` and `rigpack-ui` as git dependencies at the kit commit.
  `rigpack-js` loads no module on import: the product hands it over once through `initRigpack`.
- **Bluetooth transport (ADR 0037):** a GATT transport adapter over a backend trait, RFCOMM as a serial byte stream,
  and unsolicited radio events, with protocol schema 0.3.28. The reports and driver errors of identify, read, write and
  restore carry the events.

### Fixes

- **Codec:** unseen content in unknown ranges that list no `values_seen` now gives a warning.
- **Secret scan:** deny patterns that betterleaks cannot compile are skipped.

### Documentation

- **License:** the kit is now licensed as MIT (before: MIT OR Apache-2.0), and the repository is public (ADR 0034).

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
