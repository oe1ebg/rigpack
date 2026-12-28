## Why

Four errors still quoted a document value after the repair of PR 504: the version finding of the header check, the
unknown layout of `toyclone`, the unknown pack or format of the document schema and the edit API, and the unknown
table of a `toypacket` directory entry. The error of a table entry of `toypacket` did not name the entry index. The
expiry tests of the MCP write tier depended on machine speed.

## What changes

- Each of the four errors names the key path and the reason, and where it helps the values that the pack or the kit
  supports. None holds the value of the document or of the request.
- Errors of the entries of a `toypacket` list, also of the residual bits, read `<table>[k]...`. The codec gets
  `Codec::encode_entry_sized` for sized records. `docs/PACKS.md` describes both helpers.
- R20.12 gets two scenarios (a name or version that is not known, a table entry that does not fit) and the new tests on its `Tests:` line. R20.11 would hold more than 500 characters with them, so it stays as it is. The `Tests:` lines of R20.10 to R20.14 name existing files.
- The expiry tests of the write tier make plans expire through the plan table. No sleep, no short lifetime, no change
  of production code.
