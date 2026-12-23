## Why

The gate requirements R9.1 to R9.16 predate ADR 0015 (USB vendor control), ADR 0040 (credential allowlist) and the
refinement model of ADR 0012. Some texts disagree with `docs/SAFETY.md` invariants 1 and 10 and with the code. This change
aligns the words. It records decisions that exist already: invariant 8 of `docs/SAFETY.md` (opt-ins, targets and bounds only narrow) and ADR 0012, option 3 (pack refinements only narrow). It adds scenarios for them.

## What Changes

- R9.1, R9.2: the paths admit the enabled entries, plus the compiled-in lists of R9.17 and R9.18.
- R9.3: the deny rule with its `except` list; a vendor deny entry always wins. The words "as in jayt" go.
- R9.6: renamed to pack refinements (ADR 0012, option 3).
- R9.9: 100% line and region coverage for the Rust gate, 100% branch coverage for the twin.
- R9.10: the parts of the dictionary that drive the twin; the twin has no refinement.
- R9.12 to R9.16: the three corpora and the replay place of each pack.
- New R9.17 (credential allowlist), R9.18 (vendor control table), R9.19 (exact equality of the vendor corpus).
- The comment in `tools/make_fixtures.py` names the integration tier of the pack as the replay place. No fixture changes.
- No ID is renumbered or removed. The owner reviews every R9 wording.

## Capabilities

### Modified Capabilities

- `gate`

## Impact

No file under `crates/` and not `docs/SAFETY.md` changes.
