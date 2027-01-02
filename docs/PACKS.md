# Writing a pack

A pack is a Rust crate that adds one radio family to a product. It holds the radio's spec (JSON dictionaries) and the
code that data cannot express. A product links its packs at compile time from a static list (ADR 0003). No function of
the kit takes a spec, a pack or an allowlist at run time (SPEC R7).

A worked example of a pack and a product in a repository of their own, with git dependencies on the kit at one tag, is
in [`examples/product/`](../examples/product/README.md) (`docs/DEVELOPMENT.md`, "Using the kit crates from a product").

The reference pack is `packs/toyclone` (crate `rigpack-pack-toyclone`). Its radio, the "TC-1", is made up. Every
layout, value and name in it is invented, and it describes no real radio. This page uses it as the example.

## What a pack supplies

- An id and a display name.
- Its spec, embedded with `embed_spec!`: field dictionary, regions, enums, undecoded ranges, check rules, normalisation
  rules, model list, and protocol data (`protocol.json`: transport, framing, block plan, item commands, steps and sequences). The gate (`read_allowlist`, `write_set`, `deny`, opt-ins) is part of the same file (section 9).
- One `Format` per file format: content detection, parse, build and import.
- Extra field types, when a value needs code (`FieldType`).
- Check rules with their own finding codes (`CheckRule`).
- Hooks for the protocol machines (`BlockHooks`, `ItemHooks`) and public constructors of its machines (section 8). The gate matchers and the writable image ranges come with `GatePack` and `DriverPack` (sections 8 and 9).

## Rules for packs

- A pack never loads a spec at run time.
- Every spec statement has an evidence mark and a generic source (the evidence marks rule in `AGENTS.md`).
- A pack passes the unit tier and the integration tier (SPEC R16). The integration tier replays the shared fixtures in
  `conformance/<pack>/`.
- Real-radio facts live in the product's repository, not in rigpack.
- The pack crate and the codec do no I/O and use no `unsafe`.

## The traits (ADR 0008)

The file traits (`Pack`, `Format`, `FieldType`, `CheckRule`) are in `rigpack_codec`. The protocol and driver traits
(`BlockHooks`, `ItemHooks`, `GatePack`, `DriverPack`) are in `rigpack_proto`.

| Trait | What the pack implements | toyclone |
| --- | --- | --- |
| `Pack` | `id`, `display_name`, `spec`, `formats`; optional `field_types`, `check_rules` | `ToyClone`, the static `TOYCLONE` |
| `Format` | `key`, `detect`, `parse(Detected, &[u8])`; optional `build`, `import`, `identify_loose`, `regions`, `views` | `TcImage`, `TcContainer` |
| `FieldType` | `name`, `decode`, `encode` for one element of a field; `value_schema` (defaulted: any value) describes its document value for the generated schema | `TcDigits` (`tc_digits`) |
| `CheckRule` | `key`, `code`, `run(&Ctx)`; optional `formats`, `input` | `TcAccounting`, `TcCopy`, `TcChecksum`, `TcLoadLength`, `TcBitmap` |

A product builds a `Kit` from a static list: `static KIT: Kit = Kit::new(&[&TOYCLONE]);`. `Kit::validate()` checks that
pack ids are unique, that every field type of every spec is built in or registered, that every format of the spec has
a `Format` (and the other way round) and that every check rule uses a code that is defined. Call it in a test of the
product. `Kit::detect`, `parse`, `build`, `import`, `check`, `diff` and `views` then work over all packs.

## Layout of a pack crate

```
packs/toyclone/
  Cargo.toml            depends on rigpack-spec, rigpack-codec and rigpack-proto; feature `integration`
  spec/                 the dictionaries, JSON, validated against spec/schema/
    fields.json           formats, layouts, regions, records, fields
    enums.json            enums
    undecoded.json        byte ranges that no field decodes, with the values seen
    check.json            finding codes and the rule table
    normalisation.json    rules for values a vendor program cannot represent
    version.json          spec version, radios, model list with a `verified` flag
    protocol.json         the made-up serial protocol: transport, framings, block plan, items, steps, sequences
  src/lib.rs            the Spec in a OnceLock, the Pack, the static lists
  src/formats.rs        the Format implementations
  src/image.rs          decode and encode of the regions of a part of a file
  src/digits.rs         the pack field type
  src/rules.rs          the check rules
  src/proto.rs          the protocol hooks (checksum, frames, value codecs) and the machine constructors
  tests/integration/    the conformance replay (feature `integration`)
conformance/toyclone/   fixtures made by tools/make_fixtures.py
```

## 1. The spec: `embed_spec!`

The spec is built once, from files that `include_str!` reads at compile time, and validated against the kit schemas
when it is built:

```rust
pub fn toyclone_spec() -> &'static Spec {
    static SPEC: OnceLock<Spec> = OnceLock::new();
    SPEC.get_or_init(|| {
        embed_spec!("../spec", ["fields.json", "enums.json", "undecoded.json",
                                "check.json", "normalisation.json", "version.json"])
        .expect("the toyclone spec is valid")
    })
}
```

A pack whose build script selects or derives dictionaries builds its spec from the folder that the script filled.
The directory of `embed_spec!` is any expression that the compiler evaluates to a string at compile time, so
`concat!` and `env!` work:

```rust
embed_spec!(
    concat!(env!("OUT_DIR"), "/ble_only"),
    ["fields.json", "enums.json", "undecoded.json", "check.json", "version.json", "protocol.json"]
)
.expect("the spec is valid")
```

`env!` is resolved for the pack's crate. A build script can also compute a path and pass it on with
`cargo:rustc-env`. A path from `OUT_DIR` is absolute; a literal is relative to the file that calls the macro. The
files are still embedded at compile time: a missing file stops the build, and a value that is known only at run time
(a `String`) does not compile. The spec check tool reads source folders only and does not see generated files; the
pack's tests validate them by building the spec. The Bluetooth-only variant of toypacket (`toypacketble`) is the
example: its `build.rs` writes the six spec files of the variant (the five `tpble_*` formats renamed, `enums.json` and
`version.json` as they are, `protocol.json` without `usb` and `ports`) into one folder of `OUT_DIR`, and writes the
gate protocol without `usb` to a separate file.

`fields.json` and `version.json` are required. Another `*.json` file in the list is kept raw (`Spec::dictionary`).
`Spec::new` also checks unique keys, that references resolve, that fields lie inside their records and that the
regions of every fixed layout tile it without a gap.

## 2. The dictionaries

- **Formats and layouts.** `tc_image` has layout `a` (1734 bytes, 16-byte channel records) and `b` (3334 bytes, 32-byte
  records). `models` on a layout says which model codes use it (capability F6). The container `tc_container` has
  `embeds: "tc_image"`.
- **Regions** tile a layout. Kinds: `structure`, `decoded`, `unused`, `zero`, `unknown`. A region with a `record` and a
  `count` is an array of records. `copy_of` marks data stored twice (F10). `doc_form: "b64z"` carries a large raw
  region as zlib and base64 in a lossless document (F21). Layout `b` has its own region keys (`tc_image.channels_b`)
  because its offsets differ. `volatile` lists byte ranges (offsets from the region start) that may change between two
  reads of an idle radio (F23); the spec load refuses empty, overlapping, unordered or out-of-region ranges.
  `record_order` (fields schema 0.1.7, F29) says that the vendor program stores the region's first `reverse_first`
  records in reverse: logical entry `i < reverse_first` is the stored record `reverse_first - 1 - i`, every later record
  stays. The document lists the logical order and the build restores the stored order, so `parse` then `build` stays
  byte-identical; an `index` in the document is the logical one. The pack's decode and encode loops map positions with
  `rigpack_codec::format::walker::stored_index`, and the edit locator does the same. The spec load refuses a
  `record_order` on a region without `record` or `count`, with `reverse_first` above the `count`, and on the record of
  a `tables` entry with `slot` identity (it is not known whether a liveness bit refers to the logical or the stored
  position); each error names the region. The count is fixed by the pack; an order that depends on how many records are
  in use is not declared. Toyclone's layout `c` (made up) shows it.
- **Records and fields.** A field has an offset, a size, a type and a `doc_key`, the dotted path in the document.
  Built-in types: integers of 8 to 64 bits in both byte orders, `bits`, `flag`, `bytes`, `bitmap` (`lsb0` or `msb0`),
  `bcd_le`, `bcd_be`, `ascii`, `utf8`, `utf16le`, `utf16be`, `record`, `union`. Options: `mask`, `scale`, `bias`, `enum`,
  `range`, `unset_value`, `padding`, `char_map`, `count`, `count_from`, `empty_text`, `secret`, `unit`, `default`,
  `default_param`.
  A record can contain another record: the layout-b channel record is the layout-a record plus new fields.
  A field of type `record` without `element` is an **opaque record**: it reserves its bytes and the dictionary models
  no members of it. Its bytes are undecoded bytes like any other: a range of `undecoded.json` can list them, a
  lossless document keeps them as `unknown_hex`, a plain document leaves them out, and a build takes them from the
  template or the region fill. The generated document schema has no property for it. The loader refuses an opaque
  record field that carries `doc_key`, `count`, `count_from`, `default`, `default_param`, `enum` or `mask`, and names
  the field and the option. A pack that wants the bytes as hex in the document uses type `bytes` with a `doc_key`.
- **Defaults, fill and conversion (ADR 0018, F18, F19).** A field may have a `default` (the document value, in the form
  the field decodes to) or a `default_param` (the name of a caller parameter, for example the model code); never both.
  A region may have a `fill` (`0xNN`): the value of every byte of it that no field sets, undecoded ranges included. A
  format with `build_from_defaults: true` can be built without a template. `conversion.json` (optional, in the target
  pack) holds the rules that turn the document of another format into one of this pack.

- **Enums** map a stored number to a name. A code that is neither listed nor in `raw_values` is a `value` finding.
- **Undecoded ranges** list what no field decodes, with `values_seen`. Bytes in such a range are kept as `unknown_hex`
  in a lossless export (F12).
- **Models** (`version.json`): each model code has `verified: true` or `false`. Detection reports `verified`,
  `unverified` or `unknown` (F22).
- **Check rules** (`check.json`): each rule has a key, a code and a severity, so a severity change needs no code change.
- **Normalisation rules**: `writer_step` is a `nearest_value` rule (F16). The generic kinds are in
  `rigpack_codec::normalise`.

### The facts of a clone stream

A radio that clones as a framed stream needs a place for its frame table, checksum rule, address rule and assembly
rule. That place is `params` of the `formats[]` entry in `fields.json`, a free-form object for the facts of the pack's
code. Use one member, `params.wire`. A `wire` property directly on the format entry is refused by the schema (`the
property is not allowed`).

The example is made up, every value is a guess (`?`), and it describes no real radio. It has two frame kinds, a
`sum8` checksum, an address field and an assembly with a range that is never sent:

```json
{
  "key": "demo_image", "name": "Demo image", "radio": "Demo",
  "layouts": [{"name": "image", "size": 16, "models": ["D1"]}],
  "evidence": "?", "source": ["capture"],
  "params": {
    "wire": {
      "evidence": "?", "source": ["capture"],
      "frames": [
        {"kind": "start", "first_byte": "a1", "size": 3},
        {"kind": "data", "first_byte": "b2",
         "length": {"offset": 1, "width": 1},
         "address": {"offset": 2, "width": 1, "order": "be", "meaning": "byte address in the image"},
         "payload_from": 3}
      ],
      "checksum": {"kind": "sum8", "covers": "all earlier bytes of the frame", "stored": "last byte"},
      "assembly": {"image_size": 16, "by": "address", "sent": [[0, 8], [12, 16]], "fill": "ff"}
    }
  }
}
```

The start frame has a fixed size. The size of a data frame comes from its length field. A payload is placed at its
address, not in arrival order. The `sent` ranges end exclusive. Bytes of a range that is never sent (8 to 12) get the
fill byte.

Limits of this place:

- The kit does not read or check the content of `params`. The shape is the pack's choice. The pack's code reads it with
  `Spec::format(key)` and its `params` field, and refuses a missing or malformed member with a spec error. A test of
  the pack proves the assembly on a synthetic stream. Toypacket's container key, `params.xor_key_hex`, is the working
  example of reading `params`.
- The pack writes evidence marks and sources inside `params` itself. The kit checks only the marks of the format entry.
- Nothing in `params` reaches the gate, the protocol machines or the driver. A fact that the pack's `protocol.json`
  already states (`framings`, `frame_layouts`, `block_plan`) stays there, is read from there and is not repeated in
  `params`.
- The kit has no machine for a stream with start and end frames and no generic assembly code. The pack's code
  assembles the image.

The unit test `clone_stream_facts_live_in_the_format_params` in `crates/rigpack-spec/src/tests.rs` loads this example
and checks that `wire` directly on the format entry is refused.

Every dictionary object has an evidence mark (`C` confirmed, `E` empirical, `?` guess) and a generic source. Marks on
synthetic packs are placeholders.

Keep the dictionaries valid with `uv run --group dev tools/spec_check.py` (`just spec`). It validates every
`packs/*/spec/` file against `spec/schema/`, checks `schema_version` against `spec/schema/versions.json`, fails when a
schema changed without a version bump. It checks nothing else: keys, references, tiling, field types, check rules and
protocol and gate rules are checked once, by the Rust loaders (`Spec::new`, `Kit::validate`, `Protocol::from_value`)
when a pack's tests build its spec (`cargo test`).

### Conversion, defaults and notes (ADR 0018)

Three calls of `rigpack-codec` build a file without reading a radio. They never run on a write path (docs/SAFETY.md).

- `Kit::merge_into_template(template, doc)`: the document's values win over the template's bytes; a key it lacks keeps
  the template's; an `unknown_hex` entry replaces the template entries it overlaps. The format's `import` recomputes
  structure bytes and checksums. A document of another model, image size or layout variant is refused.
- `Kit::build_from_defaults(pack, format, model, params, doc)`: a template made from `fill`, the detect constants
  (`bytes_at`, the model code) and the `default` / `default_param` of every field, then the same merge. Refused, with the
  cause named, when the format lacks `build_from_defaults`, the model has no layout, a parameter is missing, a field
  has no default and the document does not supply it, or an unused or unknown region has no `fill`.
- `Kit::convert(source, target_pack, target_format, base)`: the rule of the target pack for the source's pack and
  format maps the plain export of the source (`from` path to target field key and `to_path`, with `enum_map`,
  `replacement`, `multiply`, `filters` and `ignore`), and the result is built over `ConvertBase::Defaults` or
  `ConvertBase::Template`. A `refuse` entry (a note code, optionally at a path) ends the conversion.
  A rule can declare caller parameters (conversion schema 0.1.1, F26): `params` lists objects with a `key`, a `type`
  (only `integer`) and optional `min`, `max` and `doc`, and a field mapping may take its factor from one of them with
  `multiply_param` (instead of `multiply`). The parameters arrive in the `params` argument of `convert`, for the
  template base as well as for the model base; parameters the rule does not declare are ignored. A missing parameter,
  one that is not an integer or one outside `min`/`max` is an `Error::Request` that names the rule and the key (never
  the value), checked before any mapping. The loader refuses a duplicate key, a `multiply_param` that names no param,
  a mapping with both `multiply` and `multiply_param`, a param that no mapping uses and `min` above `max`; each error
  names the rule. Toyclone's rule `image_scaled` shows it.
  Conversion schema 1.1.0 (issue 516, ADR 0058) adds optional parts. A new property in a file that declares schema 1.0.x
  is refused, and a rule that is valid under 1.0.0 converts as before, except for the rounding and limit rule below.
  A number that a mapping or a calculated value writes to a number field is a value on a step of the field (its scale
  counted from its bias) and inside its range, under every schema version (R5.19): a value between two steps takes the
  nearest step at or below, then the range limits apply, with one `out-of-range` note. A field of a pack type is not
  rounded. The loader refuses a number in a constant or a fixed entry that the field cannot store exactly.
  - `number_map` (a list, one map per source list): `list`, `source_key`, `target_key` and `ranges` (`from`, `count` of 1
    or more, `to`), and an optional `note`. The map runs before the `filters`. An entry outside every range or without a
    number is dropped with an `entry-dropped` note. When two entries have one target number, the first one stays. The
    target list holds the mapped entries in ascending order of target number, with no empty entries; each holds its
    number at `target_key`. The capacity of the target counts the mapped list. Over a template the mapped list replaces the
    template's list as a whole: a key without a mapped value, constant or fallback takes the default of its target field
    (the field of the record of the target list, never of another counted list) with a `defaulted` note, or the conversion is refused and names the field, and a template value is never used by
    position. The import refuses a list shorter than the region count, so the mapped list is padded with default-only
    entries up to that count; no entry of the template's list is kept. When the source has no such list, the
    template's list stays. The loader refuses ranges that overlap (in the
    source or in the target numbers), two maps for one list, a count below 1 and an unknown `target_key`.
  - `filters` also take `min` and `max` (inclusive integers) or `in` (a list of values); an entry whose value fails the
    check or is missing is dropped. The checks run in the order of the rule and the first one that fails gives the one
    note.
  - `constants` (`to`, `to_path`, `value`) fix a key; a path with `[]` fixes it in every converted entry; the place of an entry that a
    filter or a map dropped takes no constant. A value from
    the source replaces a constant, and a constant wins over the defaults and the template. `fixed_entries` (`list`,
    `entry`) put an entry into a mapped target list at the position of its number; a mapped entry with the same number
    replaces it. A fixed entry beyond the capacity of the target list gives one `entry-dropped` note that names the list
    and the capacity. The loader checks the value of a constant and of a fixed entry against the target field and
    accepts every form that a document can hold: a number in the range (on the half step for scale 0.5), an array of
    single values for a counted field, the `zero_value` and the `unset_value` of the field, a text as a string or
    `{"hex": ...}` (null with `empty_text`), an enum name or an integer code in the range, the enum names of the cases
    of a `value_select`. A value of the wrong type is refused; a `bytes` field takes a hex string only. A field of a pack
    type that the spec cannot judge is left to the pack. The loader also refuses two fixed entries with one number, a
    `calculated` value whose operands come from different lists, whose first source is outside the list of another
    operand, or that has a list operand and a target outside a list, and a number map range that ends beyond the
    64-bit integers. One list plus paths outside a list is valid. A fixed entry key that is no field of the target
    list loads and goes to the pack's import. The pack may check it. A key that the pack does not know has no effect
    and gives no message.
  - `enum_fallback` (with `enum_note`) of a field mapping: the target enum name for every source value without a partner,
    with an `enum-unmapped` note.
  - `text` of a field mapping: `upper` and `charset` (the characters that stay; the loader refuses an empty set) change
    the text before the length cut and give one `text-charset` note. `replacement` keeps its meaning.
  - `calculated` (`to`, `to_path`, `sources`, `note`): the first source that applies gives the integer. A source is a
    field (`from`), or a field plus (`plus`) or minus (`minus`) a second field or a constant; `sign_by` and `sign_map`
    select plus or minus by a selector field. The result goes through the target range. When no source applies, the
    target keeps its default or the template's value and the conversion gives a `field-missing` note.
  - A `note` text may hold `{value}`, the dropped or changed value (a secret field shows no value). Without a rule text
    the kit uses its own text. A text without the entry index lets the summary of notes count equal texts. No new note
    code is added.
  A conversion takes the options of the target pack (ADR 0047): `Kit::convert_with_options`, the CLI `convert --option
  NAME=VALUE`, the `options` of the MCP `convert` tool and of the Python and JS `convert`. `Kit::convert` and
  `Kit::convert_by_key` use the defaults of the pack. Toyclone's rules `image_numbered` and `image_fallback` show the parts.

A source value that equals the `unset_value` of its source field (the field that the document path of the rule line's
`from` names in the source pack) means "not set". If the target field has an `unset_value`, the target gets it; `multiply`
and `multiply_param` do not apply and there is no note. If the target field has none, the mapping writes no value, the
target keeps its default or the template's value, and one `out-of-range` note names the path (a secret field's note has
no value). Any other source value converts as before, also when the number equals the target's `unset_value`. The
source field is looked up in the records that the layout of the source file places. If no field is found at that path, or
more than one (the section holds every key of two records that both have the key), the source value has no `unset_value`
and converts as before. Counted fields are copied as before. Toyclone's rule `container_unset` shows both cases.

Every call returns notes: `{code, path, from, to, text}` with the codes `out-of-range`, `enum-unmapped`,
`text-charset`, `text-truncated`, `field-missing`, `entry-dropped`, `defaulted` and `rewritten` (the format wrote another
value than the document holds, ADR 0050; a conversion rule cannot refuse on it). Notes never block; a secret field has
no value in its note. The toyclone cases are in `conformance/toyclone/template/` and `conformance/toyclone/convert/` (made by
`tools/make_fixtures.py`) and run by `rigpack_conformance::convert::run` from the pack's integration tests.

## 3. A format

A `Format` reads and writes whole files. The codec does the work per record; the format says which record goes to
which section of the document.

- `detect(&[u8]) -> Option<Detected>` works by content only. toyclone tests the magic (`TCIM` or `TOYC`), reads the
  model code, takes the layout from the model list and requires the exact file size. It records the model with
  `Detected::with_model(spec, code, offset)`, which sets the status from `version.json`. A model code that the pack
  does not list is placed by the file size and gets the status `unknown`.
- `identify_loose` is a weaker test (the magic only). `Kit::check` uses it so that a truncated or padded file still gets
  its findings.
- `parse(detected, bytes)` receives the detection of the caller (`Kit::parse` passes the one from `Kit::detect`), so
  the format does not detect again. It returns a `Parsed` with a `Decoded`: the plain document (secrets redacted), the
  keys that only a lossless export adds (`unknown_hex`, residual bits), the `info` facts and the secret values. No
  trait method takes a spec except `regions`; a format reaches its pack's static spec itself.
  `rigpack_codec::format::decoded_parse` builds the document envelope and the result: `radio` (from the detection),
  `pack`, `layout` and `source` {format, file {size, sha256}} come first, then the pack's sections in the order the
  pack gives them. It sets `Detected.pack` and fills the `info` facts (format, layout, model code and status);
  `Parsed::with_info` replaces them.
- `build` has a default: export the lossless document, put the original secrets back and call `import` with default
  options. So `parse -> build` is byte-identical, stale slots included (F11), as long as `import` is. toyclone and
  toypacket do not define `build`. Data stored twice is written from the original (`apply_copies`). The container
  checksum is recomputed. A format without `import` gets `Error::Unsupported` from the default `build`, and
  `Kit::check` skips the round trip with a note.
- `import` builds a file from a document. A plain document is accepted: what it lacks (residual bits, unknown ranges)
  becomes zero. A document with redacted secrets needs a secrets source (see below).
- `import_with_notes` (optional, ADR 0050) builds a file like `import` and returns the notes of the format next to the
  bytes: a `rewritten` note when it wrote another value than the document holds. The default calls `import_with_seeds`
  and returns none. `Kit::import_with_notes`, `Kit::merge_into_template`, `Kit::build_from_defaults` and `Kit::convert`
  pass the notes on, after their own. Template merge and build from defaults hand no seed source to the format. A
  `rewritten` note of a build from defaults counts only for a path that the caller's document holds, because the
  defaults put their own value into the template. toyclone's container returns one for `container.load_len`.
- `canonical_ranges` (optional, ADR 0050) names, for a parsed file, the byte ranges that the format writes in a
  canonical form, each with a text. The default names none. The kit does the comparison in `Kit::check`: when the rebuilt
  bytes have the length of the file and every differing byte lies inside a named range, there is no round-trip finding
  and the text of each range with a difference is a note of the report. Any other difference keeps the round-trip
  finding at the first differing byte, and the report has no canonical note. An empty range, and a range that does not
  lie wholly inside the file, have no effect. Name only bytes whose spellings parse reads as equal; toyclone names the
  padding of the note text of its linked file (spaces or zero bytes, a build writes spaces).
- `views` (optional) names the byte views of a file for `dump` and `diff`. toyclone returns the container and the image
  inside it.

`image.rs` shows the pattern: `decode_part` walks the regions of a format and layout, decodes records with
`Codec::decode_record`, collects `unknown_hex` entries with `segment` and `unknown_entry_for`, and `encode_part` does
the reverse with `Codec::encode_record` and `apply_residual`. A container reuses it for the image at an offset.

