## Why

The archived baseline proposal lists conflicts between the old requirement text and the code. The baseline followed the code and left the code alone. The rows for R4, R6, R7, R8 and R21 are still open: some rules are missing and some texts are not exact. This change settles those rows. It records what the code does and decides nothing new.

## What Changes

- field-codec: add R4.11 (half step), R4.12 (zero-special value), R4.13 (ASCII char map) and R4.14 (hex fallback for text that is not text).
- check-framework: R6.1 lists the 13 generic codes of `check::codes::ALL` in order and says that `field-not-editable` is a code of the edit API. R6.3 says offset or path, and its title changes. A new unit test pins the list.
- table-edits: R21.1 names the six edit kinds. R21.2 names the five delete policies. R21.6 names the refusals with a finding and the list limits. The titles of R21.1 and R21.6 change.
- protocol-framework: R8.3 lists the eight actions, R8.4 says when `Configure` comes, R8.5 names the padded framer, R8.8 names both replay tiers, R8.9 lists the seven `Failed` reasons.
- pack-interface: R7.1 and R7.6 name the traits.
- Requirement IDs are kept. The only code change is the new test in `crates/rigpack-codec/src/check/tests.rs`.

## Capabilities

### Modified Capabilities

- `field-codec`, `check-framework`, `table-edits`, `protocol-framework`, `pack-interface`

## Impact

Not in scope: the R9, R10, R11, R12 to R14, R16, R17 and R20 rows of the conflicts table. R9 and R10 need the owner.
