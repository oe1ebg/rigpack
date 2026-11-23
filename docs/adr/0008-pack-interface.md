# 8. The pack interface: a Spec value per pack and small traits

**Status:** accepted; the K2 extension of `Pack` is superseded by [ADR 0014](0014-driver-pack-trait-and-rule-order.md)
**Date:** 2026-11-10

## Context

ADR 0003 decided that packs are Rust crates linked at compile time. This ADR decides the trait split. The seeded jayt code reads one global spec (`spec()`, built from fixed file names) everywhere. The kit must serve several packs in one binary, and each pack has its own spec.

## Decision drivers

- No public API may take a spec, a dictionary or an allowlist at run time (ADR 0003, SPEC R7).
- The codec stays generic: a pack adds only what data cannot say.
- The same traits must later carry machines, gate matchers and write policies (K2) without breaking K1 packs.

## Considered options

1. Keep a global spec and switch it per pack.
2. One large `Pack` trait with every hook.
3. A `Spec` value per pack, a small `Pack` trait, and separate traits for formats, field types and check rules. Each hook has a default where one makes sense.

## Decision

Option 3:

- **`rigpack_spec::Spec`** is built once per pack from embedded files. The only constructor takes `&'static [(&'static str, &'static str)]` (file name and content), validates against the kit schemas, and is called through the macro `rigpack_spec::embed_spec!`, which uses `include_str!`. The pack keeps it in a `OnceLock`. Every codec function takes `&Spec`.
- **`Pack`**: `id()`, `display_name()`, `spec() -> &'static Spec`, `formats() -> &'static [&'static dyn Format]`, `field_types()` (default empty), `check_rules()` (default empty). K2 adds `machines()`, `matchers()` and `write_policy()` with defaults, so K1 packs keep compiling. *(This part is superseded by [ADR 0014](0014-driver-pack-trait-and-rule-order.md): the driver pack trait `DriverPack: GatePack` in `rigpack-proto` carries this; `Pack` is not extended.)*
- **`Format`**: `key()`, `detect(&[u8]) -> Option<Detected>`, `parse(&Spec, &[u8]) -> Result<Parsed>`, `build(&Spec, &Parsed) -> Result<Vec<u8>>`, and `regions(&Spec, &[u8]) -> Result<Vec<Region>>`. *(Changed by issue 26: `parse` takes the caller's `Detected`, `build` has a default, and `parse`, `build` and `import` take no `&Spec`; see docs/PACKS.md.)* The default of `regions` returns the regions of the spec. A format with run-time regions overrides it.
- **`FieldType`**: `name()`, `decode(&Field, &[u8]) -> Result<Value>`, `encode(&Field, &Value, &mut [u8]) -> Result<()>`. The codec looks up a field type that is not built in by name, in the pack's list. The spec check fails on a type that no pack registers.
- **`CheckRule`**: `code()`, `run(&Ctx) -> Vec<Finding>`.
- **`Kit`** is built from a static slice of packs (`Kit::new(&[&TOYCLONE])`). Detection asks each pack's formats in order. Two packs with the same id are a build error in the test product's tests.

## Consequences

- Good: several packs in one binary, no global state, and a run-time spec is impossible through the public API.
- Bad: every seeded function gets a `&Spec` parameter. This is a mechanical change to most of the seeded code.
- Follow-ups: K2 extends `Pack` with defaulted methods. `docs/PACKS.md` describes the traits once they exist. *(This part is superseded by [ADR 0014](0014-driver-pack-trait-and-rule-order.md): the driver pack trait `DriverPack: GatePack` in `rigpack-proto` carries this; `Pack` is not extended.)*
