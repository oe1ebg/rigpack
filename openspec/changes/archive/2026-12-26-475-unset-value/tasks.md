## 1. Loader (R6.5)

- [x] 1.1 Read `unset_value`, check the schema version and refuse the wrong declarations
- [x] 1.2 One shared test of the range, used by defaults and dependency rules at load

## 2. Check, edit, document schema, conversion (R6.5)

- [x] 2.1 The check, the edit functions and the generated document schema accept the value
- [x] 2.2 A conversion carries "not set" to the unset value of the target

## 3. Synthetic pack and tests (R6.5)

- [x] 3.1 Fields, conversion rule and conformance cases of toyclone, made by `tools/make_fixtures.py`
- [x] 3.2 Unit and integration tests

## 4. Docs and log

- [x] 4.1 `docs/PACKS.md` and `docs/CAPABILITIES.md`, the line in `openspec/notes.md`
- [x] 4.2 `just reqs-validate`, `tools/ci.sh` and archive the change
