## Why

Schema 1.1.0 of `protocol` admits `enter_step`, `leave_step` and `block_retry` in `prepared_read`. The kit refused them until the machine ran them (issue 474).

## What changes

- `PreparedRead` sends the declared enter frame first, the leave frame after the last block, and repeats a failed block read.
- `PreparedHooks` gets provided methods for the enter and leave frames and answers, so existing packs compile unchanged.
- The loader replaces the refusal of the members with the real checks.
- New requirement R8.10 in protocol-framework.

## Impact

`rigpack-proto` (`prepared_read`), the pack documentation and the requirements. The session core is unchanged: with the mode `Entered` it already sends the leave frame once after a failure, an interrupt or a disconnect.
