# 0041. Freeze the kit schemas for 1.0

**Status:** accepted (owner, 2026-12-09)
**Date:** 2026-12-09

## Context

- The 1.0 row of the SPEC plan reads "schemas frozen for 1.0". SPEC does not say what frozen means, how a frozen
  schema is told from a changed one, or what a change after 1.0 costs.
- The Build handoff rule of SPEC lists what must come back to the owner. A schema change after 1.0 is one of them, so
  every such change stops for the owner's approval.
- ADR 0005 says that the kit owns and versions the schemas and that products own the dictionaries. Each schema has a
  semver version, and a dictionary declares the schema versions it was written for.
- The spec check (`tools/spec_check.py`, `crates/rigpack-spec/src/schema.rs`) applies one compatibility rule. Below
  major 1 a dictionary must declare the same major and the same minor as the kit. From major 1 on it must declare the
  same major and a minor no higher than the kit's.
- The spec check also fails a schema that changed without a version bump, against the pinned table
  `spec/schema/versions.json` (the pinned schema versions and their sha256 digests). It cannot tell an approved change
  from an unapproved one that has a bump.
- Several schema changes are still in flight (issues #300 and #308 to #314). The final versions are not known today, so
  this ADR names none.

## Decision drivers

- A product that targets 1.0 must be able to rely on its dictionaries and on the documents the kit emits.
- The kit must still be able to grow after 1.0 without breaking every product at each addition.
- An unapproved schema change must not reach main, even when it has a version bump.
- The freeze must not depend on numbers that other issues are still changing.
- Nothing changes at run time and no new trailer key is needed (the factory policy is a protected path).

## Considered options

Freeze mechanics:

1. Freeze by convention only (a rule in SPEC, no check).
2. Freeze with a record of each schema (version and digest) and a check against it.

Major version at the freeze:

- **(a)** The frozen versions stay as they are at the freeze commit, so the schemas stay at major 0 after 1.0. Under
  the current compatibility rule an additive change after 1.0 raises the minor, and every existing dictionary then
  fails the check until it is updated. So every change is in effect breaking.
- **(b)** The freeze commit raises every schema to major 1, together with every dictionary and pinned file that
  declares a schema version. Under the current compatibility rule an additive change after 1.0 raises the minor, and
  existing dictionaries stay valid because their minor is no higher than the kit's.
- **(c)** Change the compatibility rule so that major 0 behaves like major 1. This changes the rule of ADR 0005 and
  of the spec check and leaves the version numbers misleading.

## Decision

Option 2 for the mechanics, and option (b) for the major version (**recommended; the owner settles it when accepting
this ADR**).

**What is frozen.** The freeze covers every `*.schema.json` file in the kit schema folder, including a schema added
before the freeze commit. The freeze commit is the last schema change merged before the 1.0 tag. The frozen version
of a schema is its version at that commit, together with its digest. This ADR names no schema version. A schema
change still in flight lands under the pre-1.0 rules, and the freeze is recorded only after the last of them is on
main.

**Major version.** The freeze commit raises every schema to major 1, in the same commit as every dictionary, fixture
and pinned file that declares a schema version. Option (a) is rejected because it makes every additive change
breaking. Option (c) is rejected because it rewrites the compatibility rule. Option (b) keeps the semver rule of
ADR 0005 and the compatibility rule of the spec check unchanged: after major 1 a dictionary declares the same major and
a minor no higher than the kit's.

**Change classes after 1.0.** The owner approves every schema change after 1.0, whatever its class, editorial changes
included, as the Build handoff rule of SPEC requires. A factory run never counts as that approval.

| Class | Meaning | Bump | Compatibility rule |
|---|---|---|---|
| Editorial or no-op | Text, descriptions, formatting. No change to which documents validate. | Patch | Dictionaries stay valid, as the patch is not compared. |
| Additive optional property | A new optional property. Every earlier valid document stays valid and keeps its meaning. | Minor | Dictionaries that declare a lower minor stay valid. Only a dictionary that uses the new property declares the new minor. |
| New definition | A new definition that nothing existing refers to. | Minor | As for an additive property. |
| Breaking | Anything that makes a previously valid document invalid or changes the meaning of a valid one. | Major | Dictionaries of the old major are no longer valid for the kit. |

A breaking change after 1.0 needs a new major version and a superseding or amending ADR.

**How a pack or product learns the frozen versions.** The source is the pinned version and digest table in the schema
folder (`spec/schema/versions.json`). At run time a product reads them from the `spec_version` lookup of the bindings,
the CLI and the MCP server. It reports the kit version, the binding API version, the schema versions and the pack
schema versions. Step 2 adds no separate frozen-version marker: the kit version of the 1.0 tag and the table are
enough. If the owner wants a marker (a frozen flag or the frozen kit version) in the table or in the lookup result, it
is a schema change of the lookup result and belongs to the last pre-1.0 schema change.

**Enforcement.** A check in the unit tier of `tools/ci.sh`, next to the existing spec check or inside it, compares each
kit schema with its frozen record (the digest of the file, kept in a frozen record file in the schema folder). It fails
on a schema that changed, was added or was removed without an updated record entry. It does so also when the version
was bumped, which separates it from the existing "changed without a version bump" check. An approved change updates the
record as follows: the record entry changes in the same commit as the schema, and the record carries an approval line
for that change, naming the owner and the date. The approval line is kept with the frozen record, so no new commit
trailer key is needed and the protected factory policy stays unchanged. The check fails when a record entry changed
without an approval line. The owner settles the form of the approval line when accepting this ADR; the alternative, a
commit trailer, needs a new key in the protected factory policy, which only the owner can add.

**Step 2 work packages.** Step 2 starts only after the owner accepts this ADR and the last pre-1.0 schema change is on
main. Work in a protected path (CI workflows, factory policy) is split out for the owner to sign.

| WP | Scope | Depends on |
|---|---|---|
| WP1 | Freeze record: raise every schema to major 1 with the dictionaries and pinned files (option (b)), write the frozen record file with the digests and the approval line format. | The owner's acceptance of ADR 0041. The in-flight schema issues #300 and #308 to #314 on main. |
| WP2 | Enforcement check and its tests: the unit-tier check against the record, tests for a changed, added and removed schema, a bump without a record update, and a record change without an approval line. | WP1. |
| WP3 | Doc and SPEC updates: SPEC wording of "frozen", the change classes in `docs/DEVELOPMENT.md` and `docs/ARCHITECTURE.md`, the decision log line, ADR 0005 reference. | WP1, WP2. |
| WP4 | Protected paths, for the owner to sign: a CI workflow or factory policy change, if the check needs one (for example a protected-path entry for the record file). | WP2. Split out of WP1 to WP3. |

## Consequences

- A schema change after 1.0 always stops for the owner, and the frozen record is a protected or owner-reviewed path.
- The existing spec check keeps its job (versions and validity). The new check adds the approval.
- With option (b) the kit can add optional properties and definitions after 1.0 with a minor bump and no change to
  existing dictionaries. A breaking change costs a new major and a superseding or amending ADR.
- The freeze commit is large: every dictionary and pinned file that declares a schema version changes with it.
- Until the owner accepts this ADR and the in-flight schema changes are on main, nothing changes: no schema, code or
  test is touched by this ADR.
