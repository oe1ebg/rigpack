## MODIFIED Requirements

### Requirement: R10.1 Transport traits for streams and packets
`rigpack-io` SHALL have transport traits for byte streams and for packets. They take typed control values and only vendor requests that the gate created. No API takes the raw fields of a control transfer. See ADR 0015 and invariant 1 of [docs/SAFETY.md](../../../docs/SAFETY.md).

Tests: crates/rigpack-io/src/tests/fake.rs, crates/rigpack-io/src/tests/usb.rs, crates/rigpack-io/tests/integration/main.rs, crates/rigpack-io/tests/integration/usb_bridge.rs

#### Scenario: A control is applied on both kinds of transport
- **WHEN** a control is applied to the fake byte-stream transport and to the fake packet transport
- **THEN** each fake applies and records it

#### Scenario: A vendor request reaches the fake USB device only as the gate created it
- **WHEN** a vendor request goes to the fake USB device
- **THEN** only a request that the gate created reaches it, with exactly the gated fields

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

## ADDED Requirements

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
