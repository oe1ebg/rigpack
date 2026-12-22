# The driver refuses a backup folder that accepts no file

## Why

The session core asks the pump a `Folder` step before any `Open`. The native pump answered it with `is_dir()` only. A folder that exists but accepts no file passed, the backup read frames went out, and the run ended later with `backup-io`. The JS pumps already prove the folder with a probe file, and so does the CLI in its own shell. A host without that shell had no proof.

## What changes

- One probe function in rigpack-io, next to the native pump's store, writes and removes a small probe file in an existing folder. The native pump answers the `Folder` step with it.
- The CLI creates a missing folder as before and then calls the same function. It has no second probe.
- The refusal keeps the code `backup-dir-missing`. Its message says that the folder is missing or does not accept files and names the folder.
- R10.11 is MODIFIED: the driver refuses, for every host of the session core and every run that stores a backup, before a transport is opened and before any frame.
- `docs/SAFETY.md` invariant 4 and the check tables say the same.

## Impact

Safety path `crates/rigpack-io/src/driver/**` (owner approved 2026-12-22). No schema, error code or gate rule changes. The native pump probes on every `Folder` step; a dry run without a folder touches no disk.
