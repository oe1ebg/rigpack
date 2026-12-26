# Design

The decision is [ADR 0052](../../../../docs/adr/0052-value-that-means-not-set.md). This change does not restate it.

- The test "inside the range or exactly the `unset_value`" is one function of the spec crate (`Field::in_range_or_unset`). The check, the edit functions, the defaults, the dependency rules and the generated document schema use it.
- A conversion finds the source field of a rule line by the document path of its `from`: the field whose document key is the rest of the path and whose record the section of the path holds. When no field is found, the source value has no `unset_value`.
