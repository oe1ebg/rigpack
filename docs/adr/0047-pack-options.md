# 0047. Pack options for export and import

**Status:** proposed
**Date:** 2026-12-18

## Context

A file can hold values whose meaning depends on something the file does not say, so the caller has to choose. The
`Format` and `Pack` interfaces of ADR 0008 had no way to pass such a choice to export and import. ADR 0014 defines the
binding API that the shells share.

## Decision drivers

- A schema of `spec/schema/` is frozen: a change needs the owner's approval.
- A choice is defined once, and the kit refuses a wrong one before a format runs.
- Without a choice, every result stays byte-identical.

## Considered options

1. The pack declares its options in code, through the `Pack` trait.
2. The options are an entry of a pack dictionary. This changes a frozen schema.
3. Each shell passes free values to the format. Nothing checks them.

## Decision

Option 1. `Pack::options` returns a static list: name, allowed values, default and description. The list is not in the
pack descriptor, and a document does not save the chosen values. `Kit` checks the values against the pack that owns the
file or document and fills in the defaults. `Format::export_with_options` and `ImportOptions::options` give the format
one value per declared option. The binding dictionary gets one optional `options` argument for `export` and `build`; its
schema already allows it, and its version does not change.

## Consequences

- A shell learns the allowed values from the refusal message. Discovery through the descriptor needs a change of
  `pack.schema.json`.
- The caller gives the same values again on import.
- `convert`, edits and radio read or write take no options. They use the defaults.
