## REMOVED Requirements

### Requirement: R16.5 Unit tier under five minutes
**Reason**: No check measures the limit, and wall time depends on the machine and on a cold build. The unit tier of CI took 305 to 488 seconds and a factory run a median of 411 seconds, so a limit would fail at random on the CI runners (owner decision 2026-12-22).
**Migration**: None. `tools/ci.sh` stays as it is. The other R16 requirements keep their IDs.
