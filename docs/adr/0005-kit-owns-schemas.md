# 5. The kit owns the schemas, products own the radio dictionaries

**Status:** accepted
**Date:** 2026-11-10

## Context

jayt's spec has two layers: Kaitai Struct layouts and JSON dictionaries, validated by JSON Schemas in `spec/schema/`. The kit's codec, gate and shells read the dictionaries, so the schemas are the contract between the kit and every pack.

## Decision drivers

- One definition of the dictionary language for all packs.
- Packs need extension points for radio-specific field types and gate matchers.
- A product must know which schema version its dictionaries follow.

## Considered options

1. Each product keeps its own copy of the schemas.
2. The kit owns the schemas and versions them. Products own their dictionaries and `.ksy` files and name the schema version they follow.

## Decision

Option 2. The kit's schemas live in `spec/schema/` and carry a version. A dictionary names the schema version it follows. A schema change without a version bump fails the spec check. Extension points: a pack may declare extra field types and extra match kinds, and the kit validates that each one is registered by the pack's code.

## Consequences

- Good: one dictionary language. The docs generator and spec check work for every pack.
- Bad: a schema change can break a product. Semver applies: breaking changes are allowed before 1.0 and need a major version after it.
- Follow-ups: the schemas come with the seed in K1: the generalised field, region, document, protocol, findings and binding-API schemas, plus the new pack descriptor and schema-version schemas. The spec check that validates them comes in K1 too.
