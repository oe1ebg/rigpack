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

### Requirement: R10.16 Every declaration hook must match the dictionary
Before any line opens, also in a dry run, the driver SHALL compare each declaration hook of the pack with its section of `GatePack::PROTOCOL`, in both directions, for the identity of the run. A difference, or a dictionary that does not load, SHALL end the run with a `pack` error that names the section, with no line opened, no backup saved and no frame sent.

The `model_access` row SHALL also compare the model status that the hook returns with the status that the pack's version dictionary gives for the same model, taken from `DriverPack::spec()` (ADR 0056). The order is verified, then unverified, then unknown. A hook whose status is better than the declared one SHALL end the run in the same way, with a `pack` error that names `model_access`. A hook whose status is equal or worse SHALL NOT be refused for the status.

Tests: crates/rigpack-io/src/tests/declaration_hooks.rs, crates/rigpack-io/src/tests/declaration_hooks_packets.rs, crates/rigpack-io/src/driver/access_tests.rs, crates/rigpack-io/tests/integration/model_access.rs

#### Scenario: Every declaration section is compared in full
- **WHEN** the driver checks a pack
- **THEN** it compares the sections `radio_owned`, `minimum_firmware`, `readback`, `generated`, `request_write`, `operator_values`, `live_set`, `variant_set`, `model_compatibility`, `restore` and `model_access`, with one check

#### Scenario: A hook that the pack leaves at its default is refused
- **WHEN** a pack whose dictionary declares a section, for example `radio_owned`, does not implement the hook of that section and a write runs, live or as a dry run
- **THEN** the run ends with a `pack` error that names the section, no line opens, no backup is saved and no frame is sent

#### Scenario: A hook that differs from the dictionary is refused
- **WHEN** a hook returns an extra entry, a changed part, or leaves out an entry that the dictionary declares
- **THEN** the run is refused in the same way

#### Scenario: A hook with a declaration where the dictionary has none is refused
- **WHEN** a hook returns a declaration and the dictionary has no such section
- **THEN** the run is refused in the same way

#### Scenario: A hook that allows more or less than the dictionary is refused
- **WHEN** the dictionary forbids the write to a model and the `model_access` hook allows it, or the hook forbids a read or a write that the dictionary allows, and a write runs, live or as a dry run
- **THEN** the run ends with a `pack` error that names `model_access`, no line opens, the backup folder is not touched and no frame is sent

#### Scenario: A hook with a better status than the dictionary is refused
- **WHEN** the `model_access` hook returns verified for a model that the version dictionary lists without `verified: true`, or verified or unverified for a model that the dictionary does not list, and a write runs, with or without the allow-unverified flag, live or as a dry run
- **THEN** the run ends with a `pack` error that names `model_access`, no line opens, the backup folder is not touched and no frame is sent

#### Scenario: A hook with the declared status or a worse one is not refused for the status
- **WHEN** the `model_access` hook returns the status of the version dictionary, or a worse one
- **THEN** the check does not refuse the run for the status, and an unverified model still needs the allow-unverified flag and an unknown model is still refused

#### Scenario: A restore or a live set with a differing hook is refused
- **WHEN** a restore, or a live set, live or as a dry run, uses a pack whose hook differs from its dictionary, or returns a better model status than the version dictionary
- **THEN** the restore's write step, or the live set, ends with a `pack` error that names the section, and no frame is sent

#### Scenario: A protocol text that does not load is refused
- **WHEN** the protocol text of a pack does not load and a write, a restore or a live set runs
- **THEN** the run ends with a `pack` error before any line opens

#### Scenario: The radio's identity differs from the image's
- **WHEN** the hooks match the dictionary for the image's identity and differ for the radio's identity, or return a better model status for the radio's model than the dictionary
- **THEN** the run ends with a `pack` error after the backup read and before the backup is saved

#### Scenario: A matching pack runs as before
- **WHEN** every hook equals its section of the dictionary
- **THEN** the gate, the image policy, the merge, the dry-run plan and its digest, the report and the read-back are those of a pack without the check

### Requirement: R10.17 Nothing turns the declaration check off
No option, binding, client or environment variable SHALL turn the declaration check of R10.16 off, and no test-only switch SHALL turn it off in a product build. A test double SHALL pass the check because its protocol text matches its hooks.

