## Why

Repair of PR 519 (issue 517). The setting name rule stripped `settings.` from every doc_key, but some callers still compared the raw doc_key, and other callers stripped the prefix from table records. A prefixed setting then did not follow the rules of a bare one (tag lookup, member lists, delete side effects), and a table row with `settings.*` doc_keys changed its behaviour.

## What changes

- One name rule: the prefix is stripped only for a field of a settings record (not a table record, not held inline by one). A table record keeps its full doc_key.
- The tag lookup, the member lists and the reference, derived target and holder checks of the loader, the delete side effects, dangling and not_editable, and the dependency module use this rule.
- The ADR of change 517 is number 0057 (0056 is the model-status ADR).
- R21.6 to R21.9 are modified: the ADR number, the table-record rule and new scenarios.

## Impact

No schema version, fixture or dependency changes. Bare doc_keys behave as before.
