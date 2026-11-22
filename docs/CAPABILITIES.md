# Capability matrix

Every mechanism that a product's radios need, in rigpack's own generic words (SPEC R19, ADR 0009). Each row names
the layer that covers it, the requirement, the milestone, and the test with synthetic data. The coordinator checks
this list against the products' reference material at every milestone. Before 1.0, every row is **covered**.

Status: **covered** (implemented and tested), **planned** (requirement and milestone set), **pack** (the kit offers a
hook and a pack implements the mechanism).

## Files and documents

| # | Mechanism | Layer | Requirement | Milestone | Toy test | Status |
| --- | --- | --- | --- | --- | --- | --- |
| F1 | Binary image of records at fixed offsets, several image layouts | codec | R4, R5 | K1 | toyclone image | covered |
| F2 | Container around an image: header, version strings, embedded image | codec hook | R7 | K1 | toyclone container | covered |
| F3 | Container body obfuscated or encrypted with a key | pack | R7 (`Format`) | K2 | toypacket container | planned |
| F4 | Image or payload compressed, rebuilt byte-identical | pack | R5, R7 | K2 | toypacket container | planned |
| F5 | Self-describing table directory: tables, record sizes and counts known only at run time | codec | R4 (run-time regions) | K2 | toypacket image | planned |
| F6 | Layout generation detected from content, records of different sizes per generation | codec | R4 (variants, run-time size) | K1 | toyclone variants | covered |
| F7 | Integers of all widths and byte orders, bits, flags, masks, BCD, bitmaps, scale | codec | R4 | K1 | codec unit tests | covered |
| F8 | Fixed-width text in ASCII or UTF-16, padding byte, placeholder text for an empty slot | codec | R4 | K1 | toyclone, toypacket | covered |
| F9 | Values in a radio-specific encoding (float-coded value, coded tone, digit strings) | pack | R4 (`FieldType`) | K1 | toyclone field type | covered |
| F10 | Data stored twice, both copies kept equal | codec | R4, R5 | K1 | toyclone copy region | covered |
| F11 | Deleted (stale) records kept byte for byte | codec | R5 | K1 | toyclone stale slot | covered |
| F12 | Undecoded bits kept as `unknown_hex`, every byte accounted for | codec | R5 | K1 | all fixtures | covered |
| F13 | References between tables by index or id, renumbered on add, delete and reorder | codec | R21 | K3 | toypacket table edit | planned |
| F14 | Derived values recomputed after an edit | codec | R21 | K3 | toyclone derived field | planned |
| F15 | Secret fields: redacted in export, kept in a separate secrets document, merged on import | codec | R20 | K1 | toyclone secret field | covered |
| F16 | Values that a vendor program cannot represent, normalised to the nearest allowed value | codec | R5 | K1 | toyclone normalisation case | covered |
| F17 | Strict check: unknown version, structure, unknown bytes, value range, round trip | codec | R6 | K1 | check mutants | covered |
| F18 | Conversion between two formats of one radio, and between two radios of one product, with notes | pack | R7 (`Format`) | K3 | toyclone conversion | planned |
| F19 | Build without a template from spec defaults, or merge into a template | codec | R5 | K3 | toyclone template | planned |
| F20 | Diff by meaning, matched by name, independent of record positions | codec | R5 | K1 | toyclone diff | covered |
| F21 | Large raw blocks carried compressed and encoded in a lossless document | codec | R5 | K1 | toyclone container | covered |
| F22 | Model detection with a status: verified, known but unverified (with a warning), unknown | codec | R6, R7 | K1 | toyclone unverified model | covered |
| F23 | Volatile byte ranges: bytes that change between two reads of an idle radio, left out of whole-image compares | codec, io | R5, R10 | K1 catch-up, K2 | toyclone image (volatile range in the spare region), fake radio read-back (K2: the read-back compare, R10, uses it) | covered |

## Radio protocols

