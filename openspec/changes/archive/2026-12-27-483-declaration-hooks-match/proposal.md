## Why

Change 481 checks one hook, `DriverPack::radio_owned()`, against the pack's dictionary. Ten more hooks return a declaration of the dictionary. Nine have a silent default: `minimum_firmware`, `readback`, `generated`, `request_write`, `operator_slots`, `live_set_options`, `variants`, `compat` and `restore`. A pack that declares a section and leaves its hook out runs without the declaration, and nothing reports it. The tenth, `model_access`, has no default, but a hook that allows a write that the dictionary forbids runs that write. A radio-owned marker position that code could set made a wrong position possible.

## What changes

- One driver check replaces the radio-owned check of 481. It compares the eleven declaration hooks with their sections of `GatePack::PROTOCOL`, in both directions, for the identity of the run. A difference, or a dictionary that does not load, ends the run with a `pack` error that names the section, before any line opens.
- The check runs for a write (dry run and live), for a restore's write step and for a live set (dry run and live). It runs again before the backup is saved when the radio's identity differs from the image's.
- rigpack-proto gives the check a declaration equality for `Readback` (without the layout that the pack adds from its spec), `OperatorSlot` and `RequestWrite`.
- The position of a radio-owned marker is private to rigpack-proto, like the `Readback` layout. Only `RadioOwned::resolve(spec)` sets it. All `Marker` parts are private, with read accessors and a constructor that leaves the position unresolved. The check refuses a hook that returns an unresolved marker. Code can no longer set a position by hand. A pack that resolves against another spec than the one of its image is not caught.
- `toypacketble` returns its restore declaration. The test doubles carry protocol texts that match their hooks.
- R10.16 is modified, and R10.17 (nothing turns the check off), R10.18 (the marker position), R10.20 (where the check runs) and R10.21 (what it compares) are added. `docs/SAFETY.md` and `docs/PACKS.md` state the rules.
- The gate, the image policy, the merge and the schemas do not change.

## Impact

Safety path (R10, G3): the owner approved this change on 2026-12-27, with the decision that all `Marker` parts are private and, after the review, that `model_access` is the eleventh compared section.
