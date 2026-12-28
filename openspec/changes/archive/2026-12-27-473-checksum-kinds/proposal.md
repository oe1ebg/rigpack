## Why

Protocol schema 1.2.0 (pull request 496) declares two more checksum kinds of a binary frame layout: `ones16` (with `byte_order`) and `inv_sum8_plus` (with `constant`). The gate loader refused both as "not supported yet" and the reference twin would have checked them as `sum8`. A pack that needs one of them could not load.

## What changes

- The gate checks `ones16` and `inv_sum8_plus` with the arithmetic that the schema states, in one function that the gate matcher and the request-write reader share.
- The loader accepts the two kinds only at schema 1.2.0 or later and refuses an unknown kind, naming the layout. The "not supported yet" refusal is gone.
- The request-write reader checks the declared kind. The unlock fill and the operator values keep refusing a kind other than `sum8`, and so does the padded fixed framing. Computing the new kinds in the fill is a follow-up.
- The reference twin computes both kinds and refuses an unknown kind.
- `toypacket` gets three made-up layouts (`ones16` in both byte orders, `inv_sum8_plus`) with read entries, at schema 1.2.0, and the corpus gets good and bad frames of them. Gate and twin decide exactly alike.
- Added requirements: R9.20 to R9.24. The delta in this folder still holds their rules inside R9.5 and R9.10; the living R9.5 and R9.10 do not change.

## Impact

Safety path (G3, R9): the new kinds only decide whether a frame matches a layout. They admit no frame that no allowlist entry admits, and deny still wins. The owner approved the change on 2026-12-27.
