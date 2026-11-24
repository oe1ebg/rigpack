# 0019. CLI product entry and a subcommand extension point

**Status:** proposed
**Date:** 2026-11-24

## Context

`rigpack-cli` is a library (SPEC R13). A product, a binary crate that lists its packs, passes one static value to it and
gets a command line. The product also needs to add subcommands of its own, and a pack may need to add some. The
extension point is a public trait, so what it exposes is hard to change later. A second consumer is coming: the MCP shell
(part 5c) declares tools that a pack supplies, with arguments that need the same description.

## Decision drivers

- A product or a pack that adds a subcommand should not depend on the version of the command line parser.
- The same description should serve the CLI and, later, the MCP tools of a pack (R13, R14).
- Nothing is loaded at run time (R7): the extension is a value that the product compiles in.
- A name clash must not be silent: a pack must not shadow `check` or `write`.
- The owner decided to keep the parser's types out of the public API.

## Considered options

1. **A kit-owned argument description.** The trait gives a `CommandSpec` (name, help, arguments with name, kind
   flag/option/positional, value type, required, repeatable, help). `rigpack-cli` maps it to `clap` internally and hands
   `run` a rigpack-owned `Values`. The MCP shell can read the same description.
2. **`clap` types in the trait** (`clap::Command` and `clap::ArgMatches`). Less code and the full power of `clap`, but
   every pack and product depends on `clap`'s API and its major version. Rejected.
3. **A product-side parser that delegates.** The extension gets the raw words after its name and parses them itself.
   The help of the product would not list its arguments, and every extension would write a parser. Rejected.

## Decision

Option 1. The public trait is `Extension: Sync` with `command(&self) -> &CommandSpec` and `run(&self, &mut Call) -> u8`.
`Call` holds the kit, the global `--json` flag, the parsed `Values`, and the two output streams. A `Product` (binary
name, version text, about text, a `&'static Kit`, a static slice of extensions) is built at compile time and passed to
`run(product, args, out, err) -> u8`, which never exits the process. The built-in subcommands use the same
description.

`run` refuses a product at once, before it parses any argument, when an extension has the name of a built-in
subcommand or of another extension, or an argument named `json`, `help`, `version` or `rest`. It returns 2 and names
the clash on stderr.

The exit codes are public constants: 0 ok, 1 failed, 2 usage error or not implemented, 3 written but different,
4 refused.

## Consequences

- No `clap` type is public. Changing the parser later does not change a pack or a product.
- The description is smaller than `clap`'s: no subcommands of an extension, no conflicts between arguments, no value
  enums. An extension checks those itself and returns 2. The description can grow by adding fields.
- `rigpack-cli` has a normal dependency on `clap` (4.6.7, derive feature, owner-approved).
- The MCP shell can reuse `CommandSpec` for pack-declared tools without a parser.
- Status `proposed`: it changes to `accepted` when the owner accepts it.
