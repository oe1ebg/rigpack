# 0057. List capacity from the list's own place, settings named by their path

**Status:** accepted (owner, 2026-12-29)
**Date:** 2026-12-29
**Supersedes:** the part of ADR 0046 D2 that refuses `capacity` on every list with a stored count

## Context

ADR 0046 D2 lets a pack declare `capacity` for a position or id list, and refuses it on every list that a layout stores
with a count: such a list has its capacity already. For a table whose record one layout stores in more than one region
(for example a home record with one entry beside a list of many), the table path can select none of these regions. The
kit then took the smallest count of all regions, so the one entry of the home record limited the channel list to 1. The
loader also refused the pack's own `capacity` as a repair.

The settings edit functions compared the `doc_key` of a field with the bare name of the setting. A field with the
`doc_key` `settings.level` and a setting in a group (`audio.level`) were not found.

## Decision drivers

- The capacity of a list comes from the list's own place or from the pack, never from another list.
- A pack that loads today loads unchanged, and an edit gives the same bytes.
- No schema change and no radio fact in the kit.

## Considered options

1. **Keep the smallest count.** Rejected: it limits a list by another list.
2. **Allow `capacity` on every list with a stored count.** Rejected: a declaration could contradict the count of the
   list's own place.
3. **Take the capacity from the own place only, and allow `capacity` when no place is the own one. Chosen.**

## Decision

Option 3.

- The own place of a table is a place that its path selects. When the path selects none and one place of the record
  is left, that place is the own place. When the path selects none and several places are left, no place is the own one
  unless all of them have the same count.
- A list without an own place has no capacity from the file. `channels_get` and `channel_lists` report none, and an add
  to it is not refused with `table-full`. The build still refuses a list that does not fit: the edit returns an error
  and no bytes.
- The loader accepts `capacity` on such a list, and the declared number is the limit. It still refuses `capacity` on a
  slot table, and on a list with one place or with a place that its path selects.
- A setting is named by its path below `settings`. The `doc_key` `settings.<path>` and the `doc_key` `<path>` name the
  setting `<path>`. When two fields give one name, the field of a record named settings wins, else the first field. The
  loader accepts a reference whose path ends with the whole `doc_key` of its field. Paths in results and findings carry
  the prefix `settings.` once. A record is a settings record unless it is the record of a table, the record of a region with a `count`, a record that a field with a doc_key holds (as `element` or as a union case), or a record inline in one of these. The loader computes the set of the other records once, before its edit-rule checks. The prefix is stripped only for a field of a settings record; any other field keeps its full `doc_key`. The stale tail of a counted list is found by the last segment of the list path.

## Consequences

- A pack whose layout has two places of one record with different counts, and a path that selects none, has no
  capacity from the file any more. It declares `capacity` if it needs a limit.
- Requirements R21.6 to R21.9 state the rules. `docs/PACKS.md` describes them for a pack author.
- ADR 0046 stays as it is, except for the part that this ADR supersedes. No invariant of `docs/SAFETY.md` changes.
