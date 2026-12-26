# Align the driver requirements with ADR 0015, 0027, 0032, 0037 and 0039

This change touches R10 (transports and driver). The owner reviews the wording.

## Why

R10.1, R10.12 and R10.13 still carry the first wording of the baseline. Later ADRs changed what the code does: typed controls and gated vendor requests (ADR 0015), the variant confirmation (ADR 0027), the declared model compatibility, and the read-back with volatile ranges, masks and commit-rewritten ranges (ADR 0032, ADR 0039). The Bluetooth transports (ADR 0037, ADR 0038) have no requirement.

## What changes

- R10.1 is MODIFIED: typed control values, only gated vendor requests, no raw control-transfer fields.
- R10.12 is MODIFIED: the two declared exceptions to the refusal (variant confirmation, `model_compatibility`).
- R10.13 is MODIFIED: what the compare leaves out, and the two outcomes.
- R10.15 is ADDED: the Bluetooth GATT and Web Bluetooth transports.
- `tools/tests/test_docs_agree.py` pins the new wording.

## Impact

Requirements and one tools test only. No code, schema, error code or gate rule changes. R10.11 and R10.14 stay as they are.
