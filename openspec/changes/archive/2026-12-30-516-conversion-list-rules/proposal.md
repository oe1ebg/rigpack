## Why

The conversion rule data (ADR 0018) cannot yet convert between two radios whose channel lists differ: a list with
numbers that have gaps, a target that needs fixed values, a source value outside what the target accepts, an enum value
without a partner, text with another character set, and a value that is the sum of two fields. The conversion schema
1.1.0 declares these parts. The kit loader refuses them until the conversion runs them.

## What changes

- The conversion runs the seven parts of schema 1.1.0: number maps (one per source list), acceptance checks (inclusive
  integer range, list of values), constants and fixed entries, an enum fallback, a text rule, a calculated integer and
  rule note texts with the placeholder `{value}`.
- The loader refuses an inconsistent rule, with an error that names the rule key, and refuses a new property in a file
  that declares schema 1.0.x.
- A conversion takes the options of the target pack (ADR 0047): the Rust library, the CLI, the MCP convert tool, Python
  and JS. `Kit::convert` and `Kit::convert_by_key` keep their signatures.
- The synthetic fixtures show each part, built from defaults and over a template.

## Impact

- Capability `lossless-documents`: new requirements R5.10 to R5.18.
- ADR 0058 (proposed).
- No change to the conversion schema or the frozen record, and no radio facts.
