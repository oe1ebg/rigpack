## MODIFIED Requirements

### Requirement: R10.11 The backup folder must accept files
The driver SHALL refuse a backup folder that does not accept a file, before any transport or frame, for every host of the session core and every run that stores a backup, with the code `backup-dir-missing`. See invariant 4 of [docs/SAFETY.md](../../../docs/SAFETY.md).

Tests: crates/rigpack-io/src/tests/driver.rs, crates/rigpack-io/tests/integration/driver.rs, crates/rigpack-cli/src/backup_dir_tests.rs, crates/rigpack-cli/tests/integration/radio.rs

#### Scenario: A backup folder that does not accept files, with no shell
- **WHEN** a live write through the native driver to the fake `toyclone` radio has a backup folder that does not accept files
- **THEN** the run ends with `backup-dir-missing`, the opener is never called and no frame is sent

#### Scenario: The CLI proves the folder
- **WHEN** a CLI live write has a backup folder that exists and accepts no file
- **THEN** the write fails before any port is opened, and the message names the folder and `--backup-dir`

#### Scenario: A folder that exists and is read-only
- **WHEN** a live set, a restore or a read that stores a backup has a read-only backup folder
- **THEN** the run ends with `backup-dir-missing` before any open or frame

#### Scenario: A missing folder
- **WHEN** a live write has a backup folder that does not exist
- **THEN** the run ends with `backup-dir-missing` before any open, as before

#### Scenario: What the refusal says
- **WHEN** the backup folder is missing, or it exists and a probe file cannot be written in it and removed again
- **THEN** the run ends with `backup-dir-missing`, and the message names the folder and says that it is missing or does not accept files
