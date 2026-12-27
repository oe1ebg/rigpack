# Design

The decision is [ADR 0052](../../../../docs/adr/0052-value-that-means-not-set.md). This change does not restate it.

- The test "inside the range or exactly the `unset_value`" is one function of the spec crate (`Field::in_range_or_unset`). The check, the edit functions, the defaults, the dependency rules and the generated document schema use it.
- A conversion finds the source field of a rule line by the document path of its `from`, only in the records that the detected layout of the source file (and of the format it embeds) places. The section of the path must hold every key of the record; a key counts when any entry of a list has it. When no field or more than one field is left, the source value has no `unset_value` and converts as any other: the lookup never guesses "not set".
