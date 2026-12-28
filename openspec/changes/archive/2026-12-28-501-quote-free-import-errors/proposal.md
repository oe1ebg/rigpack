## Why

The rule that an error quotes no file content (R20.8 of the first change of issue 501) covered the file parsers only. Import
and build still put document values into their errors: a channel name, a bad enum name, a number, a part of a value
stored in parts, a region name of the stored copies, and the model of a document in the template check. With a secrets
document the same texts could show a secret value. A transcript error also quoted the declared `schema_version`, the
hint for a non-hex uppercase letter was wrong, and a bad control line in a capture gave its reason twice.

## What changes

- R20.8 is renamed to R20.10 and narrowed to the capture parsers. Its other rules move to new requirements, so no rule is lost:
  R20.11 (refusals of import and build), R20.12 (refused secrets documents), R20.13 (document parsers, with the
  `schema_version` scenario) and R20.14 (the template check). R20.8 and R20.9 belong to the
  open branch of issue 477, and R20.10 is the first number that is free on main and in every open factory branch.
- An error of a document value names the key path with the entry index of each list on the way, the reason and the
  sizes or limits, never the value. `Codec::encode_entry` names the entry of a list section.
- The template check, the stored copies, the parts of a joined value and the selector, tag and range checks of the
  walker name no value.
- R20.6 gets a scenario for an import with a secrets document that is refused.
- The unsupported `schema_version` error names the schema and the supported version, not the declared one.
- The strict hex decoder says "uppercase digit" only for A to F. A bad control line states its reason once.
- Comments about the interrupt handle of the CLI are corrected (no code change).

Valid files build byte for byte as before. Exit codes and error codes do not change.
