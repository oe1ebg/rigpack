## 1. Requirements

- [x] 1.1 Write the delta spec for R13.12 and R13.13

## 2. The observe line

- [x] 2.1 `PacketTransport::observed`, the USB transport keeps its pending packets, the capture tap writes the `observe` line, `parse_capture` skips it
- [x] 2.2 Unit tests in rigpack-io and integration tests over the fake USB backend

## 3. The report

- [x] 3.1 The `report` subcommand: file report, radio report, failure report, summary
- [x] 3.2 Unit tests of the pure parts and integration tests over both synthetic packs and the test product

## 4. Docs and log

- [x] 4.1 `AGENTS.md`, `docs/ARCHITECTURE.md`, `docs/SAFETY.md`, `docs/CAPABILITIES.md`, `CHANGELOG.md`
- [x] 4.2 Append the line to `openspec/notes.md`
- [x] 4.3 Validate and archive the change
