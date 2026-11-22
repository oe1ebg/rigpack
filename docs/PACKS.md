# Writing a pack

A pack is a Rust crate that adds one radio family to a product. It holds the radio's spec (JSON dictionaries) and the
code that data cannot express. A product links its packs at compile time from a static list (ADR 0003). No function of
the kit takes a spec, a pack or an allowlist at run time (SPEC R7).

The reference pack is `packs/toyclone` (crate `rigpack-pack-toyclone`). Its radio, the "TC-1", is made up. Every
layout, value and name in it is invented, and it describes no real radio. This page uses it as the example.

## What a pack supplies

- An id and a display name.
- Its spec, embedded with `embed_spec!`: field dictionary, regions, enums, undecoded ranges, check rules, normalisation
  rules, model list. K2 adds protocol data (frames, commands, `read_allowlist`, `write_set`, `deny`, opt-ins).
- One `Format` per file format: content detection, parse, build and import.
- Extra field types, when a value needs code (`FieldType`).
- Check rules with their own finding codes (`CheckRule`).
- Later (K2): protocol machines, gate matchers, writable image ranges.

## Rules for packs

- A pack never loads a spec at run time.
- Every spec statement has an evidence mark and a generic source (`spec/README.md`).
- A pack passes the unit tier and the integration tier (SPEC R22). The integration tier replays the shared fixtures in
  `conformance/<pack>/`.
- Real-radio facts live in the product's repository, not in rigpack.
- The pack crate and the codec do no I/O and use no `unsafe`.

## The traits (ADR 0008)

All traits are in `rigpack_codec`.

| Trait | What the pack implements | toyclone |
| --- | --- | --- |
| `Pack` | `id`, `display_name`, `spec`, `formats`; optional `field_types`, `check_rules` | `ToyClone`, the static `TOYCLONE` |
| `Format` | `key`, `detect`, `parse`, `build`; optional `import`, `identify_loose`, `regions`, `views` | `TcImage`, `TcContainer` |
| `FieldType` | `name`, `decode`, `encode` for one element of a field | `TcDigits` (`tc_digits`) |
| `CheckRule` | `key`, `code`, `run(&Ctx)`; optional `formats`, `input` | `TcAccounting`, `TcCopy`, `TcChecksum`, `TcBitmap` |

A product builds a `Kit` from a static list: `static KIT: Kit = Kit::new(&[&TOYCLONE]);`. `Kit::validate()` checks that
pack ids are unique, that every field type of every spec is built in or registered, that every format of the spec has
a `Format` (and the other way round) and that every check rule uses a code that is defined. Call it in a test of the
product. `Kit::detect`, `parse`, `build`, `import`, `check`, `diff` and `views` then work over all packs.

## Layout of a pack crate