An error about a value of the document names the key path and the reason, never the value (SPEC R20.11). For an entry
of a list the path holds the entry index (`channels[3].name`). A pack gets the index into the path when it encodes the
entry with `Codec::encode_entry`, or with `Codec::encode_entry_sized` for a record whose size the pack found at run
time. `Codec::encode_entry` does not cover the
residual bits of an entry: a pack that wants the entry in such an error adds the prefix itself. toypacket does this for
its tables and names the entry of its directory (`directory[2].table`).

### Pack options (ADR 0047)

A pack declares the choices of export and import in code, with `Pack::options`. The default is no option. Each
`PackOption` has a `name`, a non-empty list of `values`, a `default` and a one-line `description`. The pack-list check
(`Kit::validate`) refuses two options with one name, a default that is not one of the values, an empty value list, a
repeated value, and a name or value that is not a lower-case key. `Kit::pack_options(id)` returns the list. No
declaration comes from a file, the environment or a caller.

The kit checks the given values against the pack that owns the file or document, before the format runs. An option that
the pack does not declare, or a value that the option does not allow, is a request error; it names the option, and for a
value also the value and the allowed values. The kit then fills every option that the caller left out with its default.

A format reads the values in two places:

- Export: override `Format::export_with_options`. `Kit::export` calls it.
- Import: `ImportOptions::options`. `Kit::import`, `Kit::merge_into_template_with` and `Kit::build_from_defaults_with`
  fill it. `Format::build` calls `import` with no values, so treat a missing value as the default.

Without options the result must be byte-identical to a result without this mechanism.

Example: toyclone declares `region` with the values `a` (default) and `b` (`packs/toyclone/src/region.rs`). Region `b`
has a made-up transmit shift of 600 kHz. An export with `b` adds the derived key `tx_hz` to each channel. An import
does not write `tx_hz`, and refuses a value that is not `rx_hz` plus the shift of the chosen region. The pack adds
`tx_hz` to its generated document schema as an optional key.

The shells pass the values as `--option NAME=VALUE` (CLI `export` and `import`) and as `options` (MCP `file_export` and
`file_import`, Python `export` and `build`, JS `exportDocument` and `build`).

## 4. A field type

The generated document schema (ADR 0033 WP6) comes from the dictionaries: `Format::document_schema` has a default over the regions of the format. A format whose code puts together the regions of several formats, or adds document keys, overrides it by calling the public helpers of `rigpack_codec::doc_schema` (`record_obj`, `region_sections`, `attribute_sections`, `document`) with its own section names; it never holds a hand-written schema of fields, types or enums. A pack's integration tier runs `rigpack_conformance::schema::run` over `conformance/<pack>/files/` and `conformance/<pack>/schema/`.

A value that data cannot describe gets a `FieldType`. `tc_digits` is a packed digit string: 4 bits per digit, `*` is
0xA, `#` is 0xB, and the nibble 0xF ends the string (F9). The codec gives `decode` and `encode` the bytes of one
element. A problem is reported with `Error::field_type(..)`; the codec adds the offset and the region. Register the
type in `Pack::field_types()`. `Kit::validate` fails on a type that nobody registers.

## 5. Check rules

`Kit::check` runs the pack's rules in order, then a generic round-trip rule. A fatal finding ends the check. The round
trip accepts a difference that lies only inside the ranges of `Format::canonical_ranges` (ADR 0050, section 3) and reports
it as a note. A pack
usually lists:

- `rigpack_codec::check::accounting`, the generic byte accounting: size and tiling (`structure`), non-zero bytes in a
  `zero` region (`unknown-bytes`), unseen content in a listed unknown range (`known-undecoded`, a warning), enum and
  range violations and off-grid steps (`value`, see below), version strings from the rule `known_version` (`unknown-version`). `TcAccounting` calls
  `account` for the file and, in a container, for the embedded image at its offset. The rule `ByteAccounting` takes the
  regions of the detected format from `Format::regions` (`Ctx::format`), so a format whose record sizes are known only
  at run time (toypacket) gets run-time strides (`record_stride`): a field that does not lie wholly inside the stride
  is skipped, as in `Codec::decode_record_sized`. Without a format it falls back to the regions of the spec.
- Undecoded ranges and derived fields. The accounting skips a range of `undecoded.json` of kind `unknown` or `zero`
  that is placed only by a `field` with the field property `derived: true`, because another field already covers
  those bytes. It checks a range on a field that is not derived, and a range with its own `regions`, `offset` and
  `size` (also when it names a derived field), as usual. The field property `derived: true` is not the top-level
  `derived` list of `fields.json`, which describes values that the kit recomputes on a table edit.
- The value rules of the accounting. An enum code that the enum lists neither as a value nor as a raw value is the rule
  `field_enum`; a number below `min`, above `max` or off the `step` grid is the rule `field_range`, except exactly the
  field's `unset_value` (below). Each has its own
  entry in `check.json` (code, severity, `fatal`). `field_value` is kept as a compatibility alias: the kit takes the
  entry of the specific key, else the entry of `field_value` (the finding then keeps the name `field_value`), else the
  defaults (code `value`, severity error, under the specific key). A finding carries `path`, the dotted document path
  of the edit functions, when the spec gives one: `<table path>.<i>.<doc_key>` for a field of a table record (`i` is the
  logical index, the inverse of the stored record order), with the parent's `doc_key` and the element index for a
  sub-record and the element index for a counted value, and `settings.<name>` for a field the settings edit
  functions treat as a setting (once: a `doc_key` that starts with `settings.` adds no second prefix). No path for a record that is neither, for a field without a `doc_key`, or for a format
  embedded in a container.
- Rules with their own codes. toyclone has `bad-checksum` (the container sum), `bad-load-length` (the stored load length), `bitmap-inconsistent` (a skipped slot
  that is not used, a used slot with the placeholder name) and a `structure` rule for the settings copy.

A check of a radio document (JSON or YAML) runs only the rules with `input() == Document`. A pack without such a rule
gets the note `no document checks for this pack` in the report, so that an empty result does not look clean without
saying why.

The engine itself adds a warning for a model that is `unverified` (`unverified-model`) or `unknown` (`unknown-model`).
A finding has a code, a severity, a rule key, an offset in the file and a region key. Use `Ctx::finding(rule, ..)` or
`Ctx::emit(rule, defaults, ..)`: code and severity then come from `check.json`. A secret value must never appear in a
message.

## 6. Secrets

A field or region with `secret: true` is redacted in every export (`{"redacted": true}`) and never appears in an
error, a finding or a log. A lossless export also writes a secrets document (`Parsed::secrets_document`). An import
fills the markers from `SecretsSource::Document`, from `SecretsSource::Original` (the secrets of an original file) or it
refuses (`SecretsSource::Refuse`). toyclone marks the lock code in the settings (a 4-digit BCD number). Call
`secrets::redact_record` after decoding a record.

## 7. Fixtures and tests

- `tools/make_fixtures.py` generates `conformance/toyclone/` and `conformance/MANIFEST.json`. It builds the bytes and
  the expected documents from its own copy of the made-up facts, in Python, and never calls the Rust code, so the two
  check each other. `--check` regenerates in a temporary directory and compares. The b64z blob uses zlib stored
  blocks, so the files are the same on every platform.
- `conformance/toyclone/files/` holds, for each fixture: the bytes, `plain.json`, `lossless.json`, `secrets.json`,
  `detect.json` and `findings.json`. `check/` holds mutants with the expected findings (code, offset, region).
  `normalisation/` holds normalisation cases.
- Unit tests sit next to the code (`src/tests.rs`) and use no fixture files. The integration tier is
  `tests/integration/main.rs`, behind the feature `integration`. The generic checks come from the shared runner (see
  below); the pack's file keeps only its own cases (diffs with a known edit, layouts, containers, secret scans,
  volatile spans, recorded frames, the fake radio). Run it with
  `cargo test -p rigpack-pack-toyclone --features integration`.
- A pack's tests read only that pack's fixtures. The one test that reads both synthetic packs (detection with both in
  one kit) lives in the integration tier of `rigpack-conformance`.

### The shared runner and the gate-corpus replay

`crates/rigpack-conformance` is a dev-only crate (`publish = false`, only ever a `[dev-dependencies]` entry). A pack
adds it as a dev-dependency and calls it from its integration tier:

```rust
static KIT: Kit = Kit::new(&[&TOYCLONE]);

#[test]
fn the_shared_runner_passes_over_every_toyclone_fixture() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/toyclone");
    let s = rigpack_conformance::files::run(&KIT, &root, &["tcimg", "tcx"]);
    assert!(s.normalisation >= 4);
}

#[test]
fn the_gate_corpus_replays_against_the_toyclone_gate() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/toyclone");
    let n = rigpack_conformance::replay::<TcGate>(&root.join("gate/corpus.json"));
    assert!(n.exact > 0 && n.refined > 0 && n.narrowed > 0);
}
```

`files::run` takes the kit, the pack's fixture directory `conformance/<pack>/` (its name is the pack id) and the
extensions of the pack's byte files (the `Format` API has no extension list). For every fixture of `files/` and `check/`
it checks detection by content against `detect.json`; the plain and lossless documents against their sidecars, after
b64z normalisation (every `b64z` entry compared by its decoded bytes); parse -> build and the secrets document; the
lossless import with secrets from the secrets document, from the original, through JSON text and through YAML; the
refusal of an import without secrets (an error naming `redacted`); the plain import; the findings of every fixture and
mutant, with a clean base for each mutant that differs from it; the result schemas (`ok` is "no error finding"), also
for the `*.plain.json` documents; no round-trip finding and no notes on a clean fixture; every case of
`normalisation/` when the directory exists; and every manifest entry under `<pack>/` against its sha256 and size, with
the recursive file count of `conformance/<pack>/` equal to the number of entries. It returns counts (fixtures, mutants,
documents, normalisation cases, manifest entries, findings by code) for the pack to assert on, and panics at the first
failure with the fixture's name and, for a document, the path of the first difference.

`replay::<G>` builds `Gate::<G>` for every configuration of a corpus, maps each Rust decision to the corpus form and
returns the counts of exact, refined and narrowed cases, the refined twin admits and the admitting entries (rules
below, in section 9). The helpers a pack's own tests need (`fixtures`, `sidecar`, `json_file`, `export`,
`import_with`, `rows`, `assert_same`) are public, so no pack carries a copy of them.
- `conformance/toyclone/proto/` holds the recorded frame sequences of the protocol (section 8). The integration tier
  replays each one, in the integration tiers of `rigpack-proto` and `rigpack-io` and in
  `every_recorded_frame_is_admitted_on_the_path_of_its_machine` in `packs/toyclone/tests/integration/main.rs`.
- Coverage floors are in `tools/coverage_floors.json`. The pack and `rigpack-proto` have 90 percent each.

## 8. The protocol and its machines

`rigpack-proto` (sans-IO) runs a protocol as a machine: events in (`start(now)`, `feed(bytes, now)`, `tick(now)`,
`disconnected()`; the caller passes the time), actions out. A pack gives it data and hooks:

- **Data**, `protocol.json` in the pack's `spec/` (kit schema `protocol.schema.json`, the single definition): the serial settings
  (`transport`), the `framings` (terminator, length-prefixed, fixed-size), the `block_plan` (image size, block size,
  ordered read and write ranges; ranges that overlap or leave the image are refused when the spec is loaded), the live
  `items` (get and set command texts, answer prefix, form of a set answer), the `steps` (the framing and the timeout of
  one answer) and the `sequences` (ordered step lists, `block_clone` or `live_memory`). From schema 0.2.0 the same file
  holds the gate rules and the image write policy (section 9).
- **Hooks**, in code: for a block clone, `BlockHooks` (ident request and check, block read request and answer with its
  checksum, block write frame and ack, optional end frame, and from schema 0.3.2 the optional rate change:
  `rate_change_request(rate) -> Option<Vec<u8>>` and `check_rate_change(answer)`, by default none and accepting); for
  live memory, `ItemHooks` (value encode and decode).
  The pack exposes public constructors for its machines (`proto::clone_read`, `clone_write`, `live_get`, `live_set` in
  toyclone). The `Pack` trait does not change in this change: `Pack::machines()` (ADR 0008) would make `rigpack-codec`
  depend on `rigpack-proto`, so it comes with the gate.

