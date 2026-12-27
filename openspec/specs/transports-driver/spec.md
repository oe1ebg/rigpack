# transports-driver Specification

## Purpose

The transports and the driver of `rigpack-io` (SPEC R10): the transport traits and their implementations, and the write rules that the driver enforces. See [docs/SAFETY.md](../../../docs/SAFETY.md) for the invariants and the error codes.

## Requirements

### Requirement: R10.1 Transport traits for streams and packets
`rigpack-io` SHALL have transport traits for byte streams and for packets. They take typed control values and only vendor requests that the gate created. No API takes the raw fields of a control transfer. See ADR 0015 and invariant 1 of [docs/SAFETY.md](../../../docs/SAFETY.md).

Tests: crates/rigpack-io/src/tests/fake.rs, crates/rigpack-io/src/tests/usb.rs, crates/rigpack-io/tests/integration/main.rs, crates/rigpack-io/tests/integration/usb_bridge.rs

#### Scenario: A control is applied on both kinds of transport
- **WHEN** a control is applied to the fake byte-stream transport and to the fake packet transport
- **THEN** each fake applies and records it

#### Scenario: A vendor request reaches the fake USB device only as the gate created it
- **WHEN** a vendor request goes to the fake USB device
- **THEN** only a request that the gate created reaches it, with exactly the gated fields

### Requirement: R10.2 Serial transport
`rigpack-io` SHALL implement a serial transport.

Tests: crates/rigpack-io/src/tests/serial.rs

#### Scenario: The serial transport sends a gated frame
- **WHEN** the serial transport sends a gated frame over a test double of a serial port
- **THEN** the port receives exactly the bytes of that frame, once

### Requirement: R10.3 USB bulk transport behind a feature
`rigpack-io` SHALL implement a USB bulk transport behind a feature. See [ADR 0013](../../../docs/adr/0013-usb-transport.md).

Tests: crates/rigpack-io/src/tests/usb.rs, crates/rigpack-io/tests/integration/usb.rs

#### Scenario: The USB transport is built only with its feature
- **WHEN** `rigpack-io` is built without the `usb` feature
- **THEN** the build has no USB bulk transport

#### Scenario: A gated frame is one bulk transfer
- **WHEN** the USB transport, built with the `usb` feature, sends a frame of the `toyclone` gate over the fake USB backend
- **THEN** the frame goes out as one OUT transfer on the declared endpoint

### Requirement: R10.4 Fake transport with a virtual clock
`rigpack-io` SHALL implement a fake transport with a virtual clock.

Tests: crates/rigpack-io/src/tests/fake.rs, crates/rigpack-io/tests/integration/timing.rs

#### Scenario: A wait without an answer ends at its deadline
- **WHEN** a session waits on the fake transport and the fake radio does not answer
- **THEN** the wait ends at its deadline on the virtual clock, without real time passing

### Requirement: R10.5 Transcript record and replay
`rigpack-io` SHALL implement transcript record and replay.

Tests: crates/rigpack-io/src/tests/transcript.rs, crates/rigpack-io/src/tests/capture.rs, crates/rigpack-io/tests/integration/driver.rs

#### Scenario: A recorded transcript replays
- **WHEN** a transcript of a `toyclone` session is recorded, saved, loaded and replayed through a fake transport
- **THEN** the replay gives the recorded frames

### Requirement: R10.6 Error injection
`rigpack-io` SHALL implement error injection.

Tests: crates/rigpack-io/src/tests/fake.rs, crates/rigpack-io/tests/integration/main.rs

#### Scenario: An injected error ends the run
- **WHEN** an error is injected at a block send of a `toyclone` sequence on the fake transport
- **THEN** the run ends with the reason of the injected error

### Requirement: R10.7 Dry run by default
The driver SHALL enforce dry run by default. See invariant 3 of [docs/SAFETY.md](../../../docs/SAFETY.md).

Tests: crates/rigpack-io/src/tests/driver.rs, crates/rigpack-io/tests/integration/ble_driver.rs

#### Scenario: A write without the live flag sends nothing
- **WHEN** a write to the fake `toyclone` radio runs without the live flag
- **THEN** nothing is sent to the fake radio

### Requirement: R10.8 A live write needs an explicit flag
The driver SHALL enforce that a live write needs an explicit flag.