```
packs/toyclone/
  Cargo.toml            depends on rigpack-spec and rigpack-codec; feature `integration`
  spec/                 the dictionaries, JSON, validated against spec/schema/
    fields.json           formats, layouts, regions, records, fields
    enums.json            enums
    undecoded.json        byte ranges that no field decodes, with the values seen
    check.json            finding codes and the rule table
    normalisation.json    rules for values a vendor program cannot represent
    version.json          spec version, radios, model list with a `verified` flag
  src/lib.rs            the Spec in a OnceLock, the Pack, the static lists
  src/formats.rs        the Format implementations
  src/image.rs          decode and encode of the regions of a part of a file
  src/digits.rs         the pack field type
  src/rules.rs          the check rules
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
- **Records and fields.** A field has an offset, a size, a type and a `doc_key`, the dotted path in the document.
  Built-in types: integers of 8 to 64 bits in both byte orders, `bits`, `flag`, `bytes`, `bitmap` (`lsb0` or `msb0`),
  `bcd_le`, `bcd_be`, `ascii`, `utf8`, `utf16le`, `utf16be`, `record`, `union`. Options: `mask`, `scale`, `bias`, `enum`,
  `range`, `padding`, `char_map`, `count`, `count_from`, `empty_text`, `secret`, `unit`.
  A record can contain another record: the layout-b channel record is the layout-a record plus new fields.
- **Enums** map a stored number to a name. A code that is neither listed nor in `raw_values` is a `value` finding.
- **Undecoded ranges** list what no field decodes, with `values_seen`. Bytes in such a range are kept as `unknown_hex`
  in a lossless export (F12).
- **Models** (`version.json`): each model code has `verified: true` or `false`. Detection reports `verified`,
  `unverified` or `unknown` (F22).
- **Check rules** (`check.json`): each rule has a key, a code and a severity, so a severity change needs no code change.
- **Normalisation rules**: `writer_step` is a `nearest_value` rule (F16). The generic kinds are in
  `rigpack_codec::normalise`.

Every dictionary object has an evidence mark (`C` confirmed, `E` empirical, `?` guess) and a generic source. Marks on
synthetic packs are placeholders.

Keep the dictionaries valid with `uv run --group dev tools/spec_check.py` (`just spec`). It validates every
`packs/*/spec/` file against `spec/schema/`, checks `schema_version` against `spec/schema/versions.json`, fails when a
schema changed without a version bump, and checks keys, references, tiling and field types.

## 3. A format

A `Format` reads and writes whole files. The codec does the work per record; the format says which record goes to
which section of the document.

- `detect(&[u8]) -> Option<Detected>` works by content only. toyclone tests the magic (`TCIM` or `TOYC`), reads the
  model code, takes the layout from the model list and requires the exact file size. It records the model with
  `Detected::with_model(spec, code, offset)`, which sets the status from `version.json`. A model code that the pack
  does not list is placed by the file size and gets the status `unknown`.
- `identify_loose` is a weaker test (the magic only). `Kit::check` uses it so that a truncated or padded file still gets
  its findings.
- `parse` returns a `Parsed` with a `Decoded`: the plain document (secrets redacted), the keys that only a lossless
  export adds (`unknown_hex`, residual bits), the `info` facts and the secret values.
- `build` makes the bytes again from the parsed file. toyclone exports the lossless document, puts the secrets back and
  encodes it, so `parse -> build` is byte-identical, stale slots included (F11). Data stored twice is written from the
  original (`apply_copies`). The container checksum is recomputed.
- `import` builds a file from a document. A plain document is accepted: what it lacks (residual bits, unknown ranges)
  becomes zero. A document with redacted secrets needs a secrets source (see below).
- `views` (optional) names the byte views of a file for `dump` and `diff`. toyclone returns the container and the image
  inside it.

`image.rs` shows the pattern: `decode_part` walks the regions of a format and layout, decodes records with
`Codec::decode_record`, collects `unknown_hex` entries with `segment` and `unknown_entry_for`, and `encode_part` does
the reverse with `Codec::encode_record` and `apply_residual`. A container reuses it for the image at an offset.

## 4. A field type

A value that data cannot describe gets a `FieldType`. `tc_digits` is a packed digit string: 4 bits per digit, `*` is
0xA, `#` is 0xB, and the nibble 0xF ends the string (F9). The codec gives `decode` and `encode` the bytes of one
element. A problem is reported with `Error::field_type(..)`; the codec adds the offset and the region. Register the
type in `Pack::field_types()`. `Kit::validate` fails on a type that nobody registers, and so does `tools/spec_check.py`
(it finds `fn name(&self) -> &'static str { "..." }` in the pack's sources).

## 5. Check rules

`Kit::check` runs the pack's rules in order, then a generic round-trip rule. A fatal finding ends the check. A pack
usually lists:

- `rigpack_codec::check::accounting`, the generic byte accounting: size and tiling (`structure`), non-zero bytes in a
  `zero` region (`unknown-bytes`), unseen content in a listed unknown range (`known-undecoded`, a warning), enum and
  range violations (`value`), version strings from the rule `known_version` (`unknown-version`). `TcAccounting` calls
  `account` for the file and, in a container, for the embedded image at its offset.
- Rules with their own codes. toyclone has `bad-checksum` (the container sum), `bitmap-inconsistent` (a skipped slot
  that is not used, a used slot with the placeholder name) and a `structure` rule for the settings copy.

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
  `tests/integration/main.rs`, behind the feature `integration`: for every fixture it detects, parses, compares the
  documents, rebuilds the bytes, round-trips the lossless export, tests the three secrets cases, checks the mutants,
  diffs two files that differ in one edit and applies the normalisation cases. Run it with
  `cargo test -p rigpack-pack-toyclone --features integration`.
- Coverage floors are in `tools/coverage_floors.json`. The pack has 90 percent.

## The reference packs

`toyclone` is the synthetic pack for file formats and the block-clone protocol. K1 delivers its formats and check rules;
the protocol machines and the fake radio follow in K2. `toypacket` covers the packet protocol and the table directory
and comes in K2. Between them they cover the capability matrix (`docs/CAPABILITIES.md`).