The actions, in order: `Configure` (the serial settings, once, before the first `Send`; after that only directly after
an accepted rate-change answer, first in its batch and before the next `Send`), `Send` (frame bytes, always
followed by a `Wait` with the deadline `now` plus the step's timeout), `Progress` (step, done, total), `SaveBackup` (the
write run's full backup image, before the first block write), and exactly one `Done` or `Failed` at the end. After that
the machine returns nothing.

**The frame bytes of a `Send` are not a transport value.** Only the gate may turn frame bytes into the values that a
transport accepts (R9, section 9): `Gate::gate_actions` turns every `Send` into a `GatedFrame` on the path of the run.

A block-clone read runs `ident`, then every read block in plan order, and ends in `Done(Image)`. A write takes only an
`ApprovedImage` of the write policy (section 9). It runs `ident`, a full backup read (`SaveBackup`), every write block
with an ack after each, the optional end frame, and ends in `Done`. A backup block that differs from the backup the
image was approved against ends the run in `Failed(unexpected-answer)` at that block, before any write frame. A write of
an image of the wrong size ends in `Failed(image-size)` before any `Send`. A live get sends one
command per item key and ends in `Done(values in request order)`; a set sends one command per pair and checks each
answer. A command is sent only after the answer to the previous one. A key that the spec does not list is refused when
the machine is built, before any `Send`.

### Failure reasons

A closed list with stable codes (`rigpack_proto::Reason`). Each `Failed` carries the step name and, where it applies,
the block address or the item key.

| Code | Meaning |
| --- | --- |
| `timeout` | A deadline passed with no complete answer and nothing buffered. |
| `nak` | The radio refused a frame. |
| `short-answer` | A deadline passed with a partial answer buffered. |
| `checksum` | The checksum of the answer is wrong. |
| `disconnected` | The caller reported a disconnect. |
| `unexpected-answer` | A complete answer of the wrong form or ident (or a frame that the framing cannot cut). |
| `image-size` | The image to write does not have the size of the plan. |

### USB settings (schema 0.3.0)

A pack whose radio talks over USB bulk endpoints adds the optional `usb` object to `protocol.json` (schema
`protocol.schema.json` 0.3.0; since 0.3.1 the serial `transport` object is optional when `usb` is present, see the
toypacket protocol below). `rigpack-proto` loads it into
`UsbSettings`; `rigpack-io` (feature `usb`) opens the device with it. A dictionary must follow the kit's minor version
before 1.0, so a 0.2.0 dictionary moves to 0.3.0 with no other change. A made-up example (ids and endpoints are
guesses, `[?]`):

```json
"usb": {
  "match": {"vendor_id": 4660, "product_id": 22136},
  "interface": 0,
  "endpoint_out": 2,
  "endpoint_in": 129,
  "in_buffer_size": 64,
  "send_timeout_ms": 500,
  "recv_timeout_ms": 500,
  "zero_length_packets": false,
  "reset_on_start": false,
  "reenumeration": {"attempts": 3, "interval_ms": 200},
  "evidence": "?",
  "source": ["capture"]
}
```

`endpoint_out` has the direction bit clear (1..15), `endpoint_in` has it set (0x81..0x8F, written as decimal in
JSON); `in_buffer_size` is at least 1. `zero_length_packets` and `reset_on_start` default to false; without
`reenumeration` the opener makes one search. On the native Windows backend `reset_on_start` is refused before any
device search ([USB.md](USB.md#device-controls-on-windows)). If the radio's USB bridge needs more than configuration, claim and reset,
the product or pack supplies a `UsbAdapter` at compile time; the kit has no bridge-chip adapter.

### Vendor control table (schema 0.3.3)

`protocol.schema.json` 0.3.3 is an additive step of 0.3.2 (ADR 0015): every 0.3.x dictionary stays valid. A pack whose
device takes USB vendor control requests (the line settings of a USB-to-serial bridge, say) lists them in the optional
`vendor_control` table; a request reaches the device only as a `GatedVendorRequest` that the gate created from it.

- `requests` (at least one): each entry has a stable `id` (unique across the gate lists, the opt-ins and the vendor
  table), `direction` (`in` or `out`), `request` (`bRequest`, exact), `value` and `index` (each an exact number or an
  inclusive `{"lo", "hi"}` range), `length` (`{"min", "max"}`: the OUT data length or the IN `wLength`), `paths` (the
  gate paths that admit it, exactly these: the write path does not add the read path here), an optional `opt_in`, and
  `evidence`, `source` and an optional `doc`.
- `deny` (optional): entries with the same matcher fields and no `paths` or `opt_in`. A request that matches one is
  refused, always; there is no `except`.
- `usb.in_header_bytes` (optional, default 0): the per-packet header a bridge puts in front of each IN packet. The
  packet-to-stream adapter `rigpack_io::PacketStream` strips it. There is no OUT header.

The loaders (the gate's rules loader in `rigpack-proto` and the twin `tools/protocol_gate.py`) refuse, naming the entry
id: a duplicate id, an undeclared opt-in, a range with `lo` above `hi`, length bounds with `min` above `max`, an empty or
duplicated `paths` list, and (id `usb`) an `in_header_bytes` that is not below `in_buffer_size`. Bridge code compiled
into the pack or the product maps a typed `Control` to inert `VendorRequest` values (`UsbAdapter::vendor_requests`);
the session loop gates them. A made-up example (toyclone has the full table):

```json
"vendor_control": {
  "requests": [
    {"id": "tc_bridge_rate", "direction": "out", "request": 49, "value": {"lo": 0, "hi": 1000}, "index": 0,
     "length": {"min": 0, "max": 0}, "paths": ["read", "write"], "evidence": "?", "source": ["capture"]}
  ],
  "deny": [
    {"id": "dn_bridge_rate_zero", "direction": "out", "request": 49, "value": 0, "index": 0,
     "length": {"min": 0, "max": 0}, "evidence": "?", "source": ["capture"]}
  ]
}
```

The vendor corpus `conformance/toyclone/gate/vendor_corpus.json` (made by `tools/make_fixtures.py`) holds made-up
requests under several path and opt-in configurations with the twin's decision; `rigpack_conformance::replay_vendor`
checks that the Rust gate decides every case exactly the same.

### Padded answers and the growing read plan (schema 0.3.6, ADR 0032)

`protocol.schema.json` 0.3.6 is an additive step of 0.3.5: every 0.3.x dictionary stays valid. It adds two optional
members:

- `padding` on a framing of kind `length_prefixed` (no other kind accepts it): `idle_ms` and `max_padding` (integers,
  at least 1). The radio pads its answer after the frame. The framer cuts the frame by its length field, drops the
  bytes after it and releases the frame once the line has been idle for `idle_ms` after the last received byte. A time
  check or a push at or after that time counts as the idle gap, and the frame is released before new bytes are taken.
  The frames and the dropped bytes do not depend on how bytes of one time are split into pushes.
- `read_growth` in `block_plan`: `size_offset`, `size_width` (1, 2 or 4), `byte_order` (`be` or `le`), `min_size`,
  `max_size` and `block_size` (integers, at least 1). The first block is address 0 with `block_size` bytes. The total
  size of the read comes from the size field in that block. The plan then adds the remaining blocks in `block_size`
  steps, the last one shorter. A total outside `min_size`..`max_size` is refused before any further block is planned.

The loader (`rigpack-proto`, modules `plan` and `growing_read`) refuses: `padding` or `read_growth` in a file below
schema 0.3.6 (the message names the member and 0.3.6); a `padding.idle_ms` that is not below the `timeout_ms` of a step
that uses the framing (the error names the step and the framing); a `read_growth` that breaks
`block_size <= min_size <= max_size <= image_size`, or whose size field ends past `block_size` (the error names
`block_plan.read_growth`).

Failure reasons reuse the existing codes. A padded step that has bytes buffered asks for a wake-up at the earlier of its
deadline and the last byte plus `idle_ms`. More than `max_padding` padding bytes, or the deadline reached with a
complete frame still waiting for the idle gap, fails the step as `unexpected-answer`. A short frame at the idle gap
fails it as `short-answer`. No answer by the deadline stays `timeout`. A size outside the limits of `read_growth` fails
the run as `image-size` at the step that read the first block (the pack's machine decides; address 0). The gate, the
write policy and the driver do not change: every frame of a grown plan is a block-read frame that the pack's existing
read entry admits, bounded by the session's image length. Running a grown plan in the driver (backup size, CLI read)
follows in a later work package.

toypacket declares both with made-up values (`[?]`): the framing `packet_answer_padded` (idle 20 ms, at most 16
padding bytes), the step `read_block_sized`, the sequence `tp_read_sized` and a `read_growth` that reads the image
header's total size (offset 18, 4 bytes, little endian) with limits 64 to 172 and blocks of 64 bytes. The recorded
sequences `read_sized`, `read_sized_over` and `read_sized_under` are made by `tools/make_fixtures.py`.

### The observed IN endpoint (schema 0.3.7, ADR 0032)

`protocol.schema.json` 0.3.7 is an additive step of 0.3.6: every 0.3.x dictionary stays valid. It adds one optional
member to the `usb` object, `observed_endpoint_in`: the address of a second IN endpoint (direction bit set, 0x81 to
0x8f) that the transport only observes. Its packets go to an observation log of the USB opener and never take part in
the protocol. The Rust loader (`UsbSettings`, `rigpack-proto`) refuses, naming `observed_endpoint_in`:

- the member in a dictionary whose `schema_version` is below 0.3.7 (the message names 0.3.7);
- an address without the direction bit set;
- an endpoint number of 0;
- an address equal to `endpoint_in`.

The schema refuses an address outside the IN range. toypacket declares a made-up 0x83 (decimal 131), marked as a guess.

### Diagnostic, prepared and record reads (schema 0.3.20, ADR 0033, P40, P41 and P46)

`protocol.schema.json` 0.3.20 is an additive step of 0.3.19: every 0.3.x dictionary stays valid. It adds three optional
top-level declarations, each with `evidence`, `source` and `doc` like the other protocol declarations. Their frames are
entries of the pack's own `read_allowlist`; no `write_set` entry and no opt-in admits them, and nothing at run time adds
one. The Rust loader (`rigpack-proto`) refuses, naming the declaration and the offending key or value:

- any of the three in a dictionary whose `schema_version` is below 0.3.20 (the message names 0.3.20);
- a step key that does not exist, a size field of a width other than 1, 2 or 4 or one that does not end inside the
  largest answer of its step.

`diagnostic_read` (P40) describes a mode of its own: `enter_step`, `size_step` with `size_offset`, `size_width` and
`size_byte_order` (where the region size sits in the body of the size answer), `read_step`, `chunk_size`, `leave_step` and
`regions`, each with a `number` and a `max_size`. The loader also refuses a `chunk_size` of 0 or above the largest region,
a region number declared twice and a region of size 0. The machine (`DiagnosticRead`) sends the enter frame and the size
query, ends with an error before any chunk read when the size is 0 or above the region's maximum, otherwise reads the
region in chunks (the last may be shorter) and leaves. The driver saves the blob in the backup folder under the backup-file
rules, with a name that marks it as a diagnostic blob of the pack and region; it is never an image and is never compared
with one.

`prepared_read` (P41) takes the total size of a read from the answer to a prepare step: `prepare_step`, `wait_ms` (the
declared wait for that answer, at least 1), `size_offset`, `size_width`, `size_byte_order`, `min_size`, `max_size`,
`block_step` and `block_size`. The loader refuses a `wait_ms` of 0, a zero size limit and a `min_size` above `max_size`.
With schema 1.1.0 it also takes `enter_step` and `leave_step` (declared together: the mode before the prepare frame and after the last block) and `block_retry` (`limit` 1 to 8, `window_ms` above 0, optional `pause_ms`; it repeats a block read that failed with `timeout`, `short-answer` or `checksum`, never the enter, prepare or leave step). The loader refuses a step name that names no step, a bad retry, and any of these members under a `schema_version` below 1.1.0. The pack's `PreparedHooks` supplies `enter_frame`, `enter_answer`, `leave_frame` and `leave_answer` for a declared mode; a machine without them is refused when it is built. With an enter step the wait for the prepare answer starts at the prepare frame, `Machine::mode` follows the run, and the session core sends the leave frame once after a failure, an interrupt or a disconnect that comes after the enter frame was handed to the link, except after a clear refusal (`enter_answer` returns `AnswerError::Nak`; R10.23). So the declared leave frame must be harmless to a radio that never entered the mode. The progress of the last block follows the machine's own leave frame, so an interrupt there finds the leave frame sent.
Schema 1.3.0 also admits `connect_step` and `discard_ms` (R8.12), each without the other. The connect step comes first: the machine sends the connect frame once, waits for its answer with the connect step's own timeout (not `wait_ms`), and sends the enter frame (else the prepare frame) only after the connect answer is accepted. A `block_retry` never repeats it. A failed connect step ends the run with its error at the connect step: no enter, prepare or leave frame is sent, and the mode was never entering. `discard_ms` (1 to 1000) is the longest time of a window before the first frame of the run (the connect frame, else the enter frame, else the prepare frame) in which received bytes are dropped; the drain ends after at most `discard_ms` also when bytes arrive without a pause, and it can end early on an empty receive of a USB packet link, so older bytes can remain. A declared unlock step comes before the connect frame. It comes once, never before a later frame, the deadline of the first answer starts after it, and it applies no purge control, so it works on a serial line and on a USB packet link. The pack's `PreparedHooks` supplies `connect_frame` and `connect_answer` for a declared connect step; when the machine is built, the hooks and the declaration are compared in both directions, and a mismatch is refused before any line opens (a pack that uses the prepared machine as its normal read gets the hook mismatch error of a live write only after the line opens, still before any frame). A connect frame that the hooks give at the build and not at the start of the run ends the run with a pack error at `prepared_read` before any frame; the connect step is never skipped. After the accepted connect answer the machine reports a progress point before its next frame, so an interrupt during the connect step ends the run with `interrupted` and no further frame. The loader refuses both members under a `schema_version` below 1.3.0 and a `connect_step` that names no step.
The machine (`PreparedRead`) sends the prepare frame and no block read before the answer; a missing answer, or one after
the wait, is a `timeout` at the prepare step, a size outside the limits is an `unexpected-answer` at the step
`prepared_read.size`. The size is never taken from a data block. The read mode `prepared` (`ReadMode::Prepared`) runs the
pack's `DriverPack::prepared_machine`; its default is a pack error. The read mode `prepared-announced` (`ReadMode::PreparedAnnounced`, R8.11) runs the same machine; the expected size is the size that the prepare answer announces (inside `min_size` and `max_size`), not the size of the caller's identity. The driver compares the image length with the announced size itself; the model is still compared.
`PreparedHooks::size_bound` (default none) names the session bound that the accepted prepare answer narrows (R10.22,
ADR 0055): the machine reports the size under that name, and the session core gates the rest of the read session with the
bound at the smaller of the bound in force and the size. The bound must be one that the pack's static session holds; the
bound is named in code, never in `protocol.json`. The gate uses the reported size as the highest end address, so the block addresses of a prepared read must start at 0. toyclone names `image_length`.

`record_read` (P46) declares one `step` and the `records`, each with an `id`, its allowed `sub_selectors` (at least one) and
a `max_length`. The loader refuses a record id declared twice. The machine (`RecordRead`) reads one record by id and
sub-selector; an answer over `max_length`, or one for another id, fails the run at the record step. Nothing is saved.

toypacket declares a diagnostic read (two regions of different sizes, chunks of 32 bytes) and a record read over its
table entries; toyclone declares a prepared read (the answer to `TCPREP?` may come late). All values are made up and
marked as guesses.

### The device-info list (schema 0.3.21, ADR 0033, P47)

`protocol.schema.json` 0.3.21 is an additive step of 0.3.20. It adds the optional top-level `device_info` object: `answer_offset`
(where the record bytes start in the answer frame of a record read), a list of `entries`, `evidence` and `source`. Each entry has a
lower-case dotted `name`, a `type` (`text` with an `encoding` of `ascii` or `utf16le`; `uint` with a `size` of 1 to 4 and an `order`
of `big` or `little`; `bytes`), the record `id` and `sub` it comes from, an `offset` and a `length` in the record bytes, an optional
`private` flag (default false), `evidence` and `doc`. The Rust loader refuses a file below 0.3.21, a protocol without `record_read`,
an entry whose record id or sub-selector is not declared there, an entry that reaches past the record's `max_length`, a duplicate
name, an empty list, a `uint` whose length is not its size and a `utf16le` text of odd length, naming `device_info` and the entry.

A text value ends at its first zero code unit; the zero padding after it is dropped. A private entry stays out of the output unless
the caller asks, and its bytes are placeholder bytes in every transcript, debug capture and wire log. The device-info read uses the
record read, so the request frames are the ones the existing read-allowlist entry of the record read admits; the list adds no
allowlist entry. A record read of a record that holds a private entry is refused. toypacket declares a made-up list over three
table entries with a made-up serial and owner as private entries.

### The read-only file session (schema 0.3.23, ADR 0033, P42)

`protocol.schema.json` 0.3.23 adds the optional `file_session` object: a read-only file-management session of a radio.
It names six steps of the protocol (`open_step`, `count_step`, `entry_step`, an optional `select_step`, `chunk_step` and
`close_step`; all different), the `chunk_size` and the `chunk_address` (`index`: the chunk number, or `offset`: the byte
offset), and the limits of the radio's answers (`max_entries`, `max_name_length`, `max_file_size`; none of them 0), with
`evidence`, `source` and an optional `doc`. It has no field for a write, a delete or an upload, and a schema version below
0.3.23 refuses it (region `file_session`). The machine (`FileSession`) opens the session, reads the count (above
`max_entries` fails at the count step), lists the entries (an answer for another index, an empty or too long name, or a
size above `max_file_size` fails at the entry step), or exports one entry by its index in chunks (select by name when the
pack declares a select step, the selected size must equal the listed size; a chunk of the wrong address or length fails at
the chunk step) and closes. After a failure it does not send the close frame. The pack supplies the frames and the parsing
of the answers (`FileHooks`) and the driver hooks `files_list_machine`, `files_export_machine` (with the handle of the
entry's name) and `file_decl`. Every frame is an entry of the pack's `read_allowlist`; no `write_set` entry is added, so an
open in a write mode and a delete are refused by the gate. The driver (`Driver::files`) refuses a delete or a write with
`file-change-refused` before anything is opened, stores an export in the caller's folder under the entry's name (a plain
file name only, never overwriting a different file) and runs on the one session core. toypacket declares chunks of 32
bytes by index, a select step and three made-up files of 100, 64 and 0 bytes. All values are made up.

### The USB interface and endpoint table (schema 0.3.19, ADR 0033, P51)

`protocol.schema.json` 0.3.19 is an additive step of 0.3.18: every 0.3.x dictionary stays valid. It adds one optional
member to the `usb` object, `layouts`: an array (at least one row) of more product ids of `match.vendor_id`. Each row has
`product_id`, `interface`, `endpoint_out`, `endpoint_in`, an optional `observed_endpoint_in`, and `evidence`, `source`
and `doc` like the other `usb` members. The top-level `interface` and endpoints stay the row of `match.product_id`; a row
without `observed_endpoint_in` observes nothing. The Rust loader (`UsbSettings`, `rigpack-proto`) refuses, naming
`usb.layouts` and the product id of the row:

- `layouts` in a dictionary whose `schema_version` is below 0.3.19 (the message names 0.3.19);
- an `endpoint_out` with the direction bit set or the endpoint number 0, an `endpoint_in` with the direction bit clear or
  the endpoint number 0;
- an `observed_endpoint_in` that equals `endpoint_in` or is not an IN endpoint;
- two rows with the same `product_id`, or a row whose `product_id` is `match.product_id`.

The USB opener finds a device by the vendor id and any product id of the table. A device of the vendor id whose product id
has no row is refused with `usb-layout-mismatch` and never opened. After a device is opened, and before any configuration,
claim, reset or transfer, the opener reads its descriptor and checks that the row's interface exists and that the row's
endpoints are bulk endpoints of the right direction on it (also without `layouts`: the top-level fields are a one-row
table); a difference is refused with `usb-layout-mismatch`, naming the product id and what did not match. On a composite
device (more than one interface) only the row's interface is claimed, and `reset_on_start` and a `Reset` control are
refused, because a device reset resets every interface. toypacket declares one made-up row (product id 51967, interface 2,
endpoints 0x04, 0x85 and 0x86), marked as a guess.

### Purge and port reset (schema 0.3.8, ADR 0032)

`protocol.schema.json` 0.3.8 is an additive step of 0.3.7: every 0.3.x dictionary stays valid. A sequence may carry an
optional `purge` declaration for a serial line: `after_open`, `after_rate_change` and `before_send` (booleans, default
false), `window_ms` (integer 1 to 1000), an optional `reset` with `settle_ms` (integer 1 to 10000), and the usual
`evidence`, `source` and `doc`. A sequence without `purge` runs exactly as before. The session core carries out a purge
as a drain (it receives until nothing arrives or `window_ms` has passed, and the bytes never reach the machine) followed
by the typed `purge` control, which clears the serial input buffer and sends nothing. `after_open` runs at the start of
each session on its link (also after a reopen), after the initial line settings and before the first frame;
`after_rate_change` runs after the line setting that follows an accepted rate-change answer; `before_send` runs before
every frame. A `reset` toggles the modem lines off and on through the existing control and then waits `settle_ms`
before any purge and before the first frame. A purge, a drain and a reset send no frame and gate nothing, and the
discarded bytes are kept in the session end and in a capture (as received events before the purge control). The Rust
loader (`rigpack-proto`) refuses, naming the sequence:

- a `purge` member in a dictionary whose `schema_version` is below 0.3.8 (the message names 0.3.8);
- a `purge` on a `packet` sequence;
- a `purge` in a protocol without a serial `transport`;
- `after_rate_change` on a sequence whose steps do not include the protocol's `rate_change` step;
- a `purge` with none of `after_open`, `after_rate_change`, `before_send` or `reset`.

The schema refuses a `window_ms` or `settle_ms` outside its bounds. A machine returns the declaration of its sequence
from `Machine::purge`. toyclone declares the sequence `clone_read_purge` (the same steps as `clone_read`) with made-up
values, marked as a guess: `after_open`, a drain window of 20 ms and a reset that settles for 40 ms. Its fake radio can
send made-up stray bytes when the line opens (`FakeRadio::with_stray_bytes`), and the generated scenario
`conformance/toyclone/purge/stray_bytes.json` replays that session.

### Timing and retry (schema 0.3.9, ADR 0032)

`protocol.schema.json` 0.3.9 is an additive step of 0.3.8: every 0.3.x dictionary stays valid. A sequence may carry an
optional `timing` and an optional `retry` object, each with the usual `evidence`, `source` and `doc`. A sequence
without them runs exactly as before.

`timing`: `first_answer_ms` is the wait for the answer to the first frame of a run (every later frame uses the short
`timeout_ms` of its step); `scale_timeouts` adds to every answer deadline the time on the serial line of the sent frame
plus the largest answer of the step's framing, at the rate in force (a character takes 1 start bit, the data bits, 1
parity bit unless the parity is none, and the stop bits; the extra time is `ceil(bytes x bits x 1000 / rate)` ms);
`before_end_ms` is the pause before the closing `end` frame of a block-clone write; `between_sets_ms` is the pause
between two live sets. A pause only delays a frame: the machine puts it in the deadline, and the session core keeps it
on the pump's clock, together with `inter_frame_ms` (the longer wait wins), so a replay is deterministic.

`retry`: `block_read` (`limit`, `window_ms`, optional `pause_ms`) lets a read run repeat one block read after a
`timeout`, a `short-answer` or a `checksum` failure, at most `limit` times for that block. Before the repeat the
session core drains the line for `window_ms` (the bytes are kept as discarded and never reach the machine) and waits
`pause_ms`; then the same request is sent again and passes the gate again. A block that fails after `limit` repeats ends
the run with the failure of the last attempt. `unexpected-answer` and `nak` are never retried. `repeated_start` (`limit`)
accepts up to `limit` byte-exact copies of the start answer (the accepted answer to the first step) while the run waits
for the first answer of a later step; a copy is dropped, sends nothing and does not extend the deadline, and the next
copy ends the run with `unexpected-answer`. Nothing on the write path is retried: a write run (its backup read
included), a live get or set and a probe never send a frame twice, even when the sequence declares `block_read`. A radio
that expects an acknowledgement of each repeated start answer needs radio-started read handling, which is not part of
this step.

The Rust loader (`rigpack-proto`) refuses, naming the sequence:

- `timing` or `retry` in a dictionary whose `schema_version` is below 0.3.9 (the message names 0.3.9);
- `timing` or `retry` on a `packet` sequence;
- `scale_timeouts` in a protocol without a serial `transport`;
- `first_answer_ms` of 0, or below the `timeout_ms` of the sequence's first step;
- `before_end_ms` on a sequence without an `end` step;
- `between_sets_ms` on a sequence that is not `live_memory`;
- `block_read` on a sequence without a `read_block` step, or on a sequence that is not `block_clone`;
- a retry `limit` of 0 or above 8, and a `block_read` `window_ms` of 0;
- a `timing` or `retry` object that declares nothing.

A machine reports its pause and its repeat to the session core through `Machine::pause_before_send` and
`Machine::take_repeat`; both default to none, so a pack's own machine is unchanged. toyclone declares the sequences
`clone_read_timed`, `clone_write_timed` and `live_set_paced` with made-up values, marked as a guess. Its fake radio can
answer the first frame late (`FakeRadio::with_first_answer_delay`), lose the answer to the n-th block read once
(`lose_block_answer`) and repeat its ident answer (`repeat_ident`), and the generated scenarios in
`conformance/toyclone/timing/` replay these sessions.

A machine that enters a mode of the radio reports it through `Machine::mode` (`Mode::NotEntered`, `Entering`, `Entered`,
`Leaving`, `Left`; the default `Mode::None` means no mode), builds its leave frame in `Machine::leave_frame` and checks the answer
to it in `Machine::accepts_leave_answer` (ADR 0033, WP14). After a session that entered the mode ends in an error, an
interrupt or a disconnect, the session core sends that frame once through the gate of the session's path. The leave
frame must be the same bytes each time in a session, in `Machine::leave_frame` and in the machine's own leave step: the
core finds the machine's unsent leave frame by its bytes (R10.19). A prepared read with an enter step reports
`Mode::Entering` from the batch with the enter frame until its answer arrives: an accepted answer sets `Entered`, a Nak
from the enter hook sets `NotEntered`, and every other ending (timeout, short answer, checksum error, unexpected
answer, disconnect, interrupt) leaves `Entering`. An uncertain enter outcome counts as possibly entered, so the core
sends one leave frame once the enter frame was handed to the link (R10.23); a clear refusal or an unsent enter frame
gets none. A machine that never reports a mode is unchanged.
The toypacket machines report their mode; a made-up password request at the
enter step (`FakeRadio::asking_for_password`) ends the machine at that step with a refusal and then the leave.

### Radio-started read (schema 0.3.10, ADR 0032)

`protocol.schema.json` 0.3.10 is an additive step of 0.3.9: every 0.3.x dictionary stays valid. For a radio whose
operator starts the send, a sequence has the kind `radio_started_clone` and a `radio_started` object (with the usual
`evidence`, `source` and `doc`): `first_frame_ms` bounds the wait for the radio's first frame (1 to 600000 ms) and
`data_step` names the step whose framing and timeout apply to the radio's data frames. The sequence's `hints` tell the
person at the radio to start the send; every shell shows them.

The machine (`rigpack_proto::RadioStarted`, built from the pack's `RadioStartedHooks`) sends nothing before the radio's
first complete frame. Its start emits the serial settings, one `Progress` whose step is `radio_started` and a `Wait` of
`first_frame_ms`. For each data frame that the hooks accept as the next block of the read plan, in plan order, it emits
the hooks' acknowledgement as a `Send`, then waits with the timeout of the data step; after the acknowledgement of the
last block it ends with `Done(Image)`. A wrong checksum, form or address ends the run with `checksum` or
`unexpected-answer`, and that frame is not acknowledged. It never emits `SaveBackup`.

**The acknowledgement is a read-path frame.** The pack must list it in its `read_allowlist` (toyclone: `rd_block_ack`,
the made-up frame `4B addr(2) chk`); no `write_set` entry admits it. The driver gates it on the read path like any other
frame, and a radio-started read builds no write-path gate.

The loader refuses, naming the sequence: `radio_started` under a `schema_version` below 0.3.10; a `radio_started_clone`
sequence without `radio_started`; `first_frame_ms` of 0 or above 600000; `radio_started` on a sequence of another kind; a
`data_step` that the protocol does not declare.

**Read modes.** A read has a `ReadMode` (`rigpack_proto::ReadMode`): `plan` (the default: the pack's `read_machine`, the
host asks for every block), `radio-started` (the machine above) `grown` (the total size comes from the first block
within the limits of `read_growth`), `prepared` and `prepared-announced` (the prepared read, see above). The caller chooses; the plan read is never replaced on its own. The CLI takes
`--mode`, the MCP read tool and the Python and wasm/JS `read` take `mode`. A write run, its backup read and its
read-back always use the plan read.

**DriverPack items.** `radio_started_machine(identity)` builds the radio-started machine and `radio_started_hints()`
returns the sequence's operator hints; `growing_machine(identity)` builds the growing read machine and
`grown_identity(image)` tells the identity of an image whose length the header declares (its `size` is that length).
The machine items default to a pack error before any frame is sent; `radio_started_hints` defaults to none and
`grown_identity` to none. toyclone supplies the radio-started items (sequence `clone_read_radio_started`, made-up values
marked as a guess; its fake radio sends by itself with `FakeRadio::starts_send`, and `never_starts` models an operator
who does not press the key), toypacket the growing machine (`read_sized`) and the grown identity.

### Port rules and flow control (schema 0.3.5, ADR 0031)

`protocol.schema.json` 0.3.5 is an additive step of 0.3.4: every 0.3.x dictionary stays valid. It adds two optional
blocks:

- `ports`: an array (at least one rule) that classifies the serial ports of the system. A rule has `match`, `class`
  (`programming`, `candidate` or `excluded`), `reason`, `evidence`, `source` and an optional `doc`. `match` has at least
  one of `usb_vendor` and `usb_product` (4 hex digits each, compared case-insensitively), `name_pattern` (the portable
  regex subset of gate entries, which must match the whole port name) and `description_contains` (a text that occurs
  in the port's description, case-insensitively). All keys of a match must hold. Within a pack the first matching rule
  decides; across a kit the first pack with a matching rule gives the class and the reason, and every pack with a
  matching rule is listed. A port that no rule matches is `unclassified`.
- `transport.flow_control`: `none`, `software` or `hardware`. Absent means `none`.

The loader (`rigpack-proto`, module `link`) refuses, naming the rule as `ports[<index>]`: `ports` or `flow_control` in
a file below schema 0.3.5; a `usb_product` without a `usb_vendor`; a `name_pattern` outside the portable regex subset; a
`description_contains` that is blank; two rules with the same match.

The kit functions `classify_ports(ports)` and `link_settings(pack)` read these blocks and the `transport` (see
`spec/dictionary/binding_api.json`). A class is a hint about what a port is, never a permission to write: a write
needs a named port. `offered` is true for `programming` and `candidate`. The result shows no USB id.

toyclone has one `programming` rule (made-up `usb_vendor` and `usb_product`) and `flow_control` `none`; toypacket has
one `excluded` rule (a made-up `name_pattern` and `description_contains`). Every entry is `[?]` and made up.

### Partial write (schema 0.3.4)

`protocol.schema.json` 0.3.4 is an additive step of 0.3.3: every 0.3.x dictionary stays valid. `block_plan` gets an
optional boolean `partial_write` (default false). When it is true, the block-clone write machine sends only the write
blocks where the approved image differs from the approved backup, in plan order; `Progress` counts those blocks. The
full backup read, the policy approval, the gate and the full read-back after the write do not change, and a caller can
force a full write with `DriverOptions::all_blocks`. A pack that does not set the flag writes every block as before.
If nothing differs, the driver returns `Report::Unchanged` after it has saved the backup. toyclone sets the flag
(made up, `[?]`); toypacket does not.

### Rate search and rate change (schema 0.3.2)

`protocol.schema.json` 0.3.2 is an additive step of 0.3.1: 0.3.0 and 0.3.1 dictionaries stay valid. It adds two
optional objects, each with `evidence`, `source` and an optional `doc`:

- `rate_search`: `rates` (1 to 16 unique rates, tried in order), `probe` (the key of a block-clone sequence whose first
  step is `ident`), `attempts` (1 to 10 probes per candidate) and `pause_ms` (the wait before each repeated probe). The
  driver's `Driver::search_rate` runs it (`docs/SAFETY.md`). It needs a serial `transport`.
- `rate_change`: `step` (the key of the rate-change step) and `rate` (the new rate). A read or write sequence may have
  that step after `ident`: the machine sends the hooks' `rate_change_request(rate)`, checks the answer with
  `check_rate_change`, and after an accepted answer emits `Configure` with the spec's settings and the new rate before
  the next `Send`. The machine refuses to build such a sequence without a serial transport or without a request from the
  hooks.

The loader (`rigpack-proto`) refuses, naming the key or id: a `probe` that names no sequence; a
probe sequence whose first step is not `ident`; `rate_search` in a file without a serial `transport`; more than 16
rates; a sequence that uses the step `rate_change` when the file has no `rate_change` object; a `rate_change.step` that
names no step.

The probe machine reaches the driver through `DriverPack::probe_machine()` (section 10); the kit's
`BlockClone::probe(protocol, sequence, hooks)` runs only the `ident` of a sequence, emits no `Configure` and ends with
`Done(Completed)` on an accepted answer.

### The made-up protocol of toyclone

`packs/toyclone/spec/protocol.json` defines it; this is a description, not a second definition. The serial line is
19200 baud, 8 data bits, even parity, one stop bit. The ident is a text line (`TC?`, answered with `TCOK` and a model
code of layout `a`). The block clone moves the 1734 bytes of layout `a` in blocks of 256 bytes. A block read request is a
kind byte, the address and the length (two bytes each) and a checksum; the answer repeats the header, adds the data and
a checksum, and is cut by a length-prefixed framing. A write frame carries the data; its answer is a fixed-size ack, or
a refusal with another kind byte. An optional end frame closes the clone. The live commands are CR-terminated text:
`volume`, `squelch` and `backlight` have a get and a set form, a refusal is `ERR`. Every byte value, text, rate and
timeout is invented.

Schema 0.3.2 adds a made-up rate search and rate change: the candidates 19200, 25000 and 12500, two probes per
candidate 100 ms apart, with the `probe` sequence (the ident only); the step `rate_change` on the ident framing, whose
request `TCRATE 25000` (CR LF) is answered `TCRATE OK` at the old rate, after which the line runs at 25000; and the
sequences `clone_read_rate` and `clone_write_rate`, which have that step after the ident. One `read_allowlist` literal,
`rd_rate_change`, admits that one request; no deny entry matches it, and a request for any other rate is refused.

### Recorded sequences

`conformance/toyclone/proto/<name>.json`, made by `tools/make_fixtures.py` from its own facts. Layout of a file:

- `name`, `description`, `schema_version`;
- `machine`: `clone_read`, `clone_write`, `live_get`, `live_set`, `probe` or `clone_read_rate`;
- `inputs`: `image` and `radio_holds` (clone write, paths relative to `conformance/toyclone/`), `keys` (live get) or
  `pairs` (live set);
- `events`, in order: `{"send": hex}` (a frame the machine must send), `{"recv": hex, "at": ms}` (bytes that arrive, one
  chunk), `{"tick": ms}` (the clock reaches this time) and `{"disconnect": true}`; the machine starts at time 0;
- `outcome`: `{"done": {"image": path}}`, `{"done": {"values": [[key, value], ...]}}` or `{"done": {"completed": true}}`
  (a write also has `"save_backup": path`), or `{"failed": {"reason", "step", "address", "key"}}` with the codes above.

A replay must send exactly the recorded frames, each only after the recorded input before it, and reach the outcome,
whether the chunks are replayed as recorded or one byte at a time. The sequences are `clone_read`, `clone_write`,
`live_get`, `live_set`, `probe`, `clone_read_rate_change` and the error cases `error_timeout`, `error_nak`,
`error_short_answer`, `error_checksum`, `error_disconnect` and `error_rate_change_no_answer`.

## 9. The gate and the image write policy

The gate (ADR 0012, `rigpack_proto::gate`) and the image-level write policy (`rigpack_proto::write_policy`) are the
kit's mechanism; the rules are the pack's, in the pack's `protocol.json` (schema 0.2.0), and every entry keeps its evidence
mark. `docs/SAFETY.md` has the invariants.

- **`frame_layouts`**: named layouts for structured matchers. `binary`: fields (`name`, `offset`, `width` 1, 2 or 4,
  `byte_order`), an optional `length` field with an `adjust` (frame length = value + adjust), an optional `checksum`
  (`sum8`: the byte at `at` is the sum of `start`..`end`, modulo 256) and an optional `payload` span with a nested
  `layout`. Schema 1.2.0 also admits the checksum kinds `ones16` (with `byte_order`) and `inv_sum8_plus` (with
  `constant`); the schema states their arithmetic. The gate checks both: `ones16` is the inverted 16-bit ones' complement
  sum of the words of the span in `byte_order` (a stored checksum byte inside the span counts as zero, an odd span ends
  with a zero byte), `inv_sum8_plus` is the inverted 8-bit sum plus `constant`, modulo 256. A dictionary below schema 1.2.0
  that uses one of them, and an unknown kind, does not load. The unlock fill and the operator values do not recompute
  them yet and refuse a layout chain with one; the padded fixed framing keeps `sum8` only. Negative offsets of the checksum and payload count from the end. `text`: `terminator`, `separator` and
  `value_type` (`text` or `decimal`); the fields are `key` and `value`.
- **`read_allowlist`, `write_set`, `deny`**: entries with a unique `id` (unique across the four lists) and a `match`:
  `literal` (`bytes`, hex, whole frame), `regex` (`pattern`, the portable subset: printable ASCII, `.`, groups, `|`,
  classes, `* + ? {n} {n,} {n,m}`, `\xHH \d \n \r \t` and escaped meta characters, matched over the whole frame
  read as Latin-1 with dot-all; anchors, lookaround, backreferences, flags and `\w \s \b` are refused) or
  `structured` (`layout` and `where`, a list of predicates: `{"field", "equals"}`, `{"field", "one_of"}`,
  `{"field", "range": [lo, hi]}`, `{"address_range": {"address", "length", "lo", "hi", "bound"?}}`, `{"frame_length":
  [min, max]}`, `{"payload_length": [min, max]}` and `{"payload": [predicates of the nested layout]}`). The framing
  and the checksum of the layout are checked first; a frame that does not parse does not match. Allow entries may
  carry `opt_in`, `targets` and `refinement`; deny entries may carry `except` (allow entry ids) and nothing else.
- **`opt_ins`**: `id`, `description` and the `paths` (`read`, `write`) the opt-in may open.
- **`image_policy`**: `writable` ranges and `preserved` parts (a static range, or a `resolver` of the pack). Static
  ranges lie inside the image of the block plan and a writable range overlaps no other writable range and no static
  preserved part.

The Rust loader refuses an invalid rule set and name the entry id. In code a pack supplies one
type that implements `GatePack`: `PROTOCOL` (the same `protocol.json`, `include_str!`), `REFINEMENTS` (named predicates
over the frame's layout fields; they can only narrow an entry, never admit by themselves) and `RESOLVERS` (functions
that find preserved ranges in the backup image). Every name the dictionary uses must be provided, and every provided
name must be used. The gate and the policy are generic over that type; no function takes rules at run time:

    let gate = Gate::<TcGate>::new(GatePath::Write, &Session { opt_ins: &[], target: Some("TC1A"),
                                                              bounds: &[("image_length", 1734)] })?;
    let frame = gate.check(&bytes)?;                         // GatedFrame or Refusal
    let image = ImagePolicy::<TcGate>::load()?.approve(&backup, new_image)?;   // ApprovedImage or PolicyRefusal
    let machine = clone_write(image)?;                       // a write factory takes only an ApprovedImage

A refusal is `Denied {deny}`, `NotAdmitted {path}`, `OptInDisabled {entry, opt_in}` or `BoundExceeded {entry, bound}`.
A policy refusal names the offset and the region (the preserved part id, or `outside writable ranges`) of the first
offending byte, a size mismatch, or a resolver range outside the image.

### The gate rules of toyclone

All made up: `rd_ident`, `rd_block` (structured, the end capped by the session bound `image_length`), `rd_live_get`
(regex) and `rd_diagnostics` (behind the read-only opt-in `tc_diagnostics`) on the read path; `wr_block` (structured,
targets `TC1A`), `wr_volume`, `wr_squelch`, `wr_backlight` (text layout; the refinement `tc_backlight_code` narrows it to
the codes of `tc.backlight`) and `wr_end` in the write set; the deny entry `dn_unlisted_set` refuses every live set form
except through the three set entries. The image policy lets the channels and the trailer change and keeps the header
(static) and the vendor bytes of the backup's layout (resolver `tc_vendor_area`). The pack has no gate builder: the kit
builds its gate from `DriverPack::session` (section 10), and a test with another session calls `Gate::<TcGate>::new`.

### The differential corpus

`conformance/toyclone/gate/corpus.json`, made by `tools/make_fixtures.py` with a fixed seed: frames of the classes
`random`, `mutated`, `boundary`, `wrong_mode` and `broken_framing` under several configurations (read and write, with and
without the opt-in, with a target identity, with a session bound, without the bound), each with the decision of the
reference twin `tools/protocol_gate.py`. The twin reads only the dictionary and implements no refinement. The pack's
integration tier replays the corpus through `rigpack_conformance::replay::<TcGate>` (section 7): without a refinement both decide the same (decision, refusal kind and the named
entry, deny id, opt-in or bound); with one, every Rust admit is a twin admit with the same entry.

## 10. The driver pack

The driver of `rigpack-io` (`rigpack_io::Driver<P>`, ADR 0014, `docs/SAFETY.md`) reads and writes the image of a
radio of a compiled-in pack type. This is the whole pattern a pack follows; there is one way to build a pack's gate
and one way to approve an image, and the pack itself has no gate builder.

1. **`GatePack`, with `ID`** (section 9). The pack type declares `ID` (its id as a lower-case dotted key,
   `[a-z0-9]+(\.[a-z0-9]+)*`; it has no default, and the driver refuses another form with `pack` before anything is
   opened), `PROTOCOL`, `REFINEMENTS` and `RESOLVERS`. The backup files and the sidecar's `pack` field are named
   with `P::ID`; a caller never passes a pack id.
2. **`DriverPack`**, an extension of `GatePack` with associated functions only (no run-time value):
   - `identity(image) -> Option<Identity>`: the model, the firmware and the size of the pack's read plan for the
     model, as the image holds them; `None` when the pack cannot tell the model.
   - `read_machine(&Identity)`: a machine that reads the whole image (the backup, the read-back, the read entry).
   - `write_machine(&Identity, ApprovedImage)`: the write machine. Its only image input is an `ApprovedImage`;
     nothing takes raw bytes for writing.
   - `session(&Identity) -> Session`: the gate session of a run (opt-ins, target, bounds). It only narrows, and it is
     the only source of the gate session.
   - `regions(&Identity) -> &'static [Region]`: the regions of the identity's layout; their volatile ranges are left
     out of the read-back compare.
   - `announced(frame) -> Option<(bound, value)>` (optional, the default announces nothing): the session bound a gated
     write-path frame announces, and its value (a transfer length, say). The driver calls it only on the write path,
     for the bytes of each frame its gate admitted, in batch order, and from that frame on gates the write session
     with the bound set to the smaller of the bound in force and the announced value. A larger value, or a bound the
     pack's `session` lacks, ends the write session before the announcing frame is sent (`announced-bound`). Read the
     value from the frame's own bytes; return `None` for every other frame.
   - `live_get_machine(&Identity, keys)` and `live_set_machine(&Identity, pairs)` (optional, the defaults are a
     `pack` error with the step `live`): the machines of `Driver::live_get` and `Driver::live_set` (ADR 0017). They
     are built at compile time from the pack's `live_memory` sequences; a key the pack does not list or a value its
     hooks cannot encode is a `pack` error before anything is opened. Every set frame is gated on the write path.
     The same machines serve the packet entries `Driver::live_get_packets`, `Driver::live_set_packets` and
     `Driver::live_set_packets_interruptible`, which need the pack's USB settings (`in_buffer_size`).
   - `live_set_frames(&Identity, pairs)` (optional, the default is empty): the set frames of the `live_set_machine` of
     `pairs`, byte for byte. The driver's pre-flight gates each of them on the write path before any line opens. A pack
     whose machine sends its set frames only after an answer (toypacket enters the programming mode first) must list
     them, or a gate refusal of a set frame appears only after the backup. It adds checks only: nothing is sent or
     admitted by it.
   - `identify_machine()` (optional, the default is a `pack` error with the step `identify`): the machine of
     `Driver::identify` and `Driver::identify_packets` (ADR 0023). It sends only frames of the `read_allowlist` that the
     read-path gate of the empty session admits (no opt-in, no target, no bounds: an entry that names a session bound
     is refused), emits no `SaveBackup` and at most one `Configure`, at its start, and ends with
     `Done(Outcome::Identity(..))`. Its `firmware` is `""` and its `size` is 0 where the exchange does not tell them.
   - `probe_machine()` (optional, the default is a `pack` error): the probe machine of the pack's rate search (schema
     0.3.2). It sends the ident of the probe sequence, emits no `Configure` and ends with `Done` on an accepted
     answer. `Driver::search_rate` runs it on each candidate line behind the read-path gate of the empty session.
3. **The gate: `rigpack_io::pack_gate::<P>(path, &identity)`**, which is `Gate::<P>::new(path, &P::session(identity))`.
   The driver's write session narrows the bounds of that same session; it never raises a bound or adds one. A test
   that needs another session (an opt-in, no target) calls `Gate::<P>::new(path, &Session { .. })` itself.
4. **The approval: `ImagePolicy::<P>::load()?.approve(&backup, image)?`** gives an `ApprovedImage` (or a
   `PolicyRefusal` naming the offset and the region). Every write-machine factory of the pack takes that
   `ApprovedImage` (toyclone: `proto::clone_write(approved)`, `proto::clone_write_rate(approved)`); none approves on
   its own.
5. **The session: `rigpack_io::run_session::<P>(name, path, &identity, &mut machine, &mut link, &mut clock)`** runs one
   machine on one gate path over a `SessionLink` (`StreamLink::new(transport)`, `PacketLink::new(transport, max_len)`)
   and returns its outcome and the frames sent. Every batch is gated as a whole with `pack_gate`, a `Configure` must
   set a declared rate (`configure-rate`), and the disconnect rules of `docs/SAFETY.md` hold. A write-path session
   (`SessionPath::Write(&saved)`) needs a `SavedBackup`, which only `rigpack_io::save_backup::<P>(dir, &identity,
   &backup)` creates; its `SaveBackup` must have that digest.
6. **The driver: `Driver::<P>::new(options)`**. `write` and `write_packets` run the backup, write and read-back
   sessions on `run_session` with the rule order of `docs/SAFETY.md`; `read` and `read_packets` read and save the
   image of a radio of an expected identity; `search_rate` finds the serial rate. The packet entries need the pack's
   `usb` settings (a receive takes at most their `in_buffer_size`).

    let identity = TcGate::identity(&image).unwrap();
    let gate = pack_gate::<TcGate>(GatePath::Read, &identity)?;              // the kit's gate of the pack
    let approved = ImagePolicy::<TcGate>::load()?.approve(&backup, image)?;  // the only way to an ApprovedImage
    let mut machine = clone_write(approved)?;                                // a write factory takes only that
    let saved = save_backup::<TcGate>(&dir, &identity, &backup)?;            // the only way to a SavedBackup
    let end = run_session::<TcGate>("write", SessionPath::Write(&saved), &identity, &mut machine,
                                    &mut StreamLink::new(&mut transport), &mut SystemClock)?;
    let driver = Driver::<TcGate>::new(DriverOptions { live: true, backup_dir: Some(dir), ..Default::default() });
    let report = driver.write(image, &mut SerialOpener::new(port, settings), &mut SystemClock)?;
    let read = driver.read(&identity, &mut SerialOpener::new(port, settings), &mut SystemClock)?;

### The driver pack of toyclone

`packs/toyclone/src/driver.rs` implements it for `TcGate`: the identity is the model code and the firmware of the header
and the size of the model's layout (1734 for layout `a`, 3334 for layout `b`); the read machine is `clone_read`, the
write machine the `clone_write` sequence; the session targets the model and sets the bound `image_length` to the image
size of the block plan; the regions are those of the layout of `tc_image` (the spare region of layout `a` has the
volatile range `idle_counter`). The protocol has one block plan (layout `a`), so a radio of layout `b` is read with it
and the driver's size check refuses the write. The probe machine is `proto::probe`. The pack carries no
test doubles: the driver's tests define their variants in `crates/rigpack-io/src/tests/doubles.rs` (the unit tier
includes it as a module, the integration tier through `#[path]`): `TcNarrowRead` (a session whose bound refuses block reads above 512),
`TcTamperedBackup` (a write machine that reports a changed backup), `TcSendAfterDisconnect`, `TcRateChange` (read and
write machines of `clone_read_rate` and `clone_write_rate`), `TcOddRate` (machines that ask for a rate no gate entry
admits), `TcUndeclaredRate` (machines that, after the admitted rate-change request, emit a `Configure` with a rate the
protocol does not declare), `TcProbeWrite` (a probe that sends the end frame of a write) and `TcProbeConfigure` (a probe that emits
`Configure`).

`packs/toyclone/src/fake_radio.rs` is a stateful, sans-IO fake TC-1: it holds an image, answers the block clone and
applies writes, and can change its model or firmware, change a byte between two reads, corrupt a byte or alter a
volatile byte after a write, and drop (at a block write, after the write or after the n-th rate-change acknowledgement)
and come back after a number of reopen attempts, or never. With `with_line_rate(rate)` it answers only while the rate
its bench reports (`set_line_rate`, on each `Control::Line`) equals its own; it acknowledges the declared rate-change
request at the old rate and then switches, a reopen puts it back to its base rate, and `ack_without_switch()` keeps the
old rate. Without the opt-in it ignores line rates. The recorded driver scenarios are in `conformance/toyclone/driver/` (one directory per scenario,
one transcript per line the driver opens).

### Protocol generations, minimum firmware and variant query (schema 0.3.11, capability P29)

A protocol dictionary may declare three optional things, checked once by the Rust loader of `rigpack-proto` (nothing is read at run time):

- `minimum_firmware` (`version`): a known firmware below it is refused by the driver with `firmware-below-minimum` (exit code 4), at the earliest point the firmware is known: an identify whose answer names it; a read or live get whose given identity names it, before any line is opened; a write or live set whose image or given identity names it, before any line is opened; a write or live set whose backup identity names it, after the backup read and before any write-path frame. A write whose image firmware is unknown is refused too. A pack tells the driver through `DriverPack::minimum_firmware`.
- `generations`: an ordered list, each with a unique `key`, an inclusive lower firmware `threshold` (strictly ascending, the first not below the minimum) and the `sequences` that make up its command set. `Generations::choose(firmware)` picks the last generation whose threshold is at or below the firmware; an empty or unparsable firmware selects the first one and is never below the minimum. The pack's machine factories and `DriverPack::session` pick the machines and the gate session from the identity. A generation adds no gate rule: the entries of one generation carry `targets` that only that generation's sessions use (the session target is derived from the identity), so a frame admitted only in one generation's session is refused in the other's, on both paths. A version is dot-separated unsigned decimal components compared numerically, a missing component counting as 0.
- `variant_query`: a `read_allowlist` entry (no opt-in, no targets: the identify runs in the empty session; no `write_set` entry may admit it), the `models` it applies to, the `step` it runs in and `error_replies`, each a whole reply frame (hex) that selects one declared variant model code. The sans-IO `Identify` machine of `rigpack-proto` runs the ident (the pack's `IdentifyHooks`), sends the query only for those models, keeps the model on the normal answer and fails on any other reply.

A layout of `fields.json` may declare a `firmware` range (`from` inclusive, `until` exclusive, either optional; fields schema 0.1.8). `FormatDef::choose_layouts(model, firmware)` returns the layouts of the model that hold at the firmware; a layout without a range always holds, so a format without ranges chooses exactly as `layouts_for_model` does. An empty or unparsable firmware is `Unknown` when a layout of the model has a range. The loader refuses an unparsable bound, a lower bound that is not below the upper, and two layouts of one model with overlapping ranges.

toyclone declares, with made-up values marked `[?]`, the minimum 0.90, generation `g1` (from 0.90: the ident `TC?` answered `TCOK TC1A`, the end frame `TCEND`) and generation `g2` (from 2.00: the ident `TC2?` answered `TCOK2 <model> <firmware>`, the end frame `TC2END`), and a variant query `TCVAR?` for `TC1B`: the error reply `TCVAR ERR 7` selects `TC1C`, `TCVAR OK` keeps `TC1B`. Its fake radio answers as either generation (`as_generation_2`), holds any firmware, and answers the query with a chosen reply (`with_variant_reply`). The generated scenarios are in `conformance/toyclone/generation/`.

### The variant set (schema 0.3.12, capability P34)

A protocol dictionary may declare one optional `variant_set` (ADR 0027), checked once by the Rust loader of `rigpack-proto`:

- `fields`: the variant fields, each with a unique `key`, a `doc`, an `evidence` mark and a `source`.
- `pairs`: each with `models` (two model codes, unordered), `fields` (the keys of the variant fields in which the two models differ), a `doc`, an `evidence` mark and a `source`.

The loader refuses a repeated field key, a pair that names the same model twice, the same pair twice (in either order), a pair with no field and a pair that names an undeclared field key.

`DriverPack::variants()` returns the set. It is compiled in and empty by default; nothing at run time (no file, environment variable, configuration, binding call or MCP client) adds to it.

Driver step 5 compares the model in two parts. Equal models pass. Two models that form a declared pair pass only when the operator confirmed the difference for this write; without it the run ends with `variant-confirmation-required` (exit code 4, the message names both models and the variant fields), reported after the firmware and size checks, so a firmware or size mismatch keeps its own code, confirmed or not. Any other model difference is `model-mismatch`, confirmed or not. The confirmation widens no gate and changes no image policy decision. It applies to writes only: read, identify and live get or set still say `model-mismatch`. It is per write and never stored. It is given as `--confirm-variant` on the CLI `write`, `confirm_variant=True` (keyword-only) in Python, `confirmVariant: true` in JS (only the boolean `true` counts) and the optional boolean `confirm_variant` of the MCP tool `radio_write_plan`, which is bound into the plan token; `radio_write` takes only the token, and a token from a plan without it never confirms. The dry run JSON always has the members `variants` (a list of `{model, fields}`) and `variant_confirmed` (a boolean).

toyclone declares, with made-up values marked `[?]`, the model `TC1D` (layout a, size 1734, as `TC1A`), the fields `output_stage` and `front_panel` and exactly one pair, `TC1A`/`TC1D`. A confirmed variant write passes step 5, saves the backup and is then refused by the unchanged image policy (`policy-refused`) before any write-path frame; the complete confirmed write with its read-back is proven in the driver unit tier.

### Read-back refinements (schema 0.3.13, capability P32)

A protocol dictionary may declare one optional `readback` object (ADR 0032 approval (c)), checked once by the Rust loader of `rigpack-proto`. Every entry has a `key`, the `models` it applies to (the declaration is scoped by model), a `doc`, an `evidence` mark and a `source`:

- `masks`: a per-bit mask. `offset` is the image offset of the first mask byte, `mask` has one mask byte per covered byte; a set bit may differ in the read-back.
- `rewritten`: a commit-rewritten range (`offset`, `size`) whose bytes the radio may rewrite at commit.
- `secret_views`: secret `ranges` that the normal read returns as the byte `fill`, and a privileged read made of the read-only `opt_in` and the `entries` (ids of `read_allowlist`) it sends; the privileged read returns the ranges in full.
- `drift_checks`: `ranges` that a read-path session reads, then the read-only `opt_in` command (`entry`, a `read_allowlist` id) is sent, then the ranges are read again.

The loader refuses, naming the entry: a repeated key, a size of 0, a mask that is empty or all zero, overlapping masks or rewritten ranges, an opt-in that does not exist or is not read-path only, an entry that is not in the `read_allowlist` (an entry of the `write_set` included) and a drift range that overlaps a secret range. A pack's declared masks and ranges must not overlap the volatile ranges (F23) of the layout of any model they name; each toy pack has a unit test for that.

`DriverPack` gets three items, all compiled in, none by default: `readback(identity)` (masks, rewritten ranges, the secret view and the drift check of the identity's model, empty by default), `privileged_read_machine(identity)` (a pack error by default) and `drift_machine(identity)` (a pack error by default). No file, environment variable, option, MCP argument or binding parameter can add, widen or switch off a declaration.

The driver's read-back compare first leaves out the volatile ranges. It then tolerates a differing byte only inside a rewritten range, or inside a mask when every differing bit is a set bit of its mask byte; any other difference ends with `readback-mismatch` (exit 3), and a secret range is compared, never tolerated. Each tolerated byte is counted per declared entry. A written report carries `readback_tolerance`: every declared mask and rewritten range, masks first, each in declaration order, with `kind` (`mask` or `commit-rewritten`), `key`, `offset`, `size` and `count` (0 included). Volatile ranges never appear; the dry-run and unchanged reports do not carry the list. The CLI prints each entry with its count under the report line.

For a model with a secret view the read, the backup and the read-back run the pack's privileged read behind the read-path gate with the view's opt-in enabled. For a model with a drift check a live write runs a read-path `drift-check` session after the backup and before the write session; two different reads end the run with `drift-detected` (exit code 4, a refusal: the first differing offset and both bytes), with no write session and no write-path frame. A dry run lists the `drift-check` session with its block counts.

toyclone declares, with made-up values marked `[?]`: for `TC1A` the mask `tc_status_bits` (offset 120, bytes `0x0F 0x80`) and the rewritten ranges `tc_commit_stamp` (1698, 4) and `tc_commit_spare` (1702, 2, which the toy radio never rewrites); for the model `TC1E` (layout a, read only) the secret view `tc_secret_keys` (300, 4 bytes, fill `0xFF`, opt-in `tc_diagnostics`, entry `rd_diagnostics`) and the drift check `tc_drift_probe` (64, 8 bytes, the same opt-in and entry). toypacket declares the mask `tp_status_bits` (100) and the rewritten ranges `tp_commit_stamp` (120, 4) and `tp_commit_spare` (124, 2) for its three models. The fake radios rewrite and flip the declared bytes at commit (`flip_at_commit`, `rewrite_at_commit`), and the toyclone fake drifts across the second diagnostics request of a line (`drift_on_diagnostics`). The driver scenarios `readback_tolerated`, `readback_outside_mask`, `readback_outside_range` and `drift_refused` (toyclone) and `readback_tolerated` and `readback_outside_range` (toypacket) record the expected result and, for the tolerated one, the tolerance counts in the `driver` block.

### Record scope, verification read and verify pass (schema 0.3.29, ADR 0039)

Three further optional parts of the `readback` object. They only keep the compare as strict or make it stricter (see
`docs/SAFETY.md`); a dictionary below 0.3.29 that uses one is refused.

- `masks` and `rewritten` entries may carry `record`, the key of a record in the pack's fields dictionary. Then `offset`
  counts from the start of the record and the entry applies in every instance of that record in the image and nowhere
  else. The loader refuses an unknown record, an entry that does not fit inside the record, and scoped entries that
  overlap within one instance. In the write report a scoped entry is one entry with its offset relative to the record.
- `verification_reads`: `opt_in` (read path only), `entries` (`read_allowlist` ids, never a `write_set` id) and `ranges`
  (image ranges, no size 0, no overlap, inside the image) that the read replaces. At most one per model. The pack's
  `DriverPack::verification_machine` is the read-path step; it ends with the bytes of the ranges in order. The driver
  compares the replaced ranges exactly: no mask, rewritten or volatile tolerance applies there.
- `pass_markers`: a `pass` (`normal` or `verification`) with either `records` (a list of record classes) or `record`,
  `field` and `values` (an unmasked `u8`, `u16le`, `u16be`, `u32le` or `u32be` field of the record; an instance whose
  field holds one of the values in the approved image takes the pass, every other instance is normal). A record of the
  verification pass must lie inside the replaced ranges, and the model needs a verification read. An unmarked record takes
  the normal pass. Each byte is compared once.

`Readback::with_layout` (called by the pack's `DriverPack::readback` through `ReadbackSet::for_model_in`) attaches the
instances of each named record from the identity's regions; `ReadbackSet::check_spec` is the loader's check against the
layout and runs in `Protocol::from_spec`.

toyclone declares, for the made-up model `TC1D` (layout a, `[?]`): the scoped mask `tc_channel_flags` (record
`tc.channel_a`, relative offset 6, mask `0x0F`), the scoped range `tc_channel_tail` (relative offset 14, size 2), the
verification read `tc_verify_channels` (the channel records, 98 and 1600 bytes, opt-in `tc_diagnostics`, entry
`rd_diagnostics`) and the verify pass `tc_verify_tone` (the channel records whose tone code is 7 take the verification
pass). The driver scenarios `verify_accepted` and `verify_mismatch` record the clean write and the mismatch that the
verification read catches.

### Mirrored live item, bit fields and short and long forms (schema 0.3.30)

Three optional, additive declarations. A dictionary below 0.3.30 that uses one is refused, and the message names the
property and `0.3.30`. Every existing dictionary validates unchanged.

- **`items[].mirror`** (`record`, `field`, `selector`): the live item mirrors one field of the currently selected
  channel. `selector` is the key of another declared item whose decimal value is the number of the selected channel,
  counted from 1. The protocol loader refuses a selector that is not a declared item, is the item itself or is itself a
  mirror; the pack's spec check (`Protocol::from_spec`) refuses a `record` that is not a record of the pack and a
  `field` that is not a field of that record. Every refusal names the item. It is a declaration only: live get and set,
  the driver and the write path do not change. The one consumer is `rigpack_proto::mirror_target`: from the mirrored
  item, the selector item's answer value, the mirrored item's answer value and the number of instances of the record it
  returns the record, the 0-based instance (the channel number minus 1), the field key and the value, or a named
  `MirrorError` (the item mirrors nothing, the selector is 0, is not a decimal number, or is past the instances).
- **`bit_offset` and `bit_count`** on a field of a binary frame layout: an MSB-first bit range. Bits are numbered across
  the field's bytes in frame order, bit 0 is the most significant bit of the field's first byte, and the value is the
  unsigned integer those bits form, most significant first (`rigpack_proto::msb_bits`). The two come together. The field
  `width` may then be 1 to 8 bytes (without a range it stays 1, 2 or 4). The loader refuses a count of 0 or above 64, a
  range past the field's last bit, and a bit field that declares `byte_order` `le`, naming the layout and the field. Two
  bit fields may share the same bytes and each reads only its own bits.
- **`forms`** on a binary frame layout (`short_length`, `long_length`) and **`long_only`** on its fields: the layout has a
  short form and a long form of exact frame lengths. A frame of the short length has the fields that are not `long_only`,
  a frame of the long length has every field, a frame of any other length does not parse; a declared length field and
  checksum must still hold for the frame's actual length. The loader refuses a short length that is not below the long
  length, a common field past the short length, a long-only field past the long length, a field marked `long_only` in a
  layout without `forms`, and a length field that is `long_only`.

What each kit consumer does with them. The **request-driven write decoder** (`request_write`) reads both: its request and
data layouts may use bit ranges and the two forms, and the rules for serving slices from the approved image do not change.
The **operator value fill** and the **gate** do not read them: the protocol loader (which every pack loads) refuses an
operator value, and a gate entry (`read_allowlist`, `write_set`, `deny`) whose structured matcher reads such a layout,
also through a payload layout, naming the operator value or the entry and the layout. The gate's matcher and its
decisions do not change. (The gate's own layout loader still ignores unknown layout properties; the refusal lives in the
protocol loader.)

toyclone declares the made-up items `channel` and `channel_tone` (`channel_tone` mirrors `tc.channel_a.tone`, selector
`channel`), with the transcript `conformance/toyclone/mirror/get.json`. toypacket declares the made-up request layout
`tp_rq_packet` / `tp_rq_msg` (a 12 bit address and 4 flag bits, a more bit and a 7 bit count, a long-only tag byte; short
form 3 inner bytes, long form 4) and the request-driven write `tp_request_write_forms` (model `TP1A`, made-up firmware
`RQ-2.0`), with the transcripts `conformance/toypacket/request_write/forms/`. All values are guesses (`[?]`).


### Request-driven write (schema 0.3.15, capability P26, ADR 0026 option 2)

In a request-driven write the radio asks for an address and a count, and the host answers with that slice of the approved image, in the radio's order and size. A protocol dictionary may declare one optional `request_write` array, checked once by the Rust loader of `rigpack-proto`. Every entry has a `key`; the `models` and the `firmware` strings it applies to (an identity matches when both are listed); the write `sequence` and the `request_step` of that sequence (its framing and timeout apply to the radio's requests); the `request` (the frame layout of the radio's request with its `address` and `count` fields) and the `data` (the frame layout of the host's data frame with its `address` and `count` fields); the `payload_offset` where the image bytes start, counted from the start of the layout that holds the address and count fields; and `zero_count` (`end`: a request for zero bytes ends the data phase, or `refuse`). A field is `name`, or `layout.name` when the name is not unique along the payload layouts. The loader refuses, naming the entry: a repeated key, an empty scope, a model that no `write_set` entry targets, an unknown sequence, a request step that is not a step of the sequence, an unknown or non-binary layout, an address or count field that does not exist or that lies in two layouts, a payload offset inside the address and count fields, and a schema version below 0.3.15. The declarations are compile-time pack data; nothing at run time adds, widens or switches off one.

`DriverPack` gets one item, none by default: `request_write(identity)` returns the declaration of the identity (`Protocol::request_write().for_identity(..)`), or none. The pack's `write_machine` then builds the request-driven machine for exactly that identity and the host-driven one for every other.

The kit supplies the machine shape in `rigpack_proto::request_write`: `RequestWrite::serve(&ApprovedImage, address, count)` returns exactly those bytes of the approved image, or a `ServeRefusal` that names the offset and the region (a range that is not fully inside the image, or a count of zero that the declaration forbids); `RequestServer` is built only from an `ApprovedImage` (no constructor takes raw image bytes), follows the radio's requests, serves a repeated request again and answers each with `Reply::Serve`, `Reply::End` or `Reply::Unexpected`; `send_served` emits the data frame as the action `Action::Serve`, never as a plain `Send`. A frame the machine cannot serve is a `Serve` with no frame bytes, which the driver's check refuses.

The driver checks every `Serve` before the gate: it decodes the radio's request and the data frame with the declaration (`RequestWrite::decode_request`, `decode_data`) and compares them with the `ApprovedImage`. A difference, or a request outside the image, ends the session with the driver error `served-bytes-differ` (exit code 4), which names the offset and the region; that frame and every later frame are never sent. A checked frame still goes through the unchanged gate of the write path (a count above the write rule's length range is `gate-refused`). In such a session every write-path frame other than the declared control frames must be a checked data frame.

toypacket declares, with made-up values marked `[?]`, `tp_request_write` for the model `TP1A` with the made-up firmware `RQ-1.0` (no existing image carries it). Its data frames are the write blocks that `wr_block` already admits, so its gate rules and both gate corpora are unchanged. The fake radio `FakeRadio::requesting` asks for slices in its own order and size, repeats one request and skips the slices that equal the backup. `tools/make_fixtures_toypacket.py` writes the scenarios `success` and `out_of_image` to `conformance/toypacket/request_write/`.

## 11. The toypacket pack: run-time tables and a sealed container

`packs/toypacket` (crate `rigpack-pack-toypacket`, made-up radio TP-1) is the second reference pack. This part has the
file side and a packet protocol over USB (the radio side, the last subsection of this part, with the driver's packet
session). Its dictionaries are in `packs/toypacket/spec/` (`fields.json`, `enums.json`, `undecoded.json`,
`check.json`, `version.json`, `protocol.json`), every statement with an evidence mark.

### Live-set options (schema 0.3.16, capability P30)

A protocol dictionary may declare one optional `live_set` array (ADR 0032 approval (d)), checked once by the Rust loader of `rigpack-proto`. Every entry has a `key`, the `models` it applies to (a model appears in one entry only), the `temporary` items and the `link` items. A temporary item names its `item` (a key of `items`, which has a set command) and its `restore`, which is `set`: the item's own declared set command filled with the value read before the set, nothing else. A link item names its `item` and an `opt_in` flag. The loader refuses, naming the entry: a dictionary below 0.3.16 that carries the array, an unknown item key, an item listed twice, an item that is both temporary and link-changing, a duplicate or unknown model scope, and a restore other than `set`.

`DriverPack::live_set_options(identity)` returns the declaration of the identity's model; it is compiled in and empty by default, and no file, environment variable, option, client or binding call adds or widens one. A pack with a declaration for a model builds the tolerant machines for that model: `LiveMemory::tolerant()` makes a refusal of an item, a stray answer and an unanswered item results instead of the end of the run (`Outcome::Items` with an `ItemResult` per item in request order); without it the machine fails as before, so a model without a declaration keeps today's behaviour. For a declared model the driver sets only the items whose requested value differs from the old value, restores the temporary items it changed, and sets a link item last (see `docs/SAFETY.md`).

toyclone declares, for its model `TC1C` only (made up, `[?]`): the temporary item `squelch` and the link item `backlight` with the opt-in set, using its existing live items. Its gate rules do not change, and its fake radio can refuse one item (`nak_set`), send a late answer (`late_answer_before`), stay silent (`silent_get`) and raise an interrupt flag at the n-th set frame (`interrupt_at_live_set`).

### The image and its directory

`tp_image` has one variable layout, `main`. Its spec has the header region only; everything else is found at run time:

    header (32)   directory (8 bytes per entry)   tables, one after the other, in the order of the directory

The header names the number of directory entries and the size of the image. An entry has the table id, flags and the
offset, record size and record count of the table. The ids are an enum (`tp.table`); which record a table holds, and
whether it is an array or a single record, is in the `params` of the format. There are three tables: `channels`
(spec record 16 bytes), `zones` (20 bytes) and `settings` (one record, 12 bytes). The record size of a table in a
*file* may differ from the spec's. The pack therefore

* overrides `Format::regions`: it reads the directory and returns regions that tile the file without a gap or an
  overlap (the header, the directory, one region per table that has records). A directory that does not describe a
  sound image is a parse error with an offset and a region. A region keeps its `record` whatever the record size in
  the file: readers walk it by the stride of the region (`record_stride`: size over count), as the generic accounting,
  dump and diff do;
* decodes with `Codec::decode_record_sized` and encodes with `Codec::encode_record_sized`: only the fields that lie
  completely inside the size are decoded. The bytes of the other fields that exist (a cut field's first byte, or the
  bytes behind the spec's record) are kept in `unknown_hex`, built from `Codec::residual_mask_sized` plus the cut fields.
  Offsets, counts, the entry count and the total size are derived on build; the document's `directory` keeps the table
  and the record size of each entry.

The records show a UTF-16LE name with a padding (`tp.channel.name`, zero padded; `tp.zone.name`, space padded), an enum
with a raw number that has no name (`tp.mode`, code 7), range fields (`power`, `dwell_ms`, `depth`, `volume`), an
undecoded range (the reserved bytes of the header, kind `zero`, in `undecoded.json`) and one secret (the PIN of the
settings, a made-up four-digit number). The secret is redacted in every export, written to the secrets document of a
lossless export and handled on import as for toyclone (secrets document, original file, or refused).

### The container

`tp_container` (`.tpc`) is a plain 16-byte header (magic, version, body length, image length, checksum) and a body.
The body is the image **compressed** with a made-up run-length scheme (F4) and then **obfuscated** by XOR with a repeating
key (F3). The header checksum is declared in the spec, not coded (F24, section 13). The key is one fact, `params.xor_key_hex` of the format. The scheme has exactly one canonical encoding: a
control byte below `0x80` starts that many plus one literal bytes, `0x80` to `0xFE` repeats the next byte three to 129
times, `0xFF` is invalid; the encoder is greedy. The decoder accepts any valid stream. A stream that is valid but not
canonical keeps its bytes: the lossless document has `container.stream_hex` only then, and a build uses it (it must
decode to the image of the document), so the file is rebuilt byte for byte. Without it a build recompresses. A
checksum mismatch, a truncated stream, a bad control byte and a wrong length are parse errors with an offset and the
region `tp_container.header` or `tp_container.body`; none panics. `views()` gives the file and the decompressed image
with its run-time regions (offsets inside the image).

### Checks

The generic codes apply (`structure`, `unknown-bytes`, `value`, `unknown-version`, the model codes, `round-trip`). The
pack lists `ByteAccounting`, which takes its regions from `Format::regions` (the run-time regions of the directory) and
walks every record by its stride, so the enum, range and step checks also cover tables with another record size than
the spec's. The pack adds `tp-directory` (a table that is outside the image, overlaps another, leaves a gap, is listed
twice or has an id the spec does not name) and `tp-checksum` (the container checksum). For the image inside a
container the pack's container rule runs the same accounting on the decompressed image, so findings there have offsets
inside the image.

### Fixtures

`tools/make_fixtures_toypacket.py` (called by `tools/make_fixtures.py`, from its own copy of the facts) writes
`conformance/toypacket/files/` (images with channel records of 16, 20 and 15 bytes, an empty-ish image, an edit pair,
three containers, one with a non-canonical body; each with plain and lossless documents, a secrets document, a detect
and a findings sidecar) and `conformance/toypacket/check/` (mutants with their expected findings). The integration
harness replays all of them (`cargo test -p rigpack-pack-toypacket --features integration`); a Kit that holds both
synthetic packs detects every fixture of both as exactly one format of one pack.

### The toypacket live items (ADR 0017)

All made up. The model `TP1A` alone has the live items `gain` (0 to 15) and `tone` (0 to 9), listed in `items` of its
protocol. The live machines enter the programming mode, ask for the identity, send one frame per item and leave: the
get frames are admitted by `rd_live_get` on the read path, the set frames by `wr_live_set` in the write set only.
`DriverPack::live_set_frames` lists the set frames. The model declares no live-set options. The fake radio can refuse
an item (`refusing_live_item`), keep the old value after the acknowledgement (`ignoring_live_item`) and drop the link
at a set (`dropping_at_live_set`). The generated scenarios are in `conformance/toypacket/live/`.

### The toypacket protocol (schema 0.3.1)

`packs/toypacket/spec/protocol.json` is the made-up TP-1 packet protocol, defined once; every value is invented. It
follows `protocol.schema.json` 0.3.1, an additive step of 0.3.0: `transport` is optional, but a file needs `transport`
or `usb` (`anyOf`), and a sequence may be of the kind `packet`. 0.3.0 dictionaries stay valid (toyclone keeps 0.3.0).
`Protocol::transport` is an `Option`, `Protocol::usb()` has the USB settings, and the machines of the kit emit no
`Configure` when there is no serial transport. `BlockClone` and `LiveMemory` refuse a `packet` sequence with a spec
error that names it; the machines of a `packet` sequence are the pack's.

- **Frames.** A packet is `A5 len(2 be) payload chk`: the length is the payload length, the checksum is `sum8` of
  everything before it. The inner message is `cmd(2 be) selector(7A) mode address(2) length(2) data`; a read by table
  entry has `table(1) entry(2)` and the announce has `transfer_length(4) image_length(4)`. The gate describes the
  envelope four times (`tp_packet`, `tp_packet_data` whose inner length field says the data length, `tp_packet_entry`,
  `tp_packet_announce`), each with a `payload` span that names its inner layout, and its rules use nested `payload`
  predicates. An answer is `cmd|8000 selector status body`; status `15` is a refusal. The answers have the framing
  `packet_answer` (length prefixed, adjust 4).
- **Machines** (`packs/toypacket/src/proto.rs`, `Flow`/`Core`): every run enters programming mode with the made-up
  password, idents, does its work, and leaves. `read_image` reads by address in blocks of the block size,
  `read_entries` reads records by (table id, entry id) and returns `Values` with the key `<table>/<id>` and the record
  as hex, and `write_image` takes only an `ApprovedImage`: it reads the backup (a block that differs from the approved
  backup ends the run with `unexpected-answer` before any write frame), emits `SaveBackup`, compresses the image with the
  pack's canonical run-length scheme (the function of the container), announces the transfer length and the image
  length, sends the stream in blocks (an address and a length of a write block address the compressed stream), and
  leaves; the radio installs the image at the leave. A refusal of the password is `nak` at the step `enter`. A radio
  that answers the ident with the maintenance class ends the run with `unexpected-answer` at the step `ident`, after
  exactly the enter and the ident frame.
- **Rules** (`TpGate`, `gate.rs`, `driver.rs`): the read allowlist pins command, selector and mode of enter, ident,
  read block, read entry and leave; the read block is capped by the session bound `image_length`. The write set has the
  announce (range predicates on both lengths), the stream block (capped by `transfer_length`) and a clock set behind
  the write-only opt-in `tp_clock`. A deny entry matches every enter frame and excepts only the programming-mode
  entry, so the maintenance enter is denied on both paths; a second deny entry refuses an unsafe leave mode. The image
  policy lets the table area change and preserves the header, the directory and, through the pack resolver
  `tp_locked_zones`, the zone records the backup marks as locked. `DriverPack` gives the identity from the image
  header (none for the maintenance identity and for unknown models), the machines, a session with the static bounds
  (`image_length` and the worst-case compressed size as `transfer_length`) and the regions. `driver::announced`
  reads the announced transfer length from an announce frame, so the driver narrows `transfer_length` to the length
  of the compressed stream for the rest of each write session; a data block beyond it is refused before it is sent.
  The packet sessions of the driver run against the fake radio (`radio_tests::through_the_driver`) and the recorded
  driver scenarios of `conformance/toypacket/driver/` (replayed by the integration tier of `rigpack-io`).
- **Fake radio** (`fake_radio.rs`): a stateful, sans-IO responder: wrong password refused, commands outside the
  programming mode refused, ident (normal or maintenance class), read by address and by entry, announce, stream blocks
  into a buffer of the announced length, and a leave that installs the image only when exactly the announced length
  arrived and the stream decompresses to the announced image length. It injects no answer, a short answer, a wrong
  checksum, a refusal or a disconnect.
  A locked radio can echo the received phrase in the body of its good unlock answer (`FakeRadio::echoing`, plain or
  padded form), which the redaction tests use; without the option its answer is unchanged.
- **Fixtures.** `conformance/toypacket/proto/` has four images (normal, edited, and the two with the maintenance model
  code) and the recorded sequences `read_image`, `read_entries`, `write_image`, `maintenance_read`,
  `maintenance_write`, `error_password`, `error_timeout`, `error_short_answer`, `error_checksum`, `error_nak` and
  `error_disconnect`, in the layout of section 8 (inputs: `image`, `radio_holds`, `entries`). Each `recv` event is one
  packet; a replay feeds it as recorded and one byte at a time. `conformance/toypacket/gate/corpus.json` is the
  differential corpus (fixed seed, the five classes, eight configurations) with the decisions of the twin
  `tools/protocol_gate.py`; the toypacket gate registers no refinement, so the Rust gate decides exactly the same.
  `tools/make_fixtures_toypacket.py` writes them from its own facts.
- **Tests.** Unit: `packs/toypacket/src/radio_tests.rs` (the machines behind `Gate::gate_actions` against the fake
  radio, the four refusals, the policy, the resolver, the driver pack). Integration: `tests/integration/radio.rs` (the
  recorded sequences over `rigpack-io`'s `PacketFake` as `GatedFrame` values, the four refusals with zero sends on the
  transport, the corpus replay).

## 12. Table edits: references, derived values and `Kit::edit`

A pack that wants edits (add, delete, move an entry of a table) describes them in `fields.json` (schema 0.1.5, ADR 0016).
Code carries no second copy; `Spec::new` checks every rule once and refuses a bad one with the key of the entry.

```json
"tables": [{"key": "tp.channels", "path": "channels", "record": "tp.channel", "identity": "position", "min_live": 1,
            "evidence": "E", "source": ["capture"]}],
"references": [{"key": "tp.list_members", "field": "tp.list.members", "path": "lists.*.members",
                "table": "tp.channels", "base": 1, "none": [0], "on_delete": "drop", "evidence": "E",
                "source": ["capture"]}],
"derived": [{"key": "tp.d_list_size", "kind": "count", "field": "tp.list.size", "target": "lists.*.size",
             "of": "lists.*.members", "evidence": "E", "source": ["capture"]}]
```

- **Identities.** `position`: a reference holds the index (plus `base`). `slot`: the list holds every slot and a
  liveness bitmap (`live`, a document path) says which are in use; a delete clears the bit and leaves the record as a
  stale slot. `id`: a reference holds the value of an integer field (`id_field`); inserts, deletes and moves never
  change it. An add without an id gets the smallest unused id above every `none` value; a duplicate id is invalid.
  Fields schema 1.5.0 also declares `id_key` (`key`, `min`, `max`, both inclusive) of an `id` table, for a list whose
  numbers the format gives and no field of the record holds (ADR 0059). A table declares exactly one of `id_field` and
  `id_key`. The loader refuses, and names the table and the property, an `id_key` beside an `id_field`, without either
  on an `id` table, on another identity, with `min` above `max`, with a negative `min`, with an empty key or a key with a
  dot, with the key `index` or the doc_key of a field of the record or of a field of an inline sub-record (a sub-record
  without a doc_key of its own, at any depth: its fields are keys of the entry), with a `capacity`, and in a fields
  file below schema 1.5.0. A `sort` rule may name the key. Changing a table from `position` to `id` with `id_key` changes what
  `slot` and `at` mean: they are the number. The import of the format takes the number from the `id_key` before any key
  that the format derives from it (a label, for example).
- **References.** A referrer is a scalar, a list of values or a bitmap (the document lists its set bits). `path` may
  use `*` for the elements of a list. `none` and `keep` values are never renumbered.
- **Delete policies.** `refuse` (a `dangling-reference` finding per referrer), `clear`, `drop` (counted lists and
  bitmaps), `gap`, `fallback` (a target that is renumbered like any reference). A table with `min_live` refuses a delete
  that would go below it (`min-live`). A slot table without a free slot refuses an add (`table-full`).
- **Moves.** `on_move: follow` (default) renumbers a reference with the entry, `stay` keeps its value. A slot move
  needs a free target slot. A move in a table with `sort` is an invalid request; an add into it lands at the sorted
  position, after entries of an equal key.
- **Derived kinds.** `count` (live entries of a table or elements of a list), `copy`, `member_at`, `compare` (`eq` or
  `ne`, against a value or a constant), `class_bitmap` (first-match classes by value range, plus an `any` bitmap) and
  `referenced` (a flag on each target entry while a reference names it). They are recomputed only by an edit, in
  dictionary order; parse, import and build never touch them.
- **`Kit::edit(&Parsed, &[Edit])`.** `Edit` is `Add { table, at, entry }`, `Delete { table, index }` or
  `Move { table, from, to }`. The edits run in order on the lossless document as one atomic step. The result is
  `EditOutcome::Applied` (document, bytes, notes) or `EditOutcome::Refused` (findings with code, offset and region, no
  bytes). An invalid request (unknown table, index out of range, an entry that does not encode, a move in a sorted
  table) is an `Error` that names the table and never holds a value of the file.
- **Fixtures.** `conformance/<pack>/edits/<case>.json` (`spec/schema/edit_case.schema.json`) names a base fixture, the
  edits and the outcome: expected bytes next to the case, or the expected findings. The generators
  (`tools/make_fixtures.py`, `tools/make_fixtures_toypacket.py`) compute them from their own copy of the made-up facts.
  A pack's integration tier calls `rigpack_conformance::edits::run(&KIT, &root)`; toyclone has a slot table
  (`conformance/toyclone/edits/`), toypacket positions, ids, sorting, every policy and every derived kind
  (`conformance/toypacket/edits/`).
- **Capacity of a list (schema 1.2.0, ADR 0046).** A `position` or `id` table may declare `capacity` in one of two
  forms: one integer for every file, or a list with a number per model (`[{"models": ["TP1A"], "capacity": 8},
  {"models": ["TP1B"], "capacity": 3}]`). The file's model is the model code that detection reports. A model that no
  entry names, a file without a model code and a code that `version.json` does not list have no limit from the list
  form. A slot table (its slots) and a list that a region or a counted record field stores with a `count` have their
  capacity already: the count of the place that holds the list at the table's own path, in the layout of the file. A
  record that the format holds in more than one place (for example a second, smaller list of the same record in a
  header) does not shrink the list of the table. When the table path selects none of several places and their counts
  differ, no place is the list's own (ADR 0057): the list has no capacity from the file, `channel_lists` and
  `channels_get` report none, and the pack may declare `capacity`, which is then the limit. Without a declaration, an
  add that does not fit gives an error and no bytes. The loader refuses `capacity` on a slot table, on a list with one
  place and on a list whose path selects its counted place, a model that `version.json` does not list and a model that
  is named twice. An add at the capacity is refused with `table-full`. A file that already holds more entries parses
  and builds as before and accepts every edit but an add.
- **The name of a setting (ADR 0057).** The settings edit functions name a setting by its path below `settings`. A field
  with the `doc_key` `settings.level` and a field with the `doc_key` `level` (in a record named settings) are both the
  setting `level`; a setting in a group is `audio.level` for the `doc_key` `settings.audio.level`. When two fields give
  one name, the field of a record named settings wins, else the first field. References, side effects, conditions,
  read-only and derived rules apply to a grouped setting, and the loader accepts a reference or a derived `target`
  whose path ends with the whole `doc_key` of its field (`settings.audio.level`). A record is a settings record unless it is
  the record of a table, the record of a region with a `count`, a record that a field with a `doc_key` holds (as
  `element` or as a union case), or a record inline in one of these. The prefix counts only for a field of a settings
  record. Any other field keeps its full `doc_key`, so a row with the `doc_key` `settings.freq` is edited by that key and a loader rule compares the full
  `doc_key`. Results and findings carry the path `settings.<name>`.
- **Member lists and their minimum (ADR 0046).** A member list is a counted field whose elements a reference names:
  plain values, or member records of which one field is the reference. An edit that gives it more elements than its
  `count` is refused with `table-full`. `min_members` on the field is `{"count": 2, "below": "refuse"}` or `{"count":
  1, "below": "fallback", "fallback": {"target": 1}}`. A member is an element that does not hold a `none` value of
  its reference; a `keep` value is a member. With `refuse`, an edit that leaves fewer members than the minimum, and
  fewer than before, is refused with `min-members`, also for a new entry and for the delete of a target. With
  `fallback`, an edit that takes a list from one member to none, or creates an entry whose list has none, sets the
  fallback member: at the end of a counted list, else at the first element that is not a member, with the dictionary
  defaults for the other fields of a member record. The target is renumbered like any reference after each edit of a
  call. The edit is refused with `min-members` when the target names no live entry, is the deleted entry, or a
  counted list has no free element. A list that is already empty in the file stays as it is in any other edit. The
  loader refuses `min_members` on a field that no reference names and on a bitmap, a `count` above the field's
  `count`, a fallback target that does not fit the field or is a `none` or `keep` value, member records with more than
  one reference field, and a member record field without a default. A member list that the layouts of a format hold in
  different records, each with its own `count`, has the `count` of the record that the file's layout holds.
- **Limits in the results.** `channel_lists` gives `limits` (`capacity`, `minimum`) with what holds for every file of
  the pack, `channels_get` what holds for the opened file, and a member column or setting the field's `count` and
  `min_members`. An unknown limit is absent. Parse, import, build and check do not use these rules.
- **Target table chosen by a tag (schema 1.2.0, ADR 0046 D4).** A reference may have
  `"tag": {"field": "<key>", "value": 1}`. It applies only where that field holds this stored integer. Each target
  table has its own reference on the same `field` and `path`, so `base`, `none`, `keep`, `on_delete`, `on_move`,
  `fallback` and `name_field` stay per table. Two tag values may name one table. The tag field is a field of the same
  record as the reference's field: an integer, `bits` or `flag` field (a flag holds 0 or 1) without a `count`. The tag
  is compared as stored, also when the document shows an enum name, a flag or a scaled number.
  - **Covered forms:** a member record with a tag and a target; two masked parts of one stored word as such a record;
    one tag beside a single value; one tag for a whole list of plain values. A tag array parallel to the targets is
    not supported.
  - **The loader refuses** a tag field that does not exist, is in another record, has another type, a `count`, a
    `value_select` or no `doc_key`; a tag value that does not fit the field; two references on one path with one tag
    value; a tagged and an untagged reference on one path; two tag fields for one field and path; and a tag field that
    is `secret` or a part of a value (`doc_part`). The error names the tag field.
  - **Edits of a table.** Add, delete and move change a value only where its tag names the table. `on_delete: refuse`
    refuses a delete only for such a value. The derived kind `referenced` counts only values with the tag of its
    reference. A stored tag that no reference names is kept, and its value is never renumbered, cleared or dropped.
  - **`drop` of a member record.** In a member record of a counted list, `drop` removes the whole record, with or
    without a tag; the loader refuses it for a fixed array, a member record of a fixed array and a single value. With
    one tag for a whole list, `drop` removes the elements only when the tag of the list names the edited table.
  - **New targets.** The edit API checks a new target, also inside a member record (with or without a tag), against
    the table that the tag of the resulting entry names (`dangling-reference`). A call that gives only the target uses
    the stored tag. A `none` or `keep` value and a value under an unknown tag are accepted. A member record whose tag
    names a reference and that has no target (or a null one) is a request error that names the tag field and the
    target field, whatever the encoder does with a missing key.
  - **Not supported yet: a change of the tag alone.** A call that changes the tag of an existing entry or setting, also
    through a declared side effect, without giving its target (or target list) in the same call is a request error that
    names both fields, and nothing changes. So a tag among the settings cannot be changed through the settings call yet.
  - **Names.** With a `name_field`, export, import and edits use the table of the stored tag. A value under a tag that
    names no reference with a `name_field` is a bare integer; an import accepts it as a bare integer or as an object
    with the index and without a name text.
  - **Member lists.** The count and the minimum run once per list, over all its tags. An element under an unknown tag
    is not a member. A `fallback` of a tagged list needs a `tag` that one of its references names, and its `target` is
    checked against that reference only. The fallback member record is set with its tag (in a fixed array at the first
    element that is not a member, which may hold an unknown tag). With one tag for the whole list, the fallback is set
    only when the list holds the fallback tag, else the edit is refused with `min-members`.
  - **Document schema.** A tagged field has `x-references`: one `{key, table, base, tag: {field, value}}` per
    reference, where `tag.field` is the document key of the tag field. It has no `x-reference`.
  - **Example:** toypacket's crew member records over the tables `tp.marks` and `tp.spots`
    (`conformance/toypacket/edits/tag_*.json`, `api_edits/tag_*.json`).
- **Eligible targets (schema 1.2.0, ADR 0046 D5).** A reference may declare
  `"eligible": [{"field": "<key>", "op": "ne", "value": "AM"}]`: conditions on fields of the record of the target
  table, with the operators and the comparison of a dependency condition (`eq`, `ne`, `in`, `not_in`). A target is
  eligible when every condition holds for the entry it names. A tagged reference has its own conditions per table.
  - **The loader refuses** a condition on an unknown field, on a field of another record, on a secret field, on a
    field without a document key, on a field with `count`, `value_select` or `doc_part` (its document value is not one
    value of its type), and a value that the field cannot hold. The error names the reference and the field. A text is
    compared as the field gives it back after a build (without its trailing padding); this holds for the condition
    value as well, so an empty text or a text with padding matches a field that holds it.
  - **New names.** An edit that newly names an ineligible target is refused with `ineligible-target`: a set, a set that
    creates an entry, an add, a duplicate, a bulk set, a settings call and a declared side effect. `none` and `keep`
    values are always accepted. A value that names no live entry is still `dangling-reference`.
  - **Stored references stay.** A stored value that names an ineligible target blocks no other edit. A list may be
    given again, shortened or extended, as long as it names that target no more often than before under the same
    reference. Parse, import, build and check do not use the rule.
  - **Referrers.** An edit that makes a referenced, until then eligible target ineligible (itself, through a side
    effect or through a derived value) is refused, with one finding per referrer. A value in a slot that is not live is
    no referrer. A move with `on_move: stay` is not checked for eligibility: it names other entries as before.
  - **Derived values.** The rules are judged on the document after the derived values are recomputed, and what was
    eligible before is judged on the recomputed document before the edit. A stale stored derived value does not make
    an edit that leaves the reference and its target alone a refused one.
  - **A bulk set** is judged item by item in the order of the call. The call is atomic.
  - **Fallbacks.** A delete with `on_delete: fallback` that would set an ineligible fallback entry is refused with
    `ineligible-target`; in a `position` table this includes the neighbour that replaces a deleted fallback entry. The
    fallback member of `min_members` is never set when it is not eligible: the edit is refused with `min-members`.
  - **`references` in the results.** `channels_get` gives each column, and `settings_get` each setting, one entry per
    reference of the field in dictionary order (`column_reference` of the results schema): `list`, `base`, `none`,
    and, when they apply, `keep`, `target_key`, `tag`, `name_key`, `substitute_key` and `eligible`. A field without a reference and a
    file-only column have no `references` key.
  - **Example:** toypacket's `tp.list_members`, `tp.list_priority`, `tp.index_home` and `tp.r_crew_spot`
    (`conformance/toypacket/edits/eligible_*.json`, `api_edits/eligible_*.json`).

## 13. Container fields: checksums, load length, value policy (schema 0.1.6, checksums and scales 0.1.9)

Three optional items of `fields.json` describe what a container build has to write, so that a pack holds no sum, no
offset and no suffix in code. They are an additive change of the fields schema (0.1.5 to 0.1.6); every dictionary that
does not use them stays valid. The Rust loader (`rigpack-spec`) runs the semantic checks, and the generic module
`rigpack_codec::format::container` applies them. `tools/spec_check.py` only checks the schema.

- **Format checksums** (`checksums` of a format; F24, F30). Each entry has a `key` (unique in the format), a `kind`, the
  `field` that stores the value and a `start` (file offset of the first byte of the range). The range is either
  `end` (zero or negative: the end of the range relative to the end of the file, absent or 0 = the end of the file) or,
  since schema 0.1.9, a fixed `length` (at least 1: the range is `[start, start + length)` and does not depend on the
  size of the file); the two are not set together. The kinds (schema 0.1.9 added `sum8` and `crc32`):
  - `sum8`: the u8 wrapping sum of the range bytes. The field is an unmasked integer of exactly 1 byte.
  - `sum16`: the u16 wrapping sum of the range bytes. The field is an unmasked integer of exactly 2 bytes (`u16le` or
    `u16be`).
  - `crc32`: the standard reflected CRC-32: polynomial 0x04C11DB7 (reflected 0xEDB88320), initial value 0xFFFFFFFF,
    final XOR 0xFFFFFFFF (the check value of the ASCII bytes `123456789` is 0xCBF43926). The field is an unmasked integer
    of exactly 4 bytes. The codec implements it itself, with no crate.

  `stored_as` (schema 0.1.9) says how the value is stored: `integer` (also when absent; written with the byte order of
  the field) or `hex_upper` / `hex_lower`: fixed-width hex text in an `ascii` field of exactly 2 (`sum8`), 4 (`sum16`)
  or 8 (`crc32`) bytes, most significant digit first, zero-padded, in the declared case. A verify compares the stored
  text exactly, so text of the wrong case or with a character that is no hex digit is a mismatch (a banner that is
  read, changed and built stays byte-identical). The `suffix_hex` (every kind) is a constant that follows the range in
  the sum or the CRC. **It is not stored in the file**: the file holds only the value, so a value over the range alone
  is wrong. It must be a non-empty hex string of even length. The loader also checks that the field lies in a record that
  a region of the format places, that the range lies inside the smallest layout, and, for `sum8`, `crc32` and any hex
  storage, that the stored field does not overlap the range. Every error names the format and the checksum.
  `compute`, `apply` (write the value) and `verify` (the offset and region name of the first mismatch, with the stored
  and the computed value as 32-bit numbers) are the operations of the module; a buffer that is too short is an error with
  an offset and a region name. toypacket declares `container_sum` (`sum16`) for `tp_container` and `header_sum` (`sum8`
  over a fixed header range, stored in the header outside it) for `tp_sealed` (`.tps`); toyclone declares `banner_crc`
  (`crc32`, `hex_upper`, with a constant suffix) for `tc_banner` (`.tcb`). The packs hold no sum code: sealing,
  unsealing and the check rules call the module.
- **Scale forms of a field** (F7, F36). `scale` is a non-zero integer (document value = raw * scale + bias, scale 0 is
  refused by the loader) or, since schema 0.1.9, exactly `0.5`: the half step, document value = raw / 2. A half-step
  field needs a signed integer type of at most 4 bytes (not BCD, not text), so that every value is exact as a JSON
  number, and must not have `bias`, `enum` or `zero_value`. It decodes to a JSON integer when the raw value is even and to
  a number ending in `.5` otherwise; an encode takes a number n for which 2n is an integer and refuses any other value
  or a raw value that does not fit the type. `zero_value` (schema 0.1.9) is a string: the document value that a raw 0
  stands for; any other raw value decodes to raw * scale (scale defaults to 1). It needs an integer type and an
  integer scale and must not have `bias` or `enum`. An encode takes that string (stored as raw 0) or a non-zero
  integer multiple of the scale; it refuses the number 0, any other string, a non-multiple and a raw value that does
  not fit. A refusal names the field key, the absolute offset of the field and the region. toyclone's
  `tc.banner_values.trim` is a half step and `tc.banner_values.hold` has `scale: 10` and `zero_value: "off"`.
- **`unset_value`** (a field; F51, fields schema 1.4.0, ADR 0052). One integer document value outside the field's `range`
  that means "not set": a radio can store a fixed value, often 0, in a number field that was never set. The check, the
  edit functions, `default`, the values of a dependency rule (`condition`, `when`, `set`) and the generated document
  schema accept exactly this value besides the range, also off the `step` grid; for a counted field each element.
  Every other value outside the range stays an error. The document keeps the number: decode, encode, export, import and
  build do not change. The loader refuses, naming the field: `unset_value` without a `range`, inside `min` to `max`
  (a value off the `step` grid but inside `min` to `max` counts as inside), on a type that is not an integer type, with
  a value that the type and size cannot store (after `scale` and `bias`), and together with `enum`, `zero_value` or
  `value_select`. A file that uses it must declare `schema_version` 1.4.0 or higher. A wrong declaration hides an
  error, so the evidence of the field must cover the value. Toyclone's `tc.settings.timeout` (0) shows it.
- **`length_of`** (a field; F27). A non-empty list of region keys of an integer field. A build writes the size in bytes of
  the one listed region that the layout places, whatever the document holds. The loader checks that exactly one listed
  region is placed in every layout that uses the record and that its size fits the field. toyclone's
  `tc.container_info.load_len` names the embedded image of layout a and of layout b.
- **`value_policy`** (a field; F28). `accept` (also when the policy is absent) writes the value of the document as
  given. `regenerate` ignores the document and writes the field's declared `default`; it needs a `default`, and it is
  exclusive with `length_of`. Neither property is allowed on a field of kind zero or unused or on a derived field.
  toyclone's `save_count` is `accept`, the codec's demo dictionary has a `regenerate` field.
- **A state marker** (F25, codec part) needs no new item: it is an enum field (`tc.container_info.state` over the enum
  `tc_container_state`, `radio_read` or `new_file`), parsed, exported and built like any enum. A stored value outside the
  enum keeps its bytes and gets the usual enum finding. The refusal of a backup by the marker follows in a later work
  package; nothing in the driver or the gate reads it yet.

Container fields are applied before the checksums, so a sum covers the written load length. toyclone keeps its own
trailing container sum and applies the container fields before it.

**The lossless exception.** `parse -> build` and `export(lossless) -> import -> build` are byte-identical for every round
trip fixture. Three things are rebuilt by design and so are *not* byte-identical through a rebuild: a `regenerate` field
(the default is written, not the stored value), a `length_of` field whose stored value is wrong, and a byte range that
the format names as canonical (ADR 0050: two spellings that parse reads as equal, of which a build writes one). The owner
accepted the second exception for the declared field only, and always with a finding: toyclone's check rule
`tc_load_length` (code `bad-load-length`) reports a stored load length that differs from the embedded image, so the
rewrite is never silent. A rewritten load length is also reported by the note `rewritten` of an import, and a canonical
difference by a note of the check report.
The wrong-length file `conformance/toyclone/check/load_length_wrong.tcx` is a check case only; every round-trip fixture
holds the right length.

## 14. Copies, link rings and self-index fields (schema 0.1.10)

A region with `copy_of` repeats another region of the same format. Schema 0.1.10 lets the dictionary say which side
is authoritative, how the copy is derived, and what derived links a counted region holds. The loader checks every
declaration and names the region or field; the codec applies them (`rigpack_codec::format::copies`), so a pack holds no
offset, width or slot rule of its own.

- **`authority`** (a region with `copy_of`). `original` (also when absent) or `copy`. A parse decodes the authoritative
  side, with its transform undone; a build writes the other side from the values of the document. Without an authority
  a pair behaves as before. A copy that is truncated (`prefix`) cannot be `copy`.
- **`copy_transform`** (a region with `copy_of`). `{"kind": "prefix", "length": N}`: the copy holds the first `N` bytes
  of the original; its size is `N` and `N` is smaller than the original. `{"kind": "byte_order", "width": W}`: each
  element of `W` bytes (2, 4 or 8) of the original is stored reversed; the copy has the original's size, a multiple of
  `W`. Without a transform the copy has the original's bytes and size.
- **`text_copy`** (a text field, `ascii` or `utf8`). `{"of": FIELD, "kind": "first_chars", "chars": N}`: the field holds
  the first `N` characters of the text field `FIELD`, padded the way this field declares. When both records lie in
  counted regions of one layout, element `i` pairs with element `i` (the loader refuses regions with different counts).
  The field is derived: a plain document leaves its `doc_key` out, and a region whose keyed fields are all derived
  is left out of the document.
- **`links`** (a counted region with a record). `base` is added to every stored slot number (default 0). `ring` names
  the integer fields `next` and `previous`, the stored value `non_live` of a record that is not live and optionally
  `in_use`, an integer field that is non-zero in a live record (without it every record is live). `self_index` names
  an integer field. `regenerate` lists the model codes, each listed by a layout of the format, for which a build writes
  the links: the live records are taken in ascending slot order, `next` holds the slot (plus `base`) of the following live
  record and `previous` that of the preceding one, wrapping from the last to the first; a single live record points to
  itself; a record that is not live holds `non_live`. `self_index` of every record is its slot plus `base`. For a model
  that is not listed the fields are ordinary integer fields: they are in the plain document, a build writes them as
  given and no check reports them.
- **`copy_of` across an embedded format** (schema 0.1.14). A region may repeat a region of the format that its own
  format directly embeds (`embeds`), when both have equal size. In every layout of the copy region the original
  belongs to the layout of the same name, and the embedded part can be found in that layout of the copy's format. The
  one rule that finds it (`Spec::embedded_slot`, the rule the build from defaults also uses): the region of that
  format and layout without `record` or `copy_of`, of kind `structure`, whose size equals the embedded format's layout
  of the same name. The loader refuses every other cross-format `copy_of` and names the copy region and the reason:
  an unknown region, a format that is not embedded (the reverse direction, where the embedded format names a region of
  the format that embeds it, and an embedding more than one level deep), a size difference, a layout without the
  original or without the embedded part, and `authority` `copy` (the embedded format must decode on its own). A
  `byte_order` transform is allowed. The copy functions (`copy_pairs`, `apply_copies`, `copy_mismatches`, `derive`,
  `kept_values`, `copy_differences`) place the original at the offset of the embedded part. Called for the embedded
  format alone, the copy is not among its pairs, so the embedded image builds and checks on its own. A lossless
  document does not keep a differing cross-format copy: a build rewrites it from the original.
- **A block that is larger than the region it copies** (no schema change). A cross-format `copy_of` needs equal
  sizes, and the `prefix` transform is for the opposite case, a copy that is smaller than its original. When a block
  of format `b` starts with a repeat of a region of the embedded format `a` and the other bytes are its own, split
  the block into adjacent top-level regions: one with `copy_of` whose size equals the original's size, and one or
  more without `copy_of` for the own bytes. The own bytes may lie before or after the copy. The own region is decoded
  through its own `record` or is of kind `unknown`. Each byte has one owner: the copy is derived from the original,
  the own bytes are decoded or kept as they are. The copy functions write and compare only the copy region. A field
  cannot span the border between the two regions, because each region has its own record. The own region must not
  look like the embedded part: a region of kind `structure` without `record` and with the size of the embedded
  layout would match the rule that finds the embedded part (`Spec::embedded_slot`); use another size, another kind or
  a `record`. The same split works for a copy of a region of the same format. Example, a 4-byte original `a.head`,
  a 16-byte block in format `b` made of a 4-byte copy (offset 20) and 12 own bytes (offset 24):

  ```json
  {"key": "b.block_copy", "format": "b", "layouts": ["l"], "offset": 20, "size": 4, "kind": "structure",
   "name": "Block copy", "copy_of": "a.head"},
  {"key": "b.block_own", "format": "b", "layouts": ["l"], "offset": 24, "size": 12, "kind": "unknown",
   "name": "Block own bytes"}
  ```

  The two regions are adjacent: 20 + 4 = 24, and together they cover the 16 bytes of the block. The loader refuses the
  one-region form (`size` 16 with `copy_of` `a.head`) and its error advises the split. The made-up toyclone container
  is the working example, with the own bytes before the copy: the opaque blob followed by the settings mirror.
- **`in_use`** (schema 0.1.15, a counted region with a record; ADR 0035). Which records are in use, with evidence marks,
  and exactly one of two sources: `bitmap`, the key of a bitmap field (bit `n` set, in the field's `bit_order`, means
  logical record `n` is in use; the record of the bitmap is held by a region without a count in every layout of
  the declaring region, and the bitmap has at least as many bits as the count), or `field`, the key of an integer or
  `bits` field of the region's own record (non-zero means in use). The loader keeps liveness described once: with a
  slot-identity table over the record, the bitmap's `doc_key` is the last segment of the table's `live` path, and
  with `links.ring.in_use` the `field` is that field. Byte accounting then leaves the field-based undecoded ranges
  and the `field_enum` and `field_range` checks of an unused record out (sub-records too); every other rule is
  unchanged. Without `in_use` every record is checked. When the bitmap cannot be read every record counts as in use.

  ```json
  {"key": "demo.channels", "format": "demo", "layouts": ["a"], "offset": 98, "size": 1600,
   "kind": "decoded", "name": "Channels", "record": "demo.channel", "count": 100,
   "in_use": {"bitmap": "demo.bitmaps.used", "evidence": "E", "source": ["capture"]}}
  ```

- **`value_select`** (schema 0.1.16, an integer or `bits` field, not together with `enum`). The coding of the value is
  chosen by the stored integer of another field, the `selector`. `cases` lists, per selector value (`value`), an `enum`
  key of `enums.json`, an integer `offset`, or both (at least one; `name` is a label). A decode adds the case's offset to
  the stored value (0 without one) and then looks the sum up in the case's enum: the enum name when the enum has the
  value, otherwise the number, as for any enum field (a value in the enum's `raw_values` is declared). An encode
  runs the other way: a name becomes the code of the case's enum, a number is taken as it is, then the offset is
  subtracted and the result stored. A counted field decodes and encodes each element through the same case. The
  selector is a stored integer (an integer or `bits` type, no count, not secret) of the same record, or of a record
  that the format places exactly once in a region without a count in every layout that places the selected field's
  record; the selector may itself be selector-coded, but the chain must end (no cycle, a field is not its own selector).
  The loader refuses, naming the field: an unknown selector, a cycle, a selector that is not a stored integer or is
  placed more than once, a case with neither `enum` nor `offset`, an unknown case enum, two cases with the same value,
  a selected field that is not an integer or `bits` field or has `enum` too, and a dictionary below schema 0.1.16
  that uses the property.
  A selector value without a case is a decode error (the parse error carries the file offset of the selected field and
  its region and names the selector and its value) and an encode error. An encode also refuses a name that the case's
  enum lacks, a name for an offset-only case, and a value that leaves the stored range after the offset (the error names
  the field, the selector value and the offset). The encode takes the selector value that the same build writes from
  the document, so a document may change the selector and the selected field together. Byte accounting checks the
  stored value plus the offset against the enum of the selected case with the `field_enum` rule (an offset-only case has
  no enum check; a selector value without a case is a `field_enum` finding at the selected field). The generated
  document schema accepts the names of every case's enum and an integer that covers the stored range shifted by every
  case's offset. A pack that decodes or encodes whole files hands the selectors of another record to the codec once per
  file: `Codec::read_selectors` (from the bytes) before a decode and `Codec::doc_selectors` (from the document) before an
  encode, then `Codec::with_selectors`; a selector in the same record needs nothing.

  ```json
  {"key": "demo.zone.band", "record": "demo.zone", "offset": 0, "size": 1, "type": "u8", "kind": "decoded",
   "doc_key": "band", "evidence": "E", "source": ["capture"],
   "value_select": {"selector": "demo.header.region", "cases": [
     {"value": 0, "enum": "demo.band_low"},
     {"value": 1, "offset": 100},
     {"value": 2, "enum": "demo.band_high", "offset": 100}]}}
  ```

  With `demo.header.region` 0 the stored 1 is the name of 1 in `demo.band_low`; with 1 it is the number 101; with 2 it
  is the name of 101 in `demo.band_high` (the number 101 when that enum lacks it). The toyclone pack's `tc_zones`
  format is the working example.

**The two forms of a document.** A plain document shows the values of the authoritative sides and leaves out every
derived value (the first characters, and the links of a model that regenerates). A lossless document keeps what was read:
when a non-authoritative copy, a first-characters field or a link of a regenerating model differs from what a build
derives, the lossless document holds the stored bytes in the key `stored_derived` (a list of `{region, offset, hex}`,
offset from the start of the region), and an import writes them back after it derives the rest. So `parse -> build` and
`export(lossless) -> import -> build` stay byte-identical, and a plain import makes the copies agree and regenerates the
links. The plain document never carries `stored_derived`.

**In a pack.** The decoder skips a region with `copy_of`, reads the original through `authoritative_bytes`, takes the
`derived_fields` out of the entries and leaves out a region that is `only_derived`; the encoder writes the originals,
then calls `derive` (a build) and `apply_kept`. A parse puts `kept_values` into the lossless extras. The check rules
use `copy_differences` (the key of the non-authoritative region and the offset of its first differing byte) and
`link_differences` (the offset of each field whose stored value differs from the regenerated one; a model that does not
regenerate has none); a pack declares them in `check.json` with the code `structure` and the severity `warning`.

toyclone's `tc_linked` (`.tcl`, 82 bytes, made up) uses every declaration: `tc_linked.words_copy` is the authoritative
copy of `tc_linked.words` with byte order width 4, `tc_linked.block_head` is the prefix copy (4 bytes) of
`tc_linked.block`, `tc_linked.slots` are four records with an in-use flag, a ring, a self index and a label (slots
stored plus 1, non-live value 0), and `tc_linked.tags` hold the first two characters of each label. The model TC1A is
listed in `regenerate`; TC1B keeps its links as stored. The rules are `tc_linked_copy` and `tc_links`. The trailer holds a
secret pin so that the secrets document of the fixtures is not empty.

## 15. File-only attributes and references by name (schema 0.1.11)

Schema 0.1.11 adds two declarations. The Rust loader checks both and names the attribute or reference key; the codec
applies them (`rigpack_codec::attributes`, `rigpack_codec::names`), so a pack holds no offset, width or name rule.

- **`attributes`** (top level). A variable-length value per slot of a slot table, kept only in the file, in a table at
  the end of a container format. An entry has `key`, `format`, `region` (the variable-size region that is the last
  region of every layout it is placed in), `table` (a table with identity `slot`), `doc_key` (the document section),
  `column` (the entry key in the edit API), `count_type`, `slot_type` and `length_type` (integer type names),
  `encoding` (`ascii` or `utf8`) and `max_bytes`. The file holds the count, then per entry the slot, the byte length
  and the text. In the document the table is a section named by `doc_key`: a list of `{slot, value}` in the order the
  file stores them, in plain and lossless exports alike. A parse refuses an entry that runs past the end of the file, a
  slot outside the table, a slot listed twice and text that is not valid in the encoding; an import refuses a value
  longer than `max_bytes`, a duplicate or out-of-range slot and a value the encoding cannot hold, naming the attribute
  and the slot but never the text. The file grows and shrinks with the table; the data before it never changes.
  The edit API shows `column` as an extra string column of the table's entries (`channels_get`), accepts it in
  `channels_set` (an empty string or null removes the entry), carries it into a created entry and drops it on
  `channels_delete`. No function is added. A file-only marker in the column data may follow.
- **`name`** (on a `table`; schema 1.3.0, ADR 0048). How a person names an entry of the table, beside the `name_field` of a
  reference. `field` is the key of a text field of the table's record; `substitute` (optional) is the key of a text or
  number field of the same record that a shell shows, marked as a substitute, when the name is empty. The name is
  empty when its value is missing, or when its decoded text is empty or only whitespace. The loader refuses a `field` or
  `substitute` that (1) is unknown, belongs to another record or has no `doc_key`, (2) has the wrong type (`field` must be
  `ascii`, `utf8`, `utf16le` or `utf16be`; `substitute` may also be an integer, `bits` or BCD field), (3) is secret,
  (4) has a `count`, or (5) when both keys are the same. Each error names the table and the key, never a value. A
  reference whose `name_field` differs from the `name.field` of its target table is refused; an equal one is allowed. A
  dictionary that declares `name` needs `schema_version` 1.3.0 or later. The results of `channels_get` and
  `settings_get` then give `name_key` (the key of `field`, also for a member list of plain values) and
  `substitute_key` in each `references` entry. No export, import or build byte changes: `name` only describes how to show an
  entry, and a reference still exports as a bare integer unless it has a `name_field`. Example: toypacket's `tp.channels`
  (`name` with the frequency as substitute) and `tp.groups`.
- **`name_field`** (on a `reference`). The key of a text field of the target table's record that names an entry. Only a
  reference that holds one value may have it. An export writes the reference as `{index, name}`: `index` is the stored
  value, `name` the decoded text of the target (`null` for a `none` or `keep` value). An import accepts a bare integer,
  `{index}`, `{name}` or `{index, name}` and resolves it to the stored value before the format builds the file. An
  index decides whenever one is given, so a file whose targets share a name still round-trips byte-identically; a name
  alone matches by exact, case-sensitive equality and is refused as ambiguous when it matches more than one entry. An
  unknown, ambiguous or contradicting reference is refused with the record, the field and the element path
  (`members.2.group`), never the name text.

toyclone shows the first as `tc_notes` (`.tcn`: a header with its own magic, the image unchanged, then the notes table,
`tc.note`); toypacket shows the second as `tp_named` (`.tpn`: groups and members, `tp.member_group`). Both get their
fixtures from the generator only.

## 16. Field dependency rules (schema 0.1.12)

Schema 0.1.12 adds one top-level array, `dependencies`. A rule makes a field editable only while a condition on another
field of the same record holds, and lists side effects of a change of the field. The Rust loader checks every rule and
names the rule key and the field key (never a value); the codec evaluates the rules (`rigpack_codec::dependencies`), so
a pack holds no rule in code.

- **A rule** has `key`, `record` (a table entry's record or the settings record), `field` (the governed field), an
  optional `condition` and an optional list of `effects`. A `condition` names `field` (a field of the same record) and a
  comparison: `op` is `eq` or `ne` with `value`, or `in` or `not_in` with `values`. The values are the ones the field's
  document value has: enum names, booleans, numbers or text. The governed field is editable only while the condition
  holds on the record.
- **An effect** has `target` (a field of the same record) and either `set` (a value) or `reset: true` (the target's
  dictionary `default`). An optional `when` is a comparison on the new value of the governed field; without it the effect
  fires on every change.
- **Loader checks.** A field of another record, a file-only attribute key, an unknown field, a value that is not valid for
  the field (an unknown enum name, a wrong kind, outside the range), a derived (read-only) governed field or target, a
  `reset` of a field without a `default`, a duplicate rule key and any cycle in the graph of condition and effect edges
  (a rule on itself included) are refused.
- **Edit API.** `channels_set` and `settings_set` refuse a field whose value changes and whose condition does not hold on
  the resulting record: `applied` is false, there is no document and no bytes, and each refused field has one error finding
  with the code `field-not-editable`, the field's offset and region, and a message that names the field and the condition
  field and holds no value. A request may change the condition field and the dependent field together, and a locked
  field re-sent with its current value is not a change. A created entry is checked for the given fields that differ from
  their default. Rules do not apply to `channel_lists` or file-only columns, and `channels_delete` checks no condition of its own
  (see "A delete that clears a reference" below).
- **Side effects.** An applied edit applies every effect whose `when` holds in the same edit, before the one build of the
  file. Effects do not cascade, a target's own condition does not stop one, and a value that the same request sets for the
  target wins. The result lists them in `effects`, always present: `target`, `action` (`set` or `reset`), `old`, `new` and
  `cause` (the changed field); a target that would not change is not listed. A refused edit has an empty list.
- **A delete that clears a reference.** When `channels_delete` clears a reference (`on_delete` `clear` or `gap`: the
  referrer's value becomes its `none` value), the referrer's record fires the effects that its rules declare for that
  field, as a set would, with the cleared value as the new value of the field. A reference that is only renumbered or
  kept, or that falls back or drops, fires nothing. Each cleared referrer gets its own effects. Effects do not cascade: a
  field that an effect changes fires no more effects, and an effect never deletes or changes a reference. A companion that
  would not change is not listed. When a lock (a condition on the companion field) is not met on the record after the
  effects, the whole delete is refused with `field-not-editable`; nothing is deleted. The Rust result, the Python, wasm and
  JS delete results, the CLI `channels delete` result and the MCP `doc_channels_delete` result list the effects in
  `effects` (`target`, `action`, `old`, `new`, `cause`; an empty list for a refused delete or one that clears nothing).
  No new dictionary property is needed.
- **Field info.** Every field info (`channels_get` columns, `settings_get` settings) adds `editable`, `blocked_by` (the
  condition field when it is not editable, else null), `condition` and `effects` (the declared rule, null and an empty
  list without one). For a setting `editable` reflects the document; for a column it is false only for a read-only field,
  and `channels_get` lists the locked fields of each live entry in `locked` (`slot`, `key`, `blocked_by`).

toypacket declares four rules: the dwell of a channel is locked while its mode is AM, a change to AM sets the power and
resets the dwell, and the volume is locked unless the language is en (a change to en sets the volume). toyclone declares
two on its settings. The generator makes the api edit cases `dep_refused`, `dep_applied`, `dep_effects`,
`dep_setting_refused` and `dep_setting_effect` and the UI case `dependency_rules` from its own copy of the rules.

## 17. Keyed field masking (schema 0.1.13)

Schema 0.1.13 adds one top-level array, `masks`. A mask says that a field is stored XORed with a key stream that a seed
field of the same record keys. The Rust loader checks every mask and names the field keys (never a value); the codec
masks and unmasks (`rigpack_codec::mask`), so a pack holds no masking code of its own.

- **A mask** has `field` (the masked field), `seed` (the seed field of the same record; its size is the seed width) and
  `function`. Both fields cover whole bytes (no bit mask, not a record or a union) and do not overlap. The seed field has a
  `doc_key` and the type `bytes`.
- **The functions** work on the stored bytes of the field, byte by byte, with `i` the byte index from 0 and `w` the seed
  width. `xor_repeat` (1 to 8 byte seed): `key[i] = seed[i mod w]`. `xor_lcg32` (a 4 byte seed exactly): the state starts
  as the seed read as a little-endian `u32`; before each byte it becomes `(state * 1664525 + 1013904223) mod 2^32`, and
  `key[i] = state >> 24`. `masked[i] = plain[i] XOR key[i]`, so masking twice with one seed gives the input back. Both are
  made up; they are not secure.
- **Loader checks.** An unknown masked or seed field, a seed outside the masked field's record, a seed that overlaps the
  masked field, a field that is not whole bytes, a seed width the function does not take, a seed field without a
  `doc_key` or not of type `bytes`, a field masked twice, a seed used by two masks and a seed that is itself masked are
  refused.
- **Decode.** `Codec::decode_field` unmasks a masked field with the seed stored in the same record, so parse, export,
  check, dump and the edit API all see the plain value. A format calls `mask::take_seeds` after it decodes a record: the
  plain document leaves each seed out, the lossless document keeps it as lowercase hex at the seed field's document key
  (`lossless_extra`).
- **Encode.** `Codec::encode_fields` masks the field after the record is written. A format calls `mask::prepare_record`
  before it encodes: a stored seed (the lossless document) must be hex of exactly the seed width and is kept, so `parse ->
  build` and `export(lossless) -> import -> build` are byte-identical; a missing seed is drawn from the kit's seed source.
  A bad seed is a document error that names the seed field and shows neither the seed nor a value.
- **Fresh seed on every write.** An import of a document without a stored seed draws one seed per mask. An applied edit
  through the edit API (`channels_set`, `channels_delete`, `settings_set`, `Kit::edit`) drops the stored seeds first and
  returns a document without them. A refused edit changes nothing. The seed of a mask is no setting of `settings_get`.
- **The seed source.** `rigpack_codec::SeedSource` is the one interface: `fill(&self, &mut [u8]) -> Result<(), String>`. The
  [`Kit`] holds an optional source (`Kit::with_seed_source`, `Kit::with_default_seed_source`); import and edit signatures
  do not change, and `Format::import_with_seeds` hands the source to the format (its default ignores it). The codec does
  no I/O and ships `DeterministicSeeds` for tests and fixtures only: the same start value gives the same sequence and each
  draw differs. A kit without a source refuses a build that needs a fresh seed with an error that names the format and the
  masked field; it never falls back to a fixed value. Parse, export, check and `parse -> build` need no source. The shells
  give a kit without a source their platform's secure one: the CLI and the MCP server `getrandom`, the Python binding
  `os.urandom`, the WebAssembly binding Web Crypto `getRandomValues`.
- **Secrets.** A masked field that is `secret` stays under the secrets handling (R20): exports redact it and the secrets
  document holds the unmasked value.

toypacket shows it as `tp_masked` (`.tpk`): a callsign (`xor_lcg32`, 4-byte seed) and a secret passcode (`xor_repeat`,
2-byte seed) in the record `tp.masked_settings`. The generator writes `masked_a` and `masked_b` with fixed seeds; the
tests draw from `DeterministicSeeds`.

## 18. List edits and presentation data (schema 1.1.0, ADR 0043)

**Place rules of add, duplicate and move.** The edit API has `channels_add(list, values, at?)`, `channels_duplicate(list,
slot, at?)`, `channels_move(list, slot, to)` and `channels_set_many(list, items)`. Each goes through the one edit engine
(`Kit::edit`), so references are renumbered and derived values are recomputed, and each returns one result (one undo
step). What `at` and `to` mean depends on the identity of the table:

- **Slot list.** Without `at` an add takes the lowest free slot; with `at` it takes that slot, which must be free and
  below the table size. A full table is a refusal (`table-full`), not an error. A move goes to a free slot, and the old
  slot is no longer live.
- **Position list.** Without `at` an add goes to the end; with `at` (0 to the length) it is inserted there and every
  reference to a later entry is renumbered. A move shifts the entries between the two places; each reference follows or
  stays as its `on_move` says. A table with a `sort` rule takes no place: its rule gives it, `at` is a request error and
  so is a move.
- **Id list.** `at` is the id of the new entry (the entry that `slot` names in `channels_set`); without it the engine
  assigns the smallest unused id, also in a list sorted by its own id field, where the sorted place follows from that id.
  A requested id of an add or a duplicate must lie in the declared range of the id field. An id names an entry, not its
  order, so a move is a request error.
- **Id list with `id_key`.** The number is in the range and not in use, else the call is a request error that names the
  list, the number and the range (one text for a number in use, a negative place, a number outside the range and a
  value under the key that differs from `at` or `slot`). `channels_add` takes it from `at`, else from the value under the key, else the kit
  chooses the smallest free number that is no `none` value of a reference (none: `table-full`). `channels_duplicate`
  takes it from `at`, else the kit chooses. A `channels_set` that creates an entry takes it from `slot`. `Edit::Add` takes
  it from the entry under the key, and its `at` is a place in the list, never the number. A value under the key that is no
  integer, or that differs from `at` or `slot`, is a request error. A move is a request error, a delete keeps the other
  numbers, and an entry with a number outside the range is no used place. The returned document is the document of the
  returned file, so a derived label is in it. `slot` is the number and the capacity is the size of the range.
- **Inline sub-records.** An add also gives the doc_key fields of the inline sub-records of the record, at any depth, their defaults; a field without a default is a request error ("the entry needs a value"). A duplicate keeps the values of its source.
- **Own place of a list.** When the table path selects no place of the record, a remaining place is the own place of
  the table only when no other table names the record, also when several places have the same count (ADR 0059). A table
  without an own place has no capacity from the file; a declared `capacity` is its limit.
- **Request errors and refusals.** A place that is negative, out of range or in use, an unknown or read-only key and a
  missing value without a default are request errors. A reference to an entry that is not live is refused with
  `dangling-reference`, a field whose condition does not hold with `field-not-editable`.
- **Duplicate** copies every document value but the identity (the index, or the id of an id list); derived values are
  recomputed, references keep naming the source, and file-only columns are copied. **Move** carries the file-only
  columns of the entry.
- **Secrets.** Secrets are restored by path, so in a list whose record has a `secret` field a duplicate, a move and an
  add that shifts later entries are request errors that name the list and the field and hold no value.
- **Bulk set.** `channels_set_many` changes live entries only, names each slot once and is atomic: when the rules
  refuse any item the whole call is refused and `findings` holds the findings of every refused item. An invalid item
  makes the whole call a request error.

**Presentation data.** A field may declare `label`, `display_unit`, `display_format` (`divisor`, `decimals`), `group`
and `order`. They are for a UI only: a display value is the document value divided by `divisor`, shown with `decimals`
decimals in `display_unit`; groups are flat; `order` is a hint, because the columns and the settings keep the order of
the dictionary. `unit` stays the unit of the document value. They appear in the columns of `channels_get` and in the
settings of `settings_get` only when the field declares them (never as null), and no presentation property changes a
document value, a built byte, a check result or an edit result. File-only columns have none. A `fields.json` that uses
one of them declares `schema_version` 1.1.0 or higher; the loader refuses an older file and names the field, the
property and the needed version. toyclone and toypacket carry made-up sample values.

## The reference packs

`toyclone` is the synthetic pack for file formats and the block-clone protocol. K1 delivers its formats and check rules;
K2 part 1 adds its protocol and machines (section 8), K2 part 2 its gate rules and image policy (section 9), K2 part 4
its driver pack and fake radio (section 10). `toypacket` covers the table directory and a sealed container and, over
USB packets, programming mode, a transformed write and a maintenance identity (section 11). Between them they cover the rows of the capability matrix (`docs/CAPABILITIES.md`) that are marked `covered`; every row marked `planned` names its planned pack feature there.

### Generated values (schema 0.3.14, capability P33)

A protocol dictionary may declare one optional `generated` array (ADR 0032 approval (c)), checked once by the Rust loader of `rigpack-proto`. Every entry has a `key`, the `models` it applies to, an image `offset` and `size`, a `kind` (`random`, `clock`, `host_name`, `adapter_address`, `local_time`), an `encoding`, and the `entries` (ids of `write_set` entries) whose frames carry the value. The encodings are `raw` (random, adapter address: exactly `size` bytes), `text` (host name: the bytes of the name padded with the declared `pad` byte, never truncated), `u32_le`, `u32_be`, `u64_le`, `u64_be` (clock: unsigned UTC seconds) and `bcd_datetime` (local time: year, month, day, hour, minute, second as packed BCD, 6 bytes).

The loader refuses, naming the key: a key listed twice, an empty model list, size 0, a kind and encoding that do not go together, a size that does not match a fixed-width encoding, an entry id that is not a `write_set` entry (also one that is only a `read_allowlist` entry), two positions of one model that overlap, and a position that overlaps a mask or a rewritten range of the same model. A position that overlaps a volatile range of the layout is a pack error before any line opens.

`DriverPack::generated(identity)` returns the declarations of the identity's model; it is compiled in and empty by default. The driver takes one `Snapshot` of the sources per run (`DriverOptions::sources`), lays the encoded bytes into the image before driver rule 7, and the pack's image policy approves that image: the write machine adds nothing after it, so the policy of a pack must allow the declared positions. The read-back compares exactly against the approved image, and the written report lists every declaration in order with its key, kind, offset, size and count (the bytes whose generated value differs from the image before the overlay), never the value; the list is kept apart from `readback_tolerance`.

Real sources need no dependency: the random value is a nonce from std's randomly seeded hasher (wasm/JS: `crypto.getRandomValues`), the clock and the local time come from the system time (native: UTC; wasm/JS: `Date`, in the local zone). The caller supplies the host name (`--host-name`, `host_name`, `hostName`) and the adapter address (`--adapter-address`, `adapter_address`, `adapterAddress`, hex digits) as values only: they never select, add, move or remove a position. A live write without a value a declaration needs, or with one that does not fit, ends with `generated-source-missing` (exit 2) before any line opens. Dry runs, replays and tests use `Snapshot::fixed()`: the random value `0x0123456789abcdef`, the clock 1700000000, the host name `fixed-host` and the adapter address `02:00:5e:00:00:01`.

Transcripts (schema 0.1.2) and debug captures replace the bytes of the three host kinds in every sent and received frame with the placeholder byte `0x2a`; a transcript records each span (`key`, `kind`, `event`, `offset`, `size`) and a replay puts the fixed values back. Random and clock values stay in the clear. The search is by whole frame: a value that a frame boundary splits is not found.

toypacket declares, for its model `TP1B` only (made up, `[?]`): `tp_gen_random` (offset 104, 4 bytes), `tp_gen_clock` (108, `u32_le`), `tp_gen_local_time` (112, 6 bytes), `tp_gen_host_name` (128, 10 bytes, pad `0x20`) and `tp_gen_adapter` (162, 6 bytes). The driver scenarios `generated_write`, `generated_readback_wrong`, `generated_readback_before_overlay` and `generated_readback_outside` cover them.

### Fixed padded frames (schema 0.3.18, capability P38, ADR 0033 WP7)

`protocol.schema.json` 0.3.18 is an additive step of 0.3.17: every 0.3.x dictionary stays valid. It adds the framing
kind `fixed_padded`: a frame that always has `size` bytes, a valid-length field, padding and a trailing checksum.
Members: `key`, `kind`, `size`, `length_offset`, `length_width` (1, 2 or 4), `byte_order`, `adjust`, `pad_byte` (one
byte as two hex digits), `checksum` (`kind: sum8`, `start`, `coverage: padded | unpadded`), `evidence`, `source` and
`doc`. The valid length is the length field's value plus `adjust`: the bytes ahead of the padding, header included. The
padding of `pad_byte` runs from the valid length up to the checksum, which is the last byte. A `padded` checksum covers
the bytes from `start` up to the checksum byte; an `unpadded` one covers the bytes from `start` up to the valid length.

The Rust loader (`rigpack-proto`, module `fixed_padded`) refuses, with a `Spec` error that names the framing key: the
framing in a file below schema 0.3.18 (the message names 0.3.18); a length field that does not lie inside the frame
ahead of the checksum byte; a checksum `start` that is negative or lies after the end of the length field.

`rigpack-proto` builds and parses such frames (sans-IO). `FixedPadded::build` takes the valid bytes (the header with a
length field to fill, and the data), writes the valid length, pads with `pad_byte` and writes the sum8 of the declared
coverage; valid bytes that do not fit ahead of the checksum, or a length the field cannot hold, are refused with an
error that names the key. `FixedPadded::parse` checks the length field and accepts the frame when either coverage's
checksum verifies; it returns the valid bytes and the coverage that verified (the declared one when both do). The
padding content is not checked beyond the checksum. A frame that verifies under neither coverage is
`ProtoError::Checksum`, a valid length that does not fit is `ProtoError::Framing`; both carry the framing key and, from
the stream framer `FixedPaddedFramer`, the stream offset of the frame's first byte, and the buffer is empty after
them. A machine step with this framing ends its run with the reason `checksum` on the first and keeps the existing
reason for the second. The largest answer for the timing rules is `size`. Both variants are frames of the declared size
on the wire; they differ only in what the checksum covers. A shorter unpadded form on the wire is not built. The padded
request form, which the gate admits, is the second part of P38 (schema 0.3.22, the next section).

toypacket declares one made-up fixed padded framing (`[?]`): `packet_answer_fixed_padded` (80 bytes, the length field
of the packet envelope with `adjust` 3, pad byte `5a`, a `padded` sum8), the step `read_block_fixed` and the sequence
`tp_read_fixed` (enter, ident, the fixed block read, leave). Its requests are the block reads that the existing read
entry admits. `read_fixed()` checks each answer through the rigpack-proto parse and accepts either variant; the fake
radio answers in the fixed framing with `with_fixed_answers` (per block: padded, unpadded or neither). The recorded
sequences `read_fixed` (answers in both variants) and `error_fixed_checksum` are made by `tools/make_fixtures.py`, which
reads the framing constants from the dictionary of the pack.

### Padded requests in the gate (schema 0.3.22, capability P38, ADR 0033 WP13, approval (a))

`protocol.schema.json` 0.3.22 is an additive step of 0.3.21: every 0.3.x dictionary stays valid. It adds one optional
string member to a gate entry, `request_framing`: the key of a `fixed_padded` entry of the pack's `framings`. An allow
entry (a `read_allowlist` or a `write_set` entry) that names it admits only the padded form of a request. It matches a
frame only when all of these hold: the frame has exactly the framing's `size`; the length field gives a valid length
inside the frame; every byte from the valid length up to the checksum is the `pad_byte`; the last byte is the sum8 of the
declared `coverage` (the other coverage is refused, unlike the lenient check of an answer). The entry's `match`, `opt_in`,
`targets`, session bounds and `refinement` then decide on the valid bytes exactly as they decide an unpadded frame; any
mismatch means the entry does not match. Such an entry never admits the unpadded valid bytes, an entry without
`request_framing` sees the whole frame as before, and the frame that reaches the transport is the whole padded frame.
Deny entries are checked against the whole frame and against the valid bytes of every frame that passes the check of a
framing that an allow entry names, so padding can neither carry nor hide a command. A pack none of whose entries names a
`request_framing` decides every frame as before.

The Rust loader refuses, naming the entry id: `request_framing` in a file whose `schema_version` is below 0.3.22; a key
that names no declared framing; a framing that is not of kind `fixed_padded`; and `request_framing` on a deny entry. The
Python twin `tools/protocol_gate.py` refuses the same rule sets with the same messages and decides the same way.
Nothing at run time takes a framing, a pad byte or a `request_framing`: the member is read only from the compiled-in
protocol.

toyclone declares made-up data (`[?]`): the framing `tc_padded_request` (32 bytes, pad byte `a5`, a `padded` sum8), the
layouts `tc_pad_cmd` and `tc_pad_data`, the entries `rd_padded` and `wr_padded` (the write one with the `image_length`
bound) and the deny entry `dn_padded_tail`. The padded cases are appended to the gate corpus after every other case.
toypacket declares the framing `packet_request_fixed_padded` (80 bytes; the valid bytes are a whole packet including its
own checksum), the entry `wr_block_padded` (the match and the targets of `wr_block` plus `request_framing`) and the
sequence `tp_write_padded`. The pack's own `DriverPack` selects `write_padded` for the model `TP1A` with the made-up
firmware `PD-1.0`; every other identity keeps `write_image`, and no schema construct declares which identity writes
padded. Only the stream blocks go out padded. The fake radio of that firmware (`with_padded_writes`) takes a stream block
only in a frame that passes the strict check (`FixedPadded::strict_valid`) and refuses an unpadded one. The recorded
session is `conformance/toypacket/padded_write/`.

### Restore declarations (schema 0.3.17, capability P31)

A protocol dictionary may declare one optional `restore` array (ADR 0032), checked once by the Rust loader of `rigpack-proto`. Every entry has a `key`, the `models` it applies to (a model is listed in one entry only and is a model of the pack), the ordered `items` (keys of `items` with a set command, each once, at least one) of the live-set step, a `restart` object with `limit_ms` and `poll_ms` (`0 < poll_ms < limit_ms`), and `doc`, `evidence` and `source`. A link item of the model's live-set options must be the last item. `DriverPack::restore(identity)` returns the declaration of the identity's model; it is compiled in, and none by default (the model has no restore run). The caller supplies the values; the pack declares only the order and the restart bounds.

The restore run works over stream and packet radios. toypacket declares one made-up entry (`[?]`) for the model `TP1A` only, with any firmware: the items `tone`, then `gain`, and the restart bounds `limit_ms` 3000 and `poll_ms` 250. `tools/make_fixtures_toypacket.py` generates its scenarios into `conformance/toypacket/restore/` (one folder per scenario, one transcript per device the driver opens; a transcript that starts with a disconnect is a device open that fails) and the images they restore into `conformance/toypacket/restore/inputs/`.

`DriverPack::backup_state(file)` is the backup-file hook (F25): for a file of the pack's container format it returns the embedded image and whether the state marker is radio-read; it is none for a file without a marker (a raw image). The restore run accepts a file as a backup only when the state is radio-read or the file has no marker. The plain write does not look at the marker.

## Model access (schema 0.3.24, capability P43)

The driver refuses a write by the verification status of a model (SAFETY.md, invariant 6). The status comes from the
`models` list of `version.json`: a model listed with `verified: true` is verified, one listed without it is
unverified, and a model code that the pack identifies but does not list is unknown. A pack does not declare the status a
second time.

A pack's `protocol.json` may declare per model whether the image read and the write are allowed, with the optional
top-level `model_access` array (needs `schema_version` 0.3.24 or above):

```json
"model_access": [
  {"model": "XX1A", "read": true, "write": false, "doc": "read only until the write is proven"}
]
```

A model without an entry is allowed on both paths. The loader refuses an entry whose model is not a model of the pack, a
model listed twice, and an entry that allows the write but not the read (a write needs its backup read). Every
`DriverPack` implements the required method `model_access(model)`, which returns the status and the two allowances; a
pack builds it from `Spec::model_status` and `Protocol::model_access()`, so a pack cannot treat its models as verified
by default. The two allowances must be those of the dictionary for the model: the driver refuses a write, a restore or a
live set with a `pack` error that names `model_access` when the hook allows more or less (R10.16). A model that is
unverified is written only with the operator's explicit flag for that write; an unknown model and a model whose
allowance is false are refused with or without it.

The driver also compares the status that the hook returns with the status of the version dictionary for the same model
(order verified, unverified, unknown), and refuses a hook whose status is better with a `pack` error that names
`model_access`, before any line opens, any backup or any frame; an equal or worse status passes. It takes the
dictionary's status from the required method `DriverPack::spec()`.

**Breaking change of the pack interface (ADR 0056):** `DriverPack` has the required method `spec() -> &'static Spec`,
with no default. The one step a product takes: implement `spec()` and return the pack's embedded `Spec`, the one its
codec uses (for example `fn spec() -> &'static Spec { my_pack_spec() }`). No caller, file or environment variable
supplies the spec at run time.

### Radio-owned parts (schema 0.3.26, P44)

A pack's `protocol.json` may declare the parts of an image that the radio owns, with the optional top-level
`radio_owned` object (needs `schema_version` 0.3.26 or above):

```json
"radio_owned": {
  "sets": [
    {"id": "marked",
     "markers": [{"source": "radio", "field": "xx.header.build", "value": "3905"}],
     "ranges": [{"id": "reserved", "start": 1698, "length": 8}],
     "merges": [{"id": "first_channel", "start": 98, "length": 2, "mask": "ff0f"}]}
  ],
  "write_kinds": [
    {"kind": "clone", "ranges": [{"id": "spare", "start": 1706, "length": 16}], "merges": []}
  ]
}
```

A write takes the first set whose markers all hold; a marker reads the raw bytes of a spec field from the image
(`"source": "image"`) or from the radio's backup (`"source": "radio"`). A whole range takes the backup's bytes; a merge
takes only the bits of `mask` (hex, exactly `length` bytes). A set without markers is the default and must be the last
set; without a match nothing is laid in from the sets. The entry of the write kind `clone` adds its parts when the
operator names the kind for that run. The loader refuses the dictionary, and names the set, part, marker or kind, when the
schema version is below 0.3.26, a part has length 0 or leaves the image of the block plan, two parts of one set or of one
kind entry overlap, a mask has not exactly the merge's length or is all zero, a marker names an undeclared field, a field
whose record is not placed by exactly one region of the spec, or a value that is not the field's size, a write kind is
unknown or declared twice, an id is used twice, or a set without markers is not the last. A `DriverPack` returns the
declaration from `radio_owned()` (default: empty). A pack that declares `radio_owned` must implement `radio_owned()` with
the same declaration (for example `protocol().radio_owned().clone()`); otherwise the write driver refuses every write,
restore and live set with a `pack` error that names `radio_owned` (R10.16). The markers of the hook must be resolved
against the pack's spec: only `RadioOwned::resolve(spec)` gives a marker its position, and the driver refuses a hook
that returns an unresolved marker (R10.18). The same holds for every other hook that returns the declaration of a
protocol section (`minimum_firmware`, `readback`, `generated`, `request_write`, `operator_slots`, `live_set_options`,
`variants`, `compat`, `restore` and the allowances of `model_access`): it must return what the dictionary declares for
the identity, usually `protocol().<section>()...` as in the synthetic packs (R10.16). The check does not run for reads,
identify, live get, subscriptions or a direct `run_session`, and it cannot tell against which spec a hook was resolved
(R10.18, R10.20, R10.21, `docs/SAFETY.md`). The merge only moves bytes toward the radio's backup; the unchanged image
policy still decides what a write may change.

### Model compatibility (schema 0.3.25, P45)

A pack's `protocol.json` may declare which model differences a write accepts, with the optional top-level
`model_compatibility` object (needs `schema_version` 0.3.25 or above):

```json
"model_compatibility": {
  "positions": [{"offset": 4, "size": 4}],
  "pairs": [
    {"image": "XX1E", "radio": "XX1A", "outcome": "write_as_is"},
    {"image": "XX1F", "radio": "XX1A", "outcome": "convert", "conversion": "image_scaled", "params": {"offset_scale": 1}}
  ]
}
```

`positions` are the fixed places of the model string in an image. A pair is directed: `image` is the model of the file,
`radio` the model the radio reports, and `(A, B)` does not allow `(B, A)`. The outcome of a `write_as_is` pair is that
the image is written as it is, with the bytes at the positions taken from the radio's backup, so the radio keeps its
model string; no writable or preserved range of the image policy is widened. The outcome of a `convert` pair is the
result of exactly the named rule of the pack's `conversion.json`, with the fixed integer `params`, over the radio's
backup as template. Every pair that is not declared stays a `model-mismatch`. The loader refuses the dictionary, and
names the pair or the position, when the schema version is below 0.3.25, pairs are declared without a position, a
position has size 0 or overlaps another, a pair names a model that the version dictionary does not list or names one
model twice, a pair is listed twice or is also a declared variant pair, a `write_as_is` pair carries a `conversion` or
`params`, or a `convert` pair names a rule that the pack does not declare, whose source format is not its target format,
whose `params` miss a declared parameter, name an undeclared one or give a value outside its range. A `DriverPack`
returns the set from `compat()` (default: empty) and runs a convert pair through `convert_image(rule, params, image,
template)` (default: a refusal). The driver compares the texts at the positions (trailing NUL and space bytes trimmed)
with each image's identity model first (`model-string-mismatch`), and a conversion that fails or whose result is not
the radio's identity and model string ends with `model-conversion-failed`. The set is compile-time pack data: nothing at
run time adds a pair, and the live set keeps its strict model equality.

### Bluetooth: `ble` and `events` (schema 0.3.28, capabilities P53 to P56, ADR 0037)

Schema 0.3.28 is an additive patch step for the Bluetooth transport family. Every 0.3.x dictionary stays valid and
behaves as before; a dictionary below 0.3.28 that uses `ble` or `events` is refused, saying the section needs 0.3.28 or
above. A dictionary may declare
`ble` without `transport` or `usb`.

`ble` is an optional object: `service`, `write_characteristic` and `reply_characteristic` (UUID text, the two
characteristics differ), `write_kind` (`with_response` or `without_response`), `reply_kind` (`notify` or `indicate`) and
`min_mtu` (23 to 517). One written value or one notification is one packet; a frame goes out in slices of the negotiated
MTU minus 3 bytes and the pack's framer puts replies back together. RFCOMM needs no declaration: it is a serial port with a
length-prefixed framing.

`events` is an optional list of unsolicited frames: `id`, `framing` (a framing of the protocol), `offset`, `bytes` (hex, at
least one byte) and `doc`. A complete frame of that framing whose bytes at the offset match is set aside with its id and
arrival time. It is never an answer or a stray and never moves a deadline; the caller takes the events with
`Machine::take_events`. The loader refuses an unknown framing or a repeated id and names the entry id.
The driver collects them for identify, read, write and restore: their reports and errors list them in `events`.

An event may declare a `body` (schema 0.3.32). A pack hands out its resolved event definitions through
`DriverPack::event_defs()`; the default is an empty list, so a pack that does not override it decodes nothing, and
toypacket returns the events of its loaded protocol. The report layer decodes the body of an event from these
definitions (`rigpack_proto::decode_body`) and adds a `decoded` list to its entry (machine results schema 0.1.24,
P61); the text output appends `; decoded: key=value, ...`. It is information only: nothing in the driver or the gate
reads it, and a CLI or wasm radio entry takes its definitions from its pack type, never from a caller.

Toypacket declares a made-up `ble` (made-up UUIDs, `min_mtu` 23) and two events (`link_alert`, `level_note`) in its
length-prefixed framing. The scenarios are `conformance/toypacket/ble/record_1_0` and `conformance/toypacket/ble/files_export_0`
(`01-gatt.json` as a packet transcript, `01-stream.json` for RFCOMM).

The driver runs a pack with `ble` over a GATT opener (`GattOpener`) that the product or the shell supplies:
`Driver::identify_gatt`, `Driver::read_gatt` and `Driver::write_gatt`. They take no Bluetooth setting: the driver wraps
each backend in a `GattTransport` for the pack's declared `ble`. Every receive takes at most 514 bytes
(`GATT_MAX_RECEIVE`), whatever the pack's USB `in_buffer_size`. A pack without `ble` is refused with `pack` before
anything is opened. The scenarios are in `conformance/toypacket/ble_driver/<scenario>/<NN>-<session>.json`: packet
transcripts for the fake GATT peer (`GattPeerOpener`) with every message cut into slices of at most 20 bytes (MTU 23).
They are identify, read, success, reconnect then read back, firmware mismatch, maintenance identity, disconnect during
write and read-back mismatch.

A pack that declares `ble` and no `usb` (and no serial `transport`) is a Bluetooth-only radio. The wasm and JS bindings
list it as a packet link with `ble` alone and run it over the GATT step cores of the driver. The synthetic example is the
variant `toypacketble` of the toypacket crate (`TpBleGate`, `TOYPACKET_BLE`), registered only in the wasm test product.
`packs/toypacket/build.rs` derives it from toypacket's spec files, so there is no second copy of them: its gate protocol
is toypacket's without `usb`; the format names are renamed (`tpble_*`); the pack's spec also leaves out the port rules,
because the radio owns no serial port. Its formats match no file, so a file of this radio detects as a toypacket file.
Its behaviour is that of `TpGate`.

The link a CLI radio entry names is the pack's serial `transport`, else its `usb`, else its `ble`. The CLI has no
Bluetooth transport: it refuses a Bluetooth link before it opens anything. `link_settings` stays `unsupported` for a pack
without `transport`, and for a pack with `ble` the message names the Bluetooth link.

### Operator values (schema 0.3.27, capability P52, ADR 0033 WP20)

`operator_values` is an optional top-level list of slots for values that the operator supplies for one write. A slot has a
`key`, `models` (and an optional `firmware` list), the `step` that sends the frame, the `rule` (the id of a `write_set`
entry that already admits the frame), its match `layout`, the target `field` (a name, or `layout.name` when the name is not
unique along the payload layouts), the `type` (`uint` only), the inclusive range `min` and `max`, `required`, a `default`
(needed when `required` is false), and `doc`, `evidence` and `source`.

The loader refuses, naming the slot key and the reason: a key listed twice; a document below schema 0.3.27; a `step` that is
not a step; a `rule` that is not a `write_set` entry; a `layout` that is not the rule's match layout; a `field` missing from
the layout and its payload layouts; a field that the rule pins with `equals` or bounds with an `address_range`; a `type`
other than `uint`; `min` above `max`; a range that does not fit the field width or lies outside a range the rule puts on the
field; a model that is not a target of the rule; an optional slot without a default, or a default outside the range; and a
checksum kind in the layout chain that cannot be recomputed. A slot never widens its rule: the gate sees the filled frame
and decides as before.

A pack implements `DriverPack::operator_slots(identity)` (`protocol().operator_values().for_identity(identity)`) and
`DriverPack::write_machine_with(identity, image, values)`, which builds the write machine that fills the checked values with
`OperatorSlot::fill`. The default of both leaves a pack without slots unchanged. Toypacket declares one made-up slot,
`tp_unit_id` (1 to 9999, required) for the model TP1A with the made-up firmware ID-1.0: the sequence `tp_write_stamped` ends
with the step `write_stamp`, which sends the stamp frame admitted by the rule `wr_stamp`. Its fake radio records the unit
number it received (`FakeRadio::stamp`). The scenarios are `conformance/toypacket/driver/operator_value_write`,
`operator_value_missing` and `operator_value_out_of_range`.

### Secret slot and unlock declaration (schema 0.3.31, capability P57, ADR 0040 WP-A1)

Two optional, additive declarations. A document below 0.3.31 that uses either is refused, and the message names the
section or the slot and `0.3.31`. Every existing dictionary validates unchanged. This is a declaration and its loader
checks only: gate admission of the unlock frames, the driver steps, the redaction of the secret and the shell option come
in later packages. The kit holds no secret value.

- **An operator value of the type `secret`** has `key`, `models`, optional `firmware`, `step`, `layout`, `field`, `type`
  `"secret"`, `min` and `max` (the inclusive length of the secret in encoded bytes, `min` at least 1), `required`, a
  required `encoding` (`ascii` or `utf-8`), an optional `pad` (0 to 255, the byte that fills the rest of the field),
  `doc`, `evidence` and `source`. It has no `rule` and no `default`, because a default stored in a pack would be a stored
  secret. A `uint` slot keeps its shape: `rule` is required, `encoding` and `pad` are not allowed.
- **`unlock`** is an optional top-level list. An entry has `key`, `models`, optional `firmware`, `paths` (`read`,
  `write` or both), `secret` (the key of a secret slot), `unlock` (`step` and `layout` that carry the secret), an
  optional `relock` (`step` and `layout` of the leave step that locks the radio again), `doc`, `evidence` and `source`.

The loader refuses, naming the slot key or the entry key and the reason:

- a secret slot whose key is listed twice among all operator values, whose `step` is not a step, whose `layout` is not
  a binary frame layout, whose `field` is not a field of the layout or of its payload layouts, with `min` above `max`,
  with `max` above the field's width in bytes, with a checksum along the chain that cannot be recomputed (only `sum8`
  can), or that no unlock entry names, or that two entries name;
- an unlock entry whose key is listed twice, whose `secret` is not a declared secret slot (a `uint` slot is refused),
  whose unlock or relock step is not a step or whose layout is not a frame layout, whose relock step is the unlock
  step, whose `unlock` step and layout differ from the slot's, whose model is not a model of the slot, whose firmware is
  outside the slot's firmware list (an entry without firmware under a slot with a list is refused too), or that
  shares a model and a path with another entry whose firmware scope overlaps;
- a `read_allowlist` or `write_set` entry whose match layout is an unlock or relock layout of any entry, naming the rule
  id and the entry key. A `deny` entry on such a layout is allowed. The gate is unchanged: with no rule that admits
  them, it refuses an unlock or relock frame by default.

Secret slots are not part of the `uint` slots that write and restore fill: a secret key given as an ordinary operator
value is refused as unknown, and the refusal never repeats the value. `Protocol::unlock()` lists the entries and gives
the entry for an identity and a path, without any secret value. The field of a secret slot is a plain field of 1, 2 or 4
bytes (a field with a bit range is refused for an operator value).

### Event body layout and subscriptions (schema 0.3.32, capability P58, ADR 0040 WP-E1)

Two optional, additive declarations. A document below 0.3.32 that uses either is refused, and the message names the
event id (or the section `subscriptions`) and `0.3.32`. Every existing dictionary validates unchanged. They are
information only: no machine, driver, report or binding reads them in this version, and decoding a body into report
values comes in a later package.

- **`body`** is an optional member of an `events` entry: `record` (a record of the field dictionary), `offset` (a byte
  position in the frame, at least 0, where the record starts) and `bit_order` (`lsb0` or `msb0`), all three required and
  nothing else. The masks of the fields stay physical (as in the byte), so the bit order never changes a decoded value.
  It only numbers the **status bits** of the bits and flag fields, counted from the start of the body: with `lsb0` the
  bit with value 2^k of the byte at record offset `o` is number `8*o+k`, with `msb0` it is `8*o+(7-k)`. A bits field
  lists its numbers in ascending order. The offset is not checked against a frame length, which is not known when the
  pack loads.
- **`subscriptions`** is an optional top-level list (not empty when present). An entry has `event` (the id of a declared
  event), `subscribe` and `cancel` (each exactly a non-empty `step` and `layout`), an optional `doc`, `evidence` and
  `source`.

When the protocol is loaded with the pack's field dictionary, the loader refuses a body, naming the event id, whose
record is not a record of the pack or is a variable record, whose record has no bits or flag field, or whose bits or
flag field has no mask or a zero mask or whose flag field has a mask of more than one bit (the message names the field
key too). `Protocol::events()` then gives each body with the record, the offset, the bit order and, per bits or flag
field in field order, the key, the type and the status bit numbers; an event without a body has none.

The loader refuses a `subscriptions` entry, naming the event id and the reason, whose event is not a declared event, that
is a second entry for an event, whose subscribe or cancel step is not a step or whose layout is not a frame layout,
whose subscribe and cancel layouts are equal, or whose layout is also an unlock or re-lock layout. It refuses a
`write_set` entry whose match layout is a subscribe or cancel layout, naming the rule id and the event id. A `deny` entry
on such a layout is allowed.

A `read_allowlist` entry on a subscribe or cancel layout (capability P59, ADR 0040 WP-E2) loads only behind the
**subscription opt-in**, with no schema change: every such entry names the same opt-in, that opt-in is declared with
`paths` exactly `["read"]`, and no other `read_allowlist` entry and no `vendor_control` entry names it. Every subscribe
layout and every cancel layout has at least one such entry. The loader refuses the load, naming the rule id and the
event or the opt-in, when an entry has no opt-in, names an opt-in that also reaches the write path, names an opt-in that
guards another entry or another opt-in than the other entries, or when a layout has no entry. Without the opt-in the
gate refuses these frames. Only the sessions of a read run turn the opt-in on; the write path never admits the frames.
`Protocol::subscriptions()` lists the entries
and its `opt_in()` the subscription opt-in; both are empty without the section.

### Credential frames (schema 0.3.33, capability P60, ADR 0040 WP-A2)

The optional top-level **`credential_allowlist`** is the gate's third frame class next to `read_allowlist` and `write_set`.
A document below 0.3.33 that has it is refused, and the message names `credential_allowlist` and `0.3.33`. An entry has
`id`, `unlock` (the key of a declared unlock entry), `frame` (`unlock` or `relock`), a structured `match`, `evidence`,
`source` and an optional `doc`. It has no opt-in, targets, request framing or refinement. The loader refuses, naming the
entry id: an `unlock` key that names no unlock entry; a `relock` frame of an entry without a re-lock; a match that is
not structured or whose layout is not that entry's unlock (or re-lock) layout; a `where` predicate on the secret slot's
field; and an id that another gate section already uses. A `read_allowlist` or `write_set` entry on an unlock or re-lock
layout stays refused.

- A credential entry admits a frame only in a gate that the driver built after the caller supplied a secret for the run,
  only on a path of its unlock entry, and only for a frame that matches its layout, framing and checksum. Without the
  secret, every credential frame gets the default refusal (not admitted on the path). A deny entry still wins unless it
  lists the credential entry in `except`.
- The pack supplies the unlock frame **without the secret** ([`DriverPack::unlock_frame`]), the re-lock frame
  ([`DriverPack::relock_frame`]) and the checks of their answers ([`DriverPack::accepts_unlock_answer`],
  [`DriverPack::accepts_relock_answer`]). All four default to nothing. The kit fills the secret into the declared field
  with the declared encoding and pad and recomputes the declared checksum ([`UnlockEntry::fill_secret`]); pack code never
  receives the secret.
- The secret is a kit value ([`SecretValue`]): a fixed Debug placeholder, no Display, no serialisation. A frame that sets
  or changes a radio's secret matches no rule of any pack: toypacket declares a made-up layout for it (`tp_setsecret`) and
  no entry names it.
- In a read session that also subscribes (capability P59) the order is unlock, subscribe, data, cancel, re-lock, leave:
  the unlock comes before every subscribe frame, every cancel frame before the re-lock, and the re-lock before the leave
  frame; none of these frames is repeated or resent after a reconnect.

Toypacket declares the made-up locked radio (model TP1A, firmware LK-1.0, phrase of two to four ASCII characters padded
with spaces) and its two credential entries; no earlier image or scenario carries that firmware.
