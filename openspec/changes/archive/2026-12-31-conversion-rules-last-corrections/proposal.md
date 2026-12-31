## Why

The review of the conversion rules found three gaps. The value check of constants and fixed entries refused forms that a document can hold. A calculated value could not mix a list operand with an operand outside a list. The text of R5.10 and R5.12 differed between the main specification and the archived change.

## What changes

- The loader accepts every value form of a document for a constant and a fixed entry, and checks `bytes` as a hex string only (R5.18).
- A calculated value may take operands from one list and from paths outside a list (R5.15).
- R5.10 names the record of the target list: the counted region whose record holds the fields that the rule writes, else the records of those fields. R5.12 states that a constant fills only converted entries and that a fixed entry beyond the capacity gives one entry-dropped note.

## Impact

- Capability `lossless-documents`: R5.10 and R5.12 modified.