| # | Mechanism | Layer | Requirement | Milestone | Toy test | Status |
| --- | --- | --- | --- | --- | --- | --- |
| P1 | Text commands with a terminator: identity, live get and set of single items, menu items | proto | R8 (live memory) | K2 | toyclone live: sequences `live_get` and `live_set` (`conformance/toyclone/proto/`), tests `packs/toyclone/tests/integration/proto.rs` and `rigpack-proto` `tests::live` | covered |
| P2 | Block frames with address, length, key or checksum over a serial byte stream | proto | R8 (block clone) | K2 | toyclone clone: sequences `clone_read`, `clone_write` and the five `error_*` (`conformance/toyclone/proto/`), tests `packs/toyclone/tests/integration/proto.rs` and `rigpack-proto` `tests::clone` | covered |
| P3 | Clone transfer of a whole image as one stream | proto | R8 | K2 | toyclone clone: `the_clone_sequences_cover_the_whole_image` | covered |
| P4 | Binary packets with a header, length and checksum over USB bulk transfers | proto, io | R8, R10 | K2 | toypacket session | planned |
| P5 | Enter and leave a programming mode, optionally with a password | proto | R8 | K2 | toypacket session | planned |
| P6 | Serial rate search and rate change in a session | io | R10 | K2 | toyclone link | planned |
| P7 | Write of a transformed image, where frame addresses point into the transformed data | proto | R9 (image-level policy) | K2 | toypacket write | planned |
| P8 | Partial write of changed blocks only | proto | R8, R9 | K2 | toyclone partial write | planned |
| P9 | Backup before a write, read-back and compare after it, verification pass | io | R10 | K2 | both fake radios | planned |
| P10 | Refusal on a model, firmware or image-size mismatch before any write | io | R10 | K2 | both fake radios | planned |
| P11 | Optional commands behind declared opt-ins (for example a clock set in a write session) | proto | R9 | K2 | toyclone opt-in `tc_diagnostics` (read only): `the_diagnostic_read_needs_its_opt_in_and_never_opens_on_the_write_path`, gate corpus; toypacket opt-in on the write path follows | covered |
| P12 | Capture and transcript decoding, with the gate's verdict per frame | io | R10 | K2 | transcript replay and capture: `rigpack-io` `tests::capture` (a capture of a synthetic run parses back into its transcript), integration `a_capture_of_the_clone_read_parses_back_and_replays_to_the_same_outcome`, schema `transcript.schema.json` | covered |
| P13 | Device discovery by USB vendor and product id, and serial port classification | io | R10 | K2 | port classification test | planned |
| P14 | A second device identity for a maintenance mode, refused by the read and write paths | io, proto | R9, R10 | K2 | toypacket identity | planned |
| P15 | Reconnect after the radio restarts or the device enumerates again | io | R10 | K2 | fake radio disconnect | planned |
| P16 | A closing command after a write (save, restart) that the write set must name | proto | R8, R9 | K2 | toyclone write: entry `wr_end`, `every_recorded_frame_is_admitted_on_the_path_of_its_machine` | covered |
| P17 | Operator hints per protocol sequence: what the person at the radio does, in order, shown by every shell | proto, shells | R8, R13, R15 | K2 | toyclone clone sequences: `the_clone_sequences_carry_operator_hints` | covered |
| P18 | Gate over keyed text set forms, binary frames with length and checksum, nested inner messages with mode or selector fields, deny with exceptions, run-time narrowing by target and session bound | proto | R9 | K2 | toyclone gate rules and `rigpack-proto` `tests::gate` (demo envelope with a nested message), differential corpus `conformance/toyclone/gate/` | covered |
| P19 | Image-level write policy: writable ranges, static and resolved preserved parts, refusal before any frame | proto | R9, R10 | K2 | toyclone `image_changes_outside_the_writable_ranges_are_refused_before_any_frame`, `rigpack-proto` `tests::write_policy` | covered |