Tests: crates/rigpack-io/src/tests/driver.rs, crates/rigpack-cli/tests/integration/radio.rs

#### Scenario: Without the explicit flag no write frame is sent
- **WHEN** a write to the fake `toyclone` radio is started without the explicit live flag
- **THEN** no write frame reaches the fake radio

### Requirement: R10.9 Full backup before every write
The driver SHALL enforce a full backup read before every write. See invariants 4 and 5 of [docs/SAFETY.md](../../../docs/SAFETY.md).

Tests: crates/rigpack-io/src/tests/driver.rs, crates/rigpack-io/tests/integration/driver.rs

#### Scenario: A live write first reads the full backup
- **WHEN** a live write to the fake `toyclone` radio runs
- **THEN** the driver reads the full image as a backup before the first write frame

### Requirement: R10.10 Backup in the named or the default backup folder
The driver SHALL store the backup in the folder the user names or in the product's default backup folder. See [ADR 0022](../../../docs/adr/0022-default-backup-folder-for-live-writes-and-reads.md).

Tests: crates/rigpack-io/src/tests/backup_dir.rs, crates/rigpack-cli/src/backup_dir_tests.rs, crates/rigpack-cli/tests/integration/radio.rs

#### Scenario: Without a named folder the default backup folder is used
- **WHEN** a live write to the fake `toyclone` radio names no backup folder
- **THEN** the backup is stored in the product's default backup folder

#### Scenario: A named folder overrides the default
- **WHEN** a live write to the fake `toyclone` radio names a backup folder
- **THEN** the backup is stored in that folder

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

### Requirement: R10.12 Refusal on a mismatch
The driver SHALL refuse a firmware or image-size mismatch, and a model mismatch except for a declared variant pair that the operator confirms for this write (ADR 0027) or a `model_compatibility` pair, written as is or converted. See invariant 6 of docs/SAFETY.md.

Tests: crates/rigpack-io/src/tests/variant.rs, crates/rigpack-io/src/driver/compat_tests.rs, crates/rigpack-io/tests/integration/driver.rs, crates/rigpack-io/tests/integration/variant.rs, crates/rigpack-io/tests/integration/compat.rs

#### Scenario: A model mismatch is refused
- **WHEN** the image is for another model than the fake `toyclone` radio holds
- **THEN** the write is refused

#### Scenario: An image-size mismatch is refused
- **WHEN** the image has another size than the image of the fake `toyclone` radio
- **THEN** the write is refused

#### Scenario: A firmware mismatch is refused
- **WHEN** the image is for another firmware than the fake `toyclone` radio has
- **THEN** the write is refused

#### Scenario: A declared variant difference without the confirmation is refused
- **WHEN** the image and the fake radio differ only in a declared variant field and the operator has not confirmed the difference
- **THEN** the write is refused with `variant-confirmation-required`

#### Scenario: A declared variant difference with the confirmation passes the model check
- **WHEN** the image and the fake radio differ only in a declared variant field and the operator confirms the difference for this write
- **THEN** the model check passes, the backup is saved, and the image is written only if the image policy approves it
- **AND** an image that the policy refuses ends with `policy-refused` before any write frame

#### Scenario: A declared model difference lifts no firmware or image-size refusal
- **WHEN** the models are a confirmed variant pair or a declared `model_compatibility` pair, and the firmware or the image size differs
- **THEN** the write is refused with `firmware-mismatch` or `size-mismatch`

#### Scenario: A declared write_as_is pair is written
- **WHEN** the pack declares the model pair of the image and the fake radio as `write_as_is`
- **THEN** the image is written and the radio's model string is kept

#### Scenario: A declared convert pair is converted and written
- **WHEN** the pack declares the model pair of the image and the fake radio as `convert`
- **THEN** the driver writes the result of the declared conversion rule over the radio's backup

#### Scenario: An undeclared model pair is refused
- **WHEN** the model pair of the image and the fake radio is neither a declared variant difference nor a declared `model_compatibility` pair
- **THEN** the write is refused with `model-mismatch`

### Requirement: R10.13 Read-back and compare after the write
The driver SHALL read the image back after every write and compare it, leaving out only pack-declared volatile ranges, per-bit masks and commit-rewritten ranges, and nothing in a verification read. Any other difference ends with the documented error. See SAFETY invariant 7, ADR 0032 and 0039.