Tests: crates/rigpack-io/src/tests/declaration_hooks.rs, crates/rigpack-io/src/tests/owned_hook.rs

#### Scenario: The check has no switch
- **WHEN** the driver options, the CLI, the MCP server and the Python and wasm bindings are searched for an option that skips the check
- **THEN** none exists, and a double whose hook differs from its protocol text is refused in a dry run and in a live run

### Requirement: R10.18 A radio-owned marker position is set only by resolve
Only `RadioOwned::resolve(spec)` SHALL set the resolved position of a radio-owned marker, from the spec that the pack passes; the driver does not check which spec that is. The position SHALL be private to rigpack-proto: code outside the crate can read a marker but not set its position or change a resolved marker's parts, and a marker built outside the crate has no position. See docs/SAFETY.md.

Tests: crates/rigpack-proto/src/tests/preserve.rs, crates/rigpack-io/src/tests/owned_hook.rs

#### Scenario: Resolve sets the position from the spec
- **WHEN** `RadioOwned::resolve` runs against a spec
- **THEN** each marker's position is the region offset plus the field offset, with the field's size, and an undeclared field, a field that is not placed exactly once, a counted region or a value of the wrong size is refused

#### Scenario: Code outside the crate cannot set a position
- **WHEN** code outside rigpack-proto builds or changes a marker
- **THEN** it can read the marker, but it cannot set its position or change a resolved marker's parts, and a marker it builds has no position

#### Scenario: An unresolved marker is refused
- **WHEN** a `radio_owned` hook returns markers that were built in code without `resolve`
- **THEN** the driver check ends the run with a `pack` error that names `radio_owned`, before any line opens, in a dry run and in a live run, with no backup saved and no frame sent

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

### Requirement: R10.20 The declaration check runs at every entry of a write
The declaration check of R10.16 SHALL run for a write, a restore's write step and a live set of the driver, and again before the backup is saved when the radio's identity differs from the image's.

Tests: crates/rigpack-io/src/tests/owned_hook.rs, crates/rigpack-io/tests/integration/owned_hook.rs, crates/rigpack-io/tests/integration/model_access.rs, crates/rigpack-io/src/driver/restore_tests.rs, crates/rigpack-cli/tests/integration/radio.rs

#### Scenario: The check runs at every entry of a write
- **WHEN** a write, a restore's write step or a live set runs
- **THEN** the check runs before any line opens
- **AND** it runs again before the backup is saved when the radio's identity differs from the image's

#### Scenario: Other sessions are not checked
- **WHEN** a read in any mode, an identify, a live get or a subscription runs, or a caller runs a session with the public `run_session`
- **THEN** the declaration check does not run

### Requirement: R10.21 The declaration check covers every part of a declaration
The declaration check of R10.16 SHALL cover every part of every declaration section, except the layout of `Readback`, the resolved marker position and the frame layouts that an operator slot and a `request_write` declaration resolve their fields against.

Tests: crates/rigpack-proto/src/tests/preserve.rs, crates/rigpack-proto/src/tests/readback.rs, crates/rigpack-proto/src/tests/operator_value.rs, crates/rigpack-proto/src/tests/request_write.rs, packs/toypacket/src/radio_tests.rs

#### Scenario: The compare covers every part
- **WHEN** a hook differs from its section of the dictionary in any part of a declaration, other than the parts that this requirement excepts
- **THEN** the run is refused with a `pack` error that names the section

#### Scenario: The excepted parts are not compared
- **WHEN** a hook differs from the dictionary only in the layout of `Readback`, in the resolved marker position or in the frame layouts of an operator slot or of a `request_write` declaration,
- **THEN** the check does not refuse the run for that difference

### Requirement: R10.22 An accepted answer narrows a read-path session bound
An accepted answer that announces a value for a named bound SHALL narrow that bound for the rest of the read session (ADR 0055).

Tests: crates/rigpack-proto/src/tests/prepared_read.rs, crates/rigpack-io/src/tests/driver.rs, crates/rigpack-io/src/driver/unlock_tests.rs, crates/rigpack-io/src/driver/restore_tests.rs, packs/toyclone/src/tests.rs, crates/rigpack-io/tests/integration/answer_bound.rs, crates/rigpack-io/tests/integration/prepared_read.rs

