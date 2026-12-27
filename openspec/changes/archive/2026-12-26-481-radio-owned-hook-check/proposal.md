## Why

The write driver uses only `DriverPack::radio_owned()`, and that hook returns the empty declaration by default. A pack can declare a `radio_owned` section in its protocol dictionary and not implement the hook. Its write then puts the user's bytes over device data, and nothing reports it.

## What changes

- Before any line opens, also in a dry run, the write driver compares the hook's declaration with the `radio_owned` section of the pack's dictionary. A difference in either direction ends the run with a `pack` error that names `radio_owned`. The resolved marker position is left out of the compare.
- A restore's write step goes through the same check.
- New requirement R10.16 in `transports-driver`. `docs/SAFETY.md` and `docs/PACKS.md` state the rule.
- The gate, the image policy, the merge and the schema do not change. No test-only switch exists.

## Impact

Safety path (R10, G3): the owner approved this change on 2026-12-26. The other declaration hooks are issue 483.