Tests: crates/rigpack-io/src/driver/readback_tests.rs, crates/rigpack-io/src/driver/verification_tests.rs, crates/rigpack-io/tests/integration/driver.rs, crates/rigpack-io/tests/integration/packet_driver.rs

#### Scenario: A read-back difference ends with the documented error
- **WHEN** the fake `toyclone` radio holds a different byte after the write
- **THEN** the run ends with the documented error

#### Scenario: A difference inside a declared mask or rewritten range is tolerated
- **WHEN** the read-back differs only inside a declared mask or a commit-rewritten range
- **THEN** the write succeeds and the report counts the tolerated bytes per declared entry

#### Scenario: A difference outside every declared part ends the run
- **WHEN** the read-back differs outside every volatile range, mask and rewritten range
- **THEN** the run ends with `readback-mismatch`

#### Scenario: A mask tolerates nothing in a verification read
- **WHEN** a byte that a declared verification read replaces differs from the approved image, and a declared mask covers the difference
- **THEN** the run ends with `readback-mismatch`

### Requirement: R10.14 Each rule has a test with the fake radios
Each write rule of the driver SHALL have a test with the fake radios.

Tests: crates/rigpack-io/src/tests/driver.rs, crates/rigpack-io/tests/integration/driver.rs

#### Scenario: The driver scenarios run over the fake radios
- **WHEN** the driver tests of `rigpack-io` run
- **THEN** every write rule of R10.7 to R10.13 is checked by at least one test against a fake radio

### Requirement: R10.15 Bluetooth transports
`rigpack-io` SHALL have a GATT transport (ADR 0037) and `rigpack-js` a Web Bluetooth one (ADR 0038). Both write only slices of a gated frame, at most the MTU minus 3 bytes, and no other bytes. Open refuses, before any write, a missing declared layout or a known MTU below the minimum. See docs/SAFETY.md.

Tests: crates/rigpack-io/src/tests/ble.rs, crates/rigpack-io/tests/integration/ble.rs, packages/rigpack-js/tests/unit/webbluetooth.test.ts, packages/rigpack-js/tests/integration/bluetooth.test.ts

#### Scenario: The slices joined are the gated frame
- **WHEN** a gated frame of `toypacket` goes out over the fake GATT backend of its Bluetooth variant
- **THEN** every slice has at most the MTU minus 3 bytes and the slices joined equal the gated frame

#### Scenario: An MTU below the declared minimum is refused at open
- **WHEN** the fake backend of the Bluetooth variant of `toypacket` has an MTU below the declared minimum
- **THEN** the open is refused and nothing is written

#### Scenario: Web Bluetooth checks the MTU value of the host
- **WHEN** the host passes `rigpack-js` an `mtu` below the declared minimum
- **THEN** the open is refused before the device is connected
- **AND** without an `mtu` the transport uses the declared minimum

### Requirement: R10.16 The radio-owned hook must match the dictionary
Before any line opens, the write driver SHALL compare `DriverPack::radio_owned()` with the `radio_owned` section of `GatePack::PROTOCOL`, also in a dry run and a restore. A difference SHALL end the run with a `pack` error.

Tests: crates/rigpack-io/src/tests/owned_hook.rs, crates/rigpack-io/tests/integration/owned_hook.rs, crates/rigpack-io/src/driver/restore_tests.rs, crates/rigpack-cli/tests/integration/radio.rs, crates/rigpack-proto/src/tests/preserve.rs

#### Scenario: A hook that the pack leaves empty is refused
- **WHEN** a pack whose dictionary declares `radio_owned` does not implement `radio_owned()` and a write runs, live or as a dry run
- **THEN** the run ends with a `pack` error that names `radio_owned`, no line opens, no backup is saved and no frame is sent

#### Scenario: A hook that differs from the dictionary is refused
- **WHEN** the hook returns an extra set or part, a changed mask or marker, or leaves out a set or a write kind that the dictionary declares
- **THEN** the run is refused in the same way

#### Scenario: A hook with a declaration where the dictionary has none is refused
- **WHEN** the hook returns a declaration and the dictionary has no `radio_owned` section
- **THEN** the run is refused in the same way

