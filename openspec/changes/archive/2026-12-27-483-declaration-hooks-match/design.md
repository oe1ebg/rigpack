## Context

Change 481 compared one hook with its dictionary section. Nine hooks have the same silent default. The `model_access` hook has no default, but nothing compared it either.

## Decisions

- One check function with one row for each of the eleven sections, called at each check point. There is no second check.
- A section depends on the identity of the run where the dictionary does: the compare uses the dictionary's entries for the model, and for the firmware where the section depends on it. These are the entries that the pack's own hooks select.
- Marker privacy: all `Marker` parts are private (the source, field and value too, not only the position). A public part would let code change a resolved marker so that its position no longer belongs to its field. Only `RadioOwned::resolve(spec)` sets the position; the check refuses an unresolved marker.
- `model_access` compares the read and write allowances of the model. The status in the same hook comes from the version dictionary and is not compared.
- No switch turns the check off, not even in a test build. The test doubles pass it because their protocol text matches their hooks.
