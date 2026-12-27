## ADDED Requirements

### Requirement: R13.12 Support report
The CLI shell SHALL have a `report` subcommand that writes one support report file (kit schema `support_report`) from a radio file or from one read-only session. It SHALL hold no secret, private device-info value, frame byte, message text or decoded value. A failed session SHALL still give a report, and the exit code of the error.

Tests: crates/rigpack-cli/tests/integration/report.rs, crates/rigpack-cli/src/report_tests.rs, products/testkit/cli/tests/integration/report.rs

#### Scenario: A report holds what the developer needs
- **WHEN** a report is written
- **THEN** it names the pack id, the pack's spec_version and the kit version, holds the identity and its model status, the public device-info entries (a private entry by its key only), the check findings without their message texts, the content of the undecoded ranges of kind `unknown` whose content is not in their `values_seen` (an image inside a container file included), the frames that no step explains and the exchange log without payload bytes, and `--json` prints the source and the output only

#### Scenario: An unknown range over a secret is withheld
- **WHEN** an unseen range overlaps a secret region or a secret field, also in a list, a sub-record, a union case, a copy of a region or an image inside a container file, or the overlap cannot be told
- **THEN** the report lists the range with `withheld` and without its content

#### Scenario: The user is told to check the report
- **WHEN** a report was written
- **THEN** one line on stderr says that it holds raw bytes of unknown ranges and is to be checked before it is sent

#### Scenario: The input is never overwritten
- **WHEN** the output names the file the report is about, also through a link and also with `--force`
- **THEN** the run is refused and the file is unchanged

#### Scenario: A report of a file follows its schema
- **WHEN** `report` runs on every synthetic fixture file
- **THEN** the report validates against the support report schema, names the pack, the spec version and the kit version, and the `--json` summary holds only the source and the output

#### Scenario: A report of a radio holds the session without bytes
- **WHEN** `report --radio` runs over the fake radio of `toyclone` and of `toypacket`
- **THEN** every frame sent is a read-path frame, the exchange log has one entry per event without payload bytes, the private device-info entries are named by key only, and no secret or private value is in the report, on stdout or on stderr

#### Scenario: A failed session still gives a report
- **WHEN** the radio does not answer during the read
- **THEN** the report is written, holds the error code, the reason and the step, lists exactly the null parts as missing, keeps the exchange up to the failure, and the exit code is the one of the error

#### Scenario: An existing report is kept
- **WHEN** the output file exists and `--force` is not given
- **THEN** the run fails and the file is unchanged

### Requirement: R13.13 Observed packets in the CLI capture
When the radio's USB settings declare an observed IN endpoint, the CLI debug capture SHALL hold each packet collected on that endpoint as a line `<ms> observe <endpoint> <hex>`, in time order with the other events and with the host values and the secret of the run replaced as in a receive. Replay and `capture decode` SHALL skip these lines. Without an observed endpoint the capture SHALL be unchanged.

Tests: crates/rigpack-cli/tests/integration/report.rs, crates/rigpack-io/src/tests/usb.rs

#### Scenario: The capture holds the observed packets
- **WHEN** `read --capture` runs over the fake USB backend with an observed endpoint
- **THEN** the capture holds one `observe` line per observed packet, and without the observe lines it is the capture of the same run without an observed endpoint

#### Scenario: A secret echoed on the observed endpoint is masked
- **WHEN** the radio echoes the unlock frame of the run on the observed endpoint
- **THEN** no line of the capture holds the secret, also when the echo comes in several packets, and the caller gets the real bytes

#### Scenario: A replay skips the observe lines
- **WHEN** a capture with `observe` lines is parsed or decoded
- **THEN** the observe lines never reach the protocol, and `capture decode` lists the same host frames
