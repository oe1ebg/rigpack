# switchover Specification

## Purpose

jayt hands each seeded layer over to rigpack. This capability states what rigpack records to support that switchover and which checks prove it; the jayt changes are made in the jayt repository.

## Requirements

### Requirement: R18.1 Frozen paths per layer
`docs/SWITCHOVER.md` SHALL list jayt's frozen paths per layer and the steps to switch each layer ([ADR 0010](../../../docs/adr/0010-seed-and-freeze-per-layer.md)).

Tests: tools/tests/test_switchover_paths.py, tools/tests/test_seed_comms.py, tools/tests/test_seed_shell.py

#### Scenario: Each layer has a section
- **WHEN** a person reads `docs/SWITCHOVER.md`
- **THEN** the codec layer, the comms layer and the shell layer each list their frozen paths and their switch steps

### Requirement: R18.2 When a layer is frozen
A layer's paths SHALL be frozen once the kit has seeded and caught up that layer; paths of layers not seeded yet SHALL stay free.

Tests: tools/tests/test_switchover_paths.py, tools/tests/test_docs_agree.py

#### Scenario: A layer is not seeded yet
- **WHEN** a layer is not seeded
- **THEN** `docs/SWITCHOVER.md` lists no frozen path for it

### Requirement: R18.3 jayt enforces the freeze
jayt SHALL get the frozen-path list in its `AGENTS.md` and a `tools/ci.sh` check that fails on a commit that touches a frozen path without a `Kit-Port:` trailer. These jayt changes are made in the jayt repository with the owner's go.

Tests: no test

#### Scenario: A jayt commit touches a frozen path
- **WHEN** a jayt commit touches a frozen path without a `Kit-Port:` trailer
- **THEN** the jayt check fails

### Requirement: R18.4 Switch criterion per layer
For each layer, jayt's full conformance suite and `tools/ci.sh --integration` SHALL pass with that layer from rigpack.

Tests: no test

#### Scenario: A layer is switched
- **WHEN** jayt uses a layer from rigpack
- **THEN** jayt's full conformance suite and `tools/ci.sh --integration` pass

### Requirement: R18.5 Every frozen-path fix is ported
Every fix in a frozen jayt path SHALL have a matching rigpack commit; `docs/SEED.md` SHALL record each trailer value that is not yet ported as `pending`.

Tests: tools/tests/test_seed_comms.py, tools/tests/test_seed_shell.py

#### Scenario: A jayt fix with the trailer pending
- **WHEN** a jayt commit to a frozen path has the trailer `Kit-Port: pending`
- **THEN** rigpack ports the change and records it in `docs/SEED.md` under "Drift since the seed"
