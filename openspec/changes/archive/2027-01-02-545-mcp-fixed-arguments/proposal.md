## Why

The input schema of an extension's MCP tool is generated from the whole `CommandSpec`. A product that offers its command over MCP cannot offer a narrower tool: every argument of the command is an argument of the tool.

## What changes

- `Extension` gets the provided method `mcp_fixed`, with an empty list as default. It names arguments of the command that the tool leaves out, each with a fixed value. The public enum `McpFixed` (`Flag`, `Text`, `Texts`) carries the value and is exported next to `McpTier`.
- The tool schema has no property for a fixed argument, and it is not in `required`. A call that names one is an unknown argument. A call runs the command with the fixed values, in the read-only tier and in the dry run and the live run of a write-tier tool.
- The MCP server refuses to serve a product that breaks the rules of ADR 0060.
- R14.7 states this. ADR 0060 (proposed) extends ADR 0021.

## Impact

An `impl Extension` in a product builds unchanged, and its tool schema and calls do not change. The command line does not change. No new dependency, no radio access change.
