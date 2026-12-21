# seed Specification

## Purpose

The kit's first code is a copy of the radio-neutral modules of jayt, one layer at a time, without git history. This capability states what the repository records about each seeded layer and which checks prove it.

## Requirements

### Requirement: R2.1 Seed per layer
The kit SHALL be seeded per layer ([ADR 0010](../../../docs/adr/0010-seed-and-freeze-per-layer.md)): the codec layer in K1 (jayt `645c729`), the comms layer at the start of K2 and the shell layer at the start of K3, each copied from jayt `main` without git history.

Tests: tools/tests/test_seed_comms.py, tools/tests/test_seed_shell.py, tools/tests/test_seed_tables.py

#### Scenario: Three layers are recorded
- **WHEN** a person reads `docs/SEED.md`
- **THEN** it has a section for the codec layer, the comms layer and the shell layer

### Requirement: R2.2 Seed SHA and path mapping
The seed commit message and `docs/SEED.md` SHALL record each layer's jayt SHA and the mapping of jayt paths to rigpack paths.

Tests: tools/tests/test_seed_shell.py, tools/tests/test_seed_comms.py, tools/tests/test_switchover_paths.py

#### Scenario: Every seeded file is mapped
- **WHEN** the seed tests read the mapping tables of `docs/SEED.md`
- **THEN** every seeded file is listed with its jayt source path, and every rigpack path in the mapping exists

### Requirement: R2.3 Drift list before a freeze
Before a layer is frozen, `docs/SEED.md` SHALL list every change jayt made to its seeded paths since the seed, each as ported, planned, or not radio-neutral.

Tests: tools/tests/test_seed_comms.py, tools/tests/test_seed_shell.py

#### Scenario: A jayt change since the seed
- **WHEN** jayt changed a seeded path after the seed
- **THEN** `docs/SEED.md` lists the change in the section "Drift since the seed" with its decision

### Requirement: R2.4 No radio-specific code
Radio-specific code SHALL NOT be copied into the repository; a grep over the repository for radio model names SHALL find only the synthetic packs.

Tests: tools/tests/test_check_deny_list.py, tools/tests/test_check_no_radio_data.py

#### Scenario: The deny-list check runs
- **WHEN** `tools/check_deny_list.py` runs over the tracked files
- **THEN** it finds no radio model name outside the synthetic packs `toyclone` and `toypacket`