#### Scenario: A restore with a differing hook is refused
- **WHEN** a restore, live or as a dry run, uses a pack whose hook differs from its dictionary
- **THEN** the write step ends with an error that names `radio_owned` and no write frame is sent

#### Scenario: A matching hook writes as before
- **WHEN** the hook equals the dictionary except for the resolved marker positions
- **THEN** the gate, the image policy, the merge, the dry-run plan and its digest, the report and the read-back are those of a pack without the check

### Requirement: R10.19 An ending that drops the machine's unsent leave frame sends the leave frame
When a session ends in mode leaving or left, the machine's own leave frame was never handed to the link and the ending drops it from the machine's batch, the session core SHALL send the declared leave frame once by the existing leave path. The error code SHALL stay as it was. See docs/SAFETY.md.

Tests: crates/rigpack-io/src/driver/leave_tests.rs, crates/rigpack-io/src/driver/unlock_tests.rs, crates/rigpack-io/src/driver/subscription_tests.rs, crates/rigpack-io/tests/integration/leave.rs

#### Scenario: An interrupt at the last progress still sends the leave frame
- **WHEN** a machine returns its last progress and its own leave frame in one batch with its mode leaving, and the interrupt is taken at that progress
- **THEN** exactly one leave frame is sent and the error is `interrupted` with a leave outcome

#### Scenario: A leave frame that was sent gets no second one
- **WHEN** the machine's own leave frame was handed to the link and its answer is missing or the link failed the send
- **THEN** the core sends no leave frame of its own

#### Scenario: A held-back re-lock goes first
- **WHEN** the batch with the machine's own leave frame is held back for a declared re-lock and the session ends before it is sent
- **THEN** the re-lock frame is sent once, then one leave frame, in that order

#### Scenario: A mode that was never left by a frame is unchanged
- **WHEN** the mode is leaving or left and the machine's batch never held a leave frame
- **THEN** the core sends no leave frame

### Requirement: R10.22 An accepted answer narrows a read-path session bound
On a read path, when the machine reports that an answer it accepted announces a value for a named session bound, the session core SHALL rebuild the gate of that session from the pack's static session with that bound set to the smaller of the bound in force and the value, and SHALL gate every later frame of the session, the rest of the same batch included, with it. An answer SHALL never raise or add a bound: a larger value leaves the bound in force and the session goes on, a bound that the static session lacks is not added, and a second value only narrows. The narrowing SHALL last for one read session and SHALL keep the target, the opt-ins, the subscriptions and the per-run secret marker of that session. The pack's compiled code alone names the bound (`PreparedHooks::size_bound`, default none), and the write-path `announced` rule stays as it is. See docs/SAFETY.md and ADR 0054.

Tests: crates/rigpack-proto/src/tests/prepared_read.rs, crates/rigpack-io/src/tests/driver.rs, packs/toyclone/src/tests.rs, crates/rigpack-io/tests/integration/answer_bound.rs, crates/rigpack-io/tests/integration/prepared_read.rs

#### Scenario: An answer narrows the bound
- **WHEN** a read session with the static bound N receives an accepted answer that announces M below N, and a block read that ends beyond M follows
- **THEN** the session ends with `gate-refused` (`BoundExceeded` on that bound) and the frame is not sent, while a block read that ends at M is sent

#### Scenario: An answer never widens a bound
- **WHEN** an accepted answer announces a value above the bound in force, or names a bound that the static session lacks
- **THEN** the gate admits and refuses the same frames as before and the session goes on

#### Scenario: A second announcement only narrows
- **WHEN** a second answer announces a larger value than the first
- **THEN** the bound stays at the first value

#### Scenario: The narrowing lasts for one session
- **WHEN** a session narrowed a bound and the next read session of the run starts
- **THEN** the next session runs behind the pack's static session, and an unlocking session still admits its re-lock frame after a narrowing

#### Scenario: The prepared read reports its size
- **WHEN** the hooks of a prepared read name a bound and the prepare answer is accepted
- **THEN** the machine reports the size under that bound once; with no bound named, or with a refused answer or a size outside the limits, it reports nothing

#### Scenario: The write path is unchanged
- **WHEN** a write-path machine reports an answer bound
- **THEN** the write gate admits the same frames as before, and only the pack's `announced` hook narrows a write-path bound
