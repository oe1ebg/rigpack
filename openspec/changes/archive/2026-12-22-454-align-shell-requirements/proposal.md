# Align the shell and project requirements with the code

## Why

The baseline proposal lists conflicts between requirements and code in R12, R13.5, R14.1, R14.4, R16 and R17. Each text now follows the code. The code does not change.

## What changes

- R12.1, R12.2, R12.7 and R12.9 name the real API, the session object and the owner of the transports.
- New R12.12 states the radio, capture, schema and validate functions of each binding.
- R13.5 lists all `channels` actions.
- R14.1 names the tool groups with their tiers. R14.4 lists the refused flag sets.
- R16.3 and R16.4 state the floors of `tools/coverage_floors.json`.
- R17.3 and R17.4 state what a tag builds and who publishes packages.
- `tools/tests/test_docs_agree.py` tests the new R13.5 sentence.

## Impact

Requirements and one docs test only. R9.9 of the gate capability still says "100% branch coverage of the gate". It needs the owner and is not changed here.
