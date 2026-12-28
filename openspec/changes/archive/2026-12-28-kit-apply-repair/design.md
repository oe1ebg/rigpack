# Design

The decisions are in the amendment of 2026-12-28 of [ADR 0053](../../../docs/adr/0053-configuration-over-a-base-image.md). This change does not restate them.

- The edit engine tracks the origin of each entry (the origin map). The batch check, the secrets and `channels_delete` use that one map. No code matches an entry by place.
- Apply runs the deletes and adds first. It then compares the values of the configuration with the document that they left. So a reference in the configuration is read in the numbering of the result.
- Secret matching runs in order: same identity with equal non-secret values, one unclaimed base entry with equal values, the only changed entry of a table by position. Anything else is refused. The error holds the path and no value.
- A member list has its own rule (R20.9) because its members have no identity.
- The property test uses a seeded generator inside the test. It adds no dependency.
