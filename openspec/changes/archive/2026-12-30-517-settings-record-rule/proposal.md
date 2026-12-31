## Why

Continues issue 517. The settings-record rule walked the tables on each call, and some callers still named a tag field by its raw doc_key. The stale tail of a counted list was found by the doc_key of its field, which differs from the document path when the doc_key has a prefix.

## What changes

- A record is a settings record unless it is the record of a table, the record of a region with a count, a record that a field with a doc_key holds, or a record inline in one of these. The loader computes this set once, before the edit-rule checks.
- `is_settings_record` and `doc_name` only look into the set. `setting_name` and `strip_settings_prefix` are removed.
- Tag names in reference infos and in tag refusals use the setting name.
- The stale tail of a counted list is found by the last segment of the list path.
- R21.7 and R21.8 are modified.

## Impact

No schema version, fixture or dependency changes.
