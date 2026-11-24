# 0022. Default backup folder for live writes and reads

**Status:** accepted (owner, 2026-11-24)
**Date:** 2026-11-24

## Context

Invariant 4 of `docs/SAFETY.md` made a live write need two things: the live flag and an explicit backup directory
(ADR 0006, 0014, 0017, 0020, 0021). A read without `--backup-dir` saved into a fresh folder of the temporary directory
(ADR 0020), which an operating system may clear. The explicit folder is friction for every live write, and the safety
does not come from the flag: it comes from the full backup that the driver reads and stores before any write frame.
The owner decided that a live write and a read store the backup in the folder the user names or, without one, in a
default backup folder of the product, so the flag becomes an optional override.

## Decision drivers

- G3: a live write is refused before any frame is sent when the backup cannot be stored. That must stay true.
- The CLI, the MCP server and a later UI should behave the same way.
- No new dependency for a task that a few lines of code do (a "directories" crate would be a new dependency).
- A backup must never land in a place that the system clears.
- Invariant 8: nothing at run time widens a gate or selects a pack.

## Considered options

1. **A. A kit default per-user data folder** (chosen): `<data folder of the user>/<Product.name>/backups`, located by
   hand per OS.
2. **B. A folder the product supplies.** Not chosen: every product would repeat the same code and the places would drift.
3. **C. Confirm on first use and store the choice in a configuration file.** Rejected: a prompt breaks scripts and MCP,
   and a configuration file is one more run-time input.
4. **D. The same default for MCP and a later UI** (chosen together with A).
5. **Keep the required flag.** Rejected: friction for every live write, and the safety comes from the backup read itself.

## Decision

- **Invariant 4 reads:** a live write needs the explicit live flag. The full backup is read and stored before any
  write frame, in the folder the user names or, without one, in the product's default backup folder. The folder must
  accept files; otherwise the write is refused before any frame is sent. The backup never goes to a temporary directory.
- **The default folder** is `<data base>/<Product.name>/backups`. The data base: macOS `$HOME/Library/Application
  Support`; other unix `$XDG_DATA_HOME` when it is set, not empty and absolute, else `$HOME/.local/share`; Windows
  `%APPDATA%`. A missing, empty or relative `HOME` or `APPDATA` is an error that names `--backup-dir`; there is no
  fallback and no temporary directory. `Product.name` must be one normal path component.
- **Readiness before any open.** For a live write and for every read the shell resolves the folder, creates it when it
  is missing (mode 0700 on unix for a folder it creates; an existing folder keeps its mode) and writes and removes a
  small probe file. Any failure refuses with exit 4 before the opener is built, naming the folder and `--backup-dir`.
  The driver is unchanged and still gets `Some(existing folder)`; its rule `backup-dir-missing` stays.
- **CLI.** `write --live` needs no `--backup-dir`; `--backup-dir DIR` overrides the default. `--backup-dir` without
  `--live` stays refused. A dry run resolves the folder and names it in the text plan without creating it; its JSON
  result is unchanged. `read` uses the same folder rules.
- **MCP.** `--allow-write` alone enables the write tier with the default folder; `--backup-dir DIR` overrides it. The
  folder is made ready once at start-up; a failure exits 4 before anything is served.
- **Environment.** Only `crates/rigpack-cli/src/backup_dir.rs` reads the process environment, and only `HOME`,
  `XDG_DATA_HOME` and `APPDATA`. Tests inject the data base through a field of `RadioIo`; no option and no environment
  variable selects it. Reading the standard variables that locate the user's folder selects no pack, spec, allowlist,
  gate or transport, so invariant 8 is not touched: nothing a variable holds can widen a gate or add a radio. The
  crate's test that its source holds no `env::var` gets one narrow exemption for this file, and another test pins the
  exact variable set.
- **Retention.** Backups are content-addressed: an equal image is stored once. The kit never deletes a backup.
- **Superseded in part:** the explicit backup-directory wording of ADR 0006, 0014, 0017 and 0020, including the
  temporary-directory fallback of a read in ADR 0020 and its rule that the source holds no `env::var`. The driver rule
  `backup-dir-missing` itself is unchanged. ADR 0021 is still proposed and is updated in place.

## Consequences

- Good: a live write and a read need no folder argument, and the backup survives a reboot.
- Good: the safety is unchanged: no write frame without a stored full backup, and no write when the folder is unusable.
- Good: no new crate; the per-OS rules are a small pure function with an injected lookup, unit tested per OS.
- Bad: the kit now reads three environment variables; a test pins the set and the one file that reads them.
- Bad: backups pile up in the user's data folder. The kit never deletes them; a user clears them by hand.
