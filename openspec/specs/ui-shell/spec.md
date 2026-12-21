# ui-shell Specification

## Purpose

The UI shell `packages/rigpack-ui` (Svelte) lets a person open a file, review and edit it, and read a radio, in two shells over one session. The products own their apps.

## Requirements

### Requirement: R15.1 File open with findings first
The UI SHALL open a file and show its findings before any other view of the file.

Tests: packages/rigpack-ui/tests/unit/FindingsSection.component.test.ts, packages/rigpack-ui/tests/unit/FileBar.component.test.ts, packages/rigpack-ui/tests/unit/findings.test.ts

#### Scenario: A toyclone file opens
- **WHEN** a person opens a `toyclone` fixture in the UI
- **THEN** the findings of the file are shown first

### Requirement: R15.2 Channel grid
The UI SHALL show the channels of a document in a grid.

Tests: packages/rigpack-ui/tests/unit/ChannelGrid.component.test.ts, packages/rigpack-ui/tests/unit/gridView.test.ts, packages/rigpack-ui/tests/unit/gridKeys.test.ts

#### Scenario: A fixture is open
- **WHEN** a `toyclone` fixture with channels is open
- **THEN** the grid shows one row per channel

### Requirement: R15.3 Settings form from the dictionary
The UI SHALL generate the settings form from the dictionary of the pack.

Tests: packages/rigpack-ui/tests/unit/SettingsForm.component.test.ts, packages/rigpack-ui/tests/unit/settingsForm.test.ts, packages/rigpack-ui/tests/integration/settings.component.test.ts

#### Scenario: A setting is edited
- **WHEN** a person edits one setting of a `toyclone` fixture in the form
- **THEN** the form shows the fields that the dictionary of the pack defines, and the document holds the new value

### Requirement: R15.4 Byte view by region kind
The UI SHALL colour the byte view by region kind.

Tests: packages/rigpack-ui/tests/unit/BytesView.component.test.ts, packages/rigpack-ui/tests/unit/bytemap.test.ts

#### Scenario: The byte view is shown
- **WHEN** a person opens the byte view of a `toyclone` fixture
- **THEN** each byte is coloured by the kind of its region

### Requirement: R15.5 Diff view
The UI SHALL offer a diff view of two documents.

Tests: packages/rigpack-ui/tests/unit/DiffView.component.test.ts, packages/rigpack-ui/tests/unit/diffView.test.ts

#### Scenario: Two documents differ
- **WHEN** a person compares two `toyclone` documents that differ in one setting
- **THEN** the diff view shows that difference

### Requirement: R15.6 Export and import
The UI SHALL export a document and import a document.

Tests: packages/rigpack-ui/tests/unit/ExportImport.component.test.ts, packages/rigpack-ui/tests/unit/doc.test.ts

#### Scenario: A document is exported
- **WHEN** a person exports an open `toyclone` document
- **THEN** the UI hands the exported document to the platform

### Requirement: R15.7 Read panel
The UI SHALL offer a read panel for a radio.

Tests: packages/rigpack-ui/tests/unit/RadioPanel.component.test.ts, packages/rigpack-ui/tests/integration/session.test.ts

#### Scenario: A read is started
- **WHEN** a person starts a read in the read panel over the fake radio of `toyclone`
- **THEN** the panel shows the result of the read

### Requirement: R15.8 Radio list from pack descriptors
The radio list and the read options SHALL come from pack descriptors, not from code.

Tests: packages/rigpack-ui/tests/unit/radio.test.ts, packages/rigpack-ui/tests/unit/RadioPanel.component.test.ts, packages/rigpack-ui/tests/unit/TargetChoices.component.test.ts

#### Scenario: Two packs are linked
- **WHEN** the descriptors of `toyclone` and `toypacket` are given to the UI
- **THEN** the radio list and the read options show what these descriptors declare and nothing else

### Requirement: R15.9 Products own their apps
The products SHALL own their apps (web, Tauri); the UI SHALL stay a package that a product mounts.

Tests: packages/rigpack-ui/tests/unit/package.test.ts, packages/rigpack-ui/tests/e2e/dependency-rules.spec.ts

#### Scenario: The harness mounts the UI
- **WHEN** the test harness mounts the UI with an API object and a platform
- **THEN** the UI runs without an app of its own

### Requirement: R15.10 Two shells over one session
The UI SHALL offer two shells over one session, the advanced shell by default and a simplified, task-oriented shell ([ADR 0030](../../../docs/adr/0030-ui-shell.md), [ADR 0043](../../../docs/adr/0043-two-ui-shells-and-the-kit-product-split.md)).

Tests: packages/rigpack-ui/tests/unit/ShellHost.component.test.ts, packages/rigpack-ui/tests/integration/shell.component.test.ts, packages/rigpack-ui/tests/e2e/simplified.spec.ts

#### Scenario: No shell is chosen
- **WHEN** the UI mounts without a shell option
- **THEN** the advanced shell runs

#### Scenario: Shells are switched during an edit
- **WHEN** a person switches the shell during an edit
- **THEN** the edits, the selection and the undo history stay

#### Scenario: Each shell has component tests and an edit flow
- **WHEN** the component tests and the end-to-end tests run
- **THEN** each shell has component tests and an end-to-end edit flow

### Requirement: R15.11 Split between kit and product
The kit SHALL own the tokens, widgets, generic editors, feature screens, both shells and the session. A product SHALL supply navigation content, terms, specialist editors, task definitions, branding and the platform.

