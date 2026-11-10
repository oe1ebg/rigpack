# Architecture Decision Records

MADR format, one file per decision, numbered, never edited after acceptance (supersede instead).
`tools/check_adr_index.py` checks this index. Template: `0000-template.md`.

| No. | Title | Status | Date |
|---|---|---|---|
| [0001](0001-record-architecture-decisions.md) | Record architecture decisions as ADRs | proposed | 2026-11-10 |
| [0002](0002-kit-and-packs.md) | A radio-neutral kit, with radios added as packs | proposed | 2026-11-10 |
| [0003](0003-packs-linked-at-compile-time.md) | Packs are Rust crates linked at compile time | proposed | 2026-11-10 |
| [0004](0004-seed-from-jayt-freeze-and-switchover.md) | Seed from jayt, freeze jayt's copies, switch over layer by layer | proposed | 2026-11-10 |
| [0005](0005-kit-owns-schemas.md) | The kit owns the schemas, products own the radio dictionaries | proposed | 2026-11-10 |
| [0006](0006-safety-mechanism-in-kit-rules-in-packs.md) | The kit enforces the safety invariants, packs supply the rules | proposed | 2026-11-10 |
| [0007](0007-crate-and-package-layout.md) | Crate and package layout | proposed | 2026-11-10 |
