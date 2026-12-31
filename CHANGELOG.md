# Changelog

Generated from Conventional Commits by `release.py bump`; edit freely before committing.

Not yet released:

- **codec:** the loader accepts every value form of a document for a constant and a fixed entry of a conversion rule, checks a `bytes` value as a hex string only, and accepts a calculated value with operands from one list and from paths outside a list.
- **codec:** the conversion runs the parts of conversion schema 1.1.0: number maps (one per source list), acceptance checks (`min`, `max`, `in`), `constants` and `fixed_entries`, `enum_fallback`, the text rule (`upper`, `charset`), calculated integers and the note texts of a rule with `{value}`. A conversion takes the options of the target pack (ADR 0047): `Kit::convert_with_options`, the CLI `convert --option NAME=VALUE`, the `options` of the MCP `convert` tool and of the Python and JS `convert`. `Kit::convert` and `Kit::convert_by_key` are unchanged. Rust code that builds `ConversionFilter` or the other public rule types must change: `equals` is now optional and the rule types have new fields. The loader refuses an inconsistent rule, naming the rule key, and a new property in a file of schema 1.0.x. ADR 0058.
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
