## Why

Issue 517. Two faults in the edit functions.

1. A position or id table whose record a layout stores in more than one region (for example a home record with one entry) takes the smallest count of all these regions when the table path selects none of them. The channel list is then limited to 1.
2. `settings_get` and `settings_set` compare the `doc_key` of a field with the bare name of the setting. A field with the doc_key `settings.level` and a setting in a group (`audio.level`) are not found.

## What changes

- The kit takes the capacity of a list from the list's own place only. When the table path selects none of several places, the list has no capacity from the file, and `channels_get` and `channel_lists` report none. The build still refuses a list that does not fit.
- The loader accepts `capacity` on such a list, and the declared number is the limit. It still refuses `capacity` on a slot table and on a list with one place or a place that its path selects. ADR 0056 supersedes the part of ADR 0046 D2 that refuses `capacity` on every list with a stored count.
- A setting is named by its path below `settings`. The doc_keys `settings.level` and `level` name `level`; `settings.audio.level` names `audio.level`. References, side effects, conditions, read-only and derived rules apply to it, and the loader accepts such a doc_key on a reference field. Paths in results and findings carry `settings.` once.
- R21.6 is modified; R21.7, R21.8 and R21.9 are added.

## Impact

No schema version changes and no dependency is added. A pack that loads today loads unchanged. A list whose several places had different counts has no capacity from the file any more.

Out of scope: the conformance edit cases of the synthetic packs for both faults (the generator of toypacket is outside this change's paths).