Tests: packages/rigpack-ui/tests/unit/navigation.test.ts, packages/rigpack-ui/tests/unit/tasks.test.ts, packages/rigpack-ui/tests/unit/ProductViewFrame.component.test.ts, packages/rigpack-ui/tests/e2e/views.spec.ts

#### Scenario: A product view is added
- **WHEN** a product supplies one navigation entry and one product view over `toyclone`
- **THEN** the shell shows the entry and the view, and an edit in the view goes through the session

### Requirement: R15.12 Themes through design tokens
A product SHALL theme the UI through the design tokens only.

Tests: packages/rigpack-ui/tests/unit/tokens.test.ts, packages/rigpack-ui/tests/e2e/tokens.spec.ts, packages/rigpack-ui/tests/e2e/shell.spec.ts

#### Scenario: A second theme is loaded
- **WHEN** the harness loads a second theme that sets tokens only
- **THEN** colours, fonts and density change in both shells and no component style is edited

### Requirement: R15.13 WCAG 2.2 AA is a target
The target SHALL be WCAG 2.2 AA, tested and never claimed as met.

Tests: packages/rigpack-ui/tests/unit/gridAria.component.test.ts, packages/rigpack-ui/tests/e2e/shell.spec.ts, packages/rigpack-ui/tests/e2e/keys.spec.ts, packages/rigpack-ui/tests/e2e/simplified.spec.ts

#### Scenario: A keyboard-only run
- **WHEN** a person runs open, find, edit, undo and save by keyboard only
- **THEN** every step works and shows a visible focus

### Requirement: R15.14 One write panel in the advanced shell
The advanced shell SHALL have the one write panel of the kit under [ADR 0044](../../../docs/adr/0044-ui-write-workflow.md): a dry run, the typed model name and the live run with the expected plan.

Tests: packages/rigpack-ui/tests/unit/WritePanel.component.test.ts, packages/rigpack-ui/tests/unit/write.test.ts, packages/rigpack-ui/tests/integration/write.component.test.ts

#### Scenario: The typed name differs
- **WHEN** the typed text is not exactly the model name
- **THEN** the live control stays disabled

#### Scenario: The live run follows a dry run
- **WHEN** a person runs the dry run, types the model name and starts the live run
- **THEN** the live call carries the digest of the plan of the dry run

### Requirement: R15.15 The core is the only authority
In the write panel the core SHALL stay the only authority; the UI SHALL NOT widen a gate or decide a precondition itself.

Tests: packages/rigpack-ui/tests/integration/write.component.test.ts, packages/rigpack-ui/tests/e2e/write.spec.ts

#### Scenario: The UI misses a stale plan
- **WHEN** a live call carries a plan digest that differs from the plan of the core
- **THEN** the core refuses it with `plan-differs` and the fake radio sees no frame

### Requirement: R15.16 No write control in the simplified shell
The simplified shell SHALL have no write control.

Tests: packages/rigpack-ui/tests/unit/SimplifiedShell.component.test.ts, packages/rigpack-ui/tests/integration/simplified.component.test.ts, packages/rigpack-ui/tests/e2e/write.spec.ts

#### Scenario: The simplified shell runs
- **WHEN** the simplified shell runs with a write function in the API
- **THEN** it shows no Write entry and no write control

### Requirement: R15.17 Restore and live access stay out
Restore, live get and live set SHALL stay out of the UI.

Tests: packages/rigpack-ui/tests/unit/package.test.ts, packages/rigpack-ui/tests/unit/WritePanel.component.test.ts

#### Scenario: The UI is mounted with every radio function
- **WHEN** the UI is mounted with an API object that has every radio function
- **THEN** it shows no control for restore, live get or live set

### Requirement: R15.18 End-to-end edit flow
The UI SHALL pass an end-to-end test with the synthetic packs that opens a fixture, edits one channel and one setting, exports, and gets the expected document.

Tests: packages/rigpack-ui/tests/e2e/edit-export.spec.ts, packages/rigpack-ui/tests/e2e/shell.spec.ts

#### Scenario: Edit and export
- **WHEN** the test opens a `toyclone` fixture, edits one channel and one setting, and exports
- **THEN** the exported document equals the document that the core builds from the same edits

### Requirement: R15.19 One refusal test per write precondition
Each precondition of decision 7 of [ADR 0044](../../../docs/adr/0044-ui-write-workflow.md) SHALL have one refusal test in both tiers over the synthetic packs and fake radios: no live confirmation, stale plan, double submission, no usable folder, store failure, identity mismatch, gate refusal, disconnect, read-back difference and missing secret.

Tests: packages/rigpack-ui/tests/unit/WritePanel.component.test.ts, packages/rigpack-ui/tests/integration/write.component.test.ts

#### Scenario: No usable folder
- **WHEN** a live write starts without a usable backup folder
- **THEN** the run ends with `backup-dir-missing` and no frame reaches the fake radio

#### Scenario: Read-back differs
- **WHEN** the fake radio holds a different image after a write
- **THEN** the run ends with `readback-mismatch` and names the backup folder

### Requirement: R15.20 Chromium write case
A Chromium case SHALL write over a fake radio, check the digest and the backup order, and drop the plan after a document change.

Tests: packages/rigpack-ui/tests/e2e/write.spec.ts

#### Scenario: Write, then edit
- **WHEN** the case runs a dry run and a live run over the fake radio of `toyclone`, then changes the document
- **THEN** the live call carries the digest of the dry run, the backup is stored before the first write frame, and the plan is dropped after the change