#### Scenario: An answer narrows the bound
- **WHEN** a read session with the static bound N receives an accepted answer that announces M below N, and a block read that ends beyond M follows
- **THEN** the session ends with `gate-refused` (`BoundExceeded` on that bound) and the frame is not sent, while a block read that ends at M is sent

#### Scenario: An answer never widens a bound
- **WHEN** an accepted answer announces a value above the bound in force, or names a bound that the static session lacks
- **THEN** the gate admits and refuses the same frames as before and the session goes on

#### Scenario: A second announcement only narrows
- **WHEN** a second answer announces a larger value than the first
- **THEN** the bound stays at the first value

#### Scenario: Two announcements in one receive keep the smaller value
- **WHEN** a machine reports the same bound twice before the session core takes the report, in either order
- **THEN** the taken report holds the smaller value

#### Scenario: The narrowed bound gates the rest of the batch
- **WHEN** an answer that announces a bound arrives in one batch with the next frames of the machine
- **THEN** the narrowed bound also gates the rest of that batch

#### Scenario: Identify and the restart probe keep the empty-session gate
- **WHEN** the machine of an identify session or of a restore restart probe reports an answer bound
- **THEN** the rebuilt gate is the read-path gate of the empty session again, never the pack's normal read gate, and a block read is refused with `gate-refused` and is not sent

#### Scenario: Only a read-path session narrows
- **WHEN** the machine of a rate-search probe session or of a write path reports an answer bound
- **THEN** the gate admits and refuses the same frames as without the report

#### Scenario: The narrowing lasts for one session
- **WHEN** a session narrowed a bound and the next read session of the run starts
- **THEN** the next session runs behind the pack's static session, and an unlocking session still admits its re-lock frame after a narrowing

#### Scenario: The narrowed gate keeps the session inputs
- **WHEN** the gate is rebuilt after an answer
- **THEN** it keeps the target, the opt-ins (including the extra read-only opt-in), the subscriptions and the per-run secret marker of that session, and only the pack's compiled code (`PreparedHooks::size_bound`, default none) names the bound

#### Scenario: The prepared read reports its size
- **WHEN** the hooks of a prepared read name a bound and the prepare answer is accepted
- **THEN** the machine reports the size under that bound once; with no bound named, or with a refused answer or a size outside the limits, it reports nothing

#### Scenario: The write path is unchanged
- **WHEN** a write-path machine reports an answer bound
- **THEN** the write gate admits the same frames as before, and only the pack's `announced` hook narrows a write-path bound

### Requirement: R10.23 An uncertain enter outcome sends the leave frame
When a session ends in mode entering and the core handed a machine frame to the link in that mode, it SHALL send the declared leave frame exactly once by the leave path, else none. It SHALL never retry it or reopen a link. The error code SHALL stay. No binding, client or run-time option SHALL enable, disable or widen this. See docs/SAFETY.md.

Tests: crates/rigpack-io/src/driver/leave_tests.rs, crates/rigpack-io/src/driver/side_read_tests.rs, crates/rigpack-proto/src/tests/prepared_read.rs

#### Scenario: A lost enter answer sends one leave frame
- **WHEN** the enter frame was handed to the link and its answer times out
- **THEN** one leave frame is sent on the read path, with the timeout of the leave step; the error stays `timeout` and the outcome is recorded in the leave member

#### Scenario: A machine failure, a disconnect or an interrupt while entering
- **WHEN** the link fails the send of the enter frame, the enter answer fails its check, the link disconnects while the answer is awaited, or an interrupt is taken while the mode is entering
- **THEN** the core hands one leave frame to the same link (unsent when the link stays gone) and the error stays as it was

#### Scenario: An unsent enter frame gets no leave frame
- **WHEN** the gate refuses the enter frame, or the session ends before the enter frame is handed to the link
- **THEN** no leave frame is sent and the error is the gate refusal or the earlier failure

#### Scenario: The gate checks the leave frame
- **WHEN** the gate of the read path refuses the leave frame after an uncertain enter outcome
- **THEN** the leave outcome is refused, no bytes are sent and the first error stays

#### Scenario: No subscribe and no cancel while entering
- **WHEN** the mode is entering
- **THEN** the core starts no subscribe frame and sends no cancel frame, and the leave frame is not retried
