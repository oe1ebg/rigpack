## 1. Requirement and decision

- [x] 1.1 Modify R14.7 in the mcp-shell capability
- [x] 1.2 ADR 0060 (proposed) and its line in the ADR index

## 2. Code and tests

- [x] 2.1 `McpFixed` and `Extension::mcp_fixed`, exported from the crate
- [x] 2.2 Schema without the fixed arguments, merge of the fixed values into a call, serve-time rules
- [x] 2.3 Unit tests (read-only tool, write-tier dry run and live run, refused declarations, command line) and a stdio integration test

## 3. Log

- [x] 3.1 Append the line to `openspec/notes.md`
- [x] 3.2 Validate and archive the change
