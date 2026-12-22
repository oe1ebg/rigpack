## MODIFIED Requirements

### Requirement: R12.1 Python binding crate
The kit SHALL provide a Python binding crate, built with PyO3 as an abi3 wheel, that a product instantiates with its packs. Its functions SHALL be those of [binding_api.json](../../../spec/dictionary/binding_api.json) and R12.12. See [ADR 0024](../../../docs/adr/0024-python-binding-product-wheel-and-radio-access.md).

Tests: products/testkit/py/tests/integration/test_conformance_files.py, products/testkit/py/tests/unit/test_package.py

#### Scenario: The test product wheel loads both packs
- **WHEN** the test product wheel is imported and a fixture of `toyclone` and one of `toypacket` is detected
- **THEN** each fixture is detected by its own pack

### Requirement: R12.2 wasm/JS binding crate
The kit SHALL provide a wasm/JS binding crate, built with wasm-bindgen, that a product instantiates with its packs. Its functions SHALL be those of [binding_api.json](../../../spec/dictionary/binding_api.json) and R12.12. See [ADR 0025](../../../docs/adr/0025-wasm-binding-kit-library-and-test-product-package.md).

Tests: packages/rigpack-js/tests/integration/files.test.ts, packages/rigpack-js/tests/unit/wasmPackage.test.ts, tools/tests/test_wasm_binding.py

#### Scenario: The wasm package exports the expected functions
- **WHEN** the test product wasm package is built
- **THEN** it exports exactly the expected functions and the class `Session`

### Requirement: R12.7 Machines through the session core
No binding SHALL export a raw protocol machine, because that would be a second loop. A binding SHALL have only the session object of the session core: in wasm/JS the class `Session` with `start` and `step`. In Python the session core runs identify, read, write and restore. See the `machines` section of [binding_api.json](../../../spec/dictionary/binding_api.json).

Tests: products/testkit/py/tests/unit/test_package.py, packages/rigpack-js/tests/unit/wasmPackage.test.ts

#### Scenario: No function takes frames
- **WHEN** the public names of the Python package and of the wasm package are listed
- **THEN** no function takes raw frames and `Session` has only `start`, `step` and `free`

### Requirement: R12.9 Transports
WebSerial, Node serial, WebUSB and Web Bluetooth SHALL belong to `rigpack-js`. Python SHALL use the transports of `rigpack-io`. See [ADR 0038](../../../docs/adr/0038-web-bluetooth-backend.md).

Tests: packages/rigpack-js/tests/integration/bluetooth.test.ts, packages/rigpack-js/tests/unit/webserial.test.ts, packages/rigpack-js/tests/unit/node-serial.test.ts, packages/rigpack-js/tests/unit/webusb.test.ts, packages/rigpack-js/tests/unit/webbluetooth.test.ts

#### Scenario: A transport sends a frame once
- **WHEN** a transport opens with the settings of a link and sends one frame
- **THEN** it writes the frame once and a second send writes nothing

#### Scenario: A radio session runs over the toypacket Bluetooth variant
- **WHEN** a session of `toypacketble` runs over the fake Bluetooth device
- **THEN** the session ends as the recorded transcript says

## ADDED Requirements

### Requirement: R12.12 Radio, capture, schema and validate functions
Both bindings SHALL have `document_schema` and `validate_document` ([binding_api.json](../../../spec/dictionary/binding_api.json)). Python SHALL have the radio functions and the pcapng capture functions. wasm/JS SHALL have identify, read and write, and no restore, live get or set, capture or side read.

Tests: products/testkit/py/tests/unit/test_radio.py, products/testkit/py/tests/unit/test_capture.py, packages/rigpack-js/tests/integration/radio.test.ts

#### Scenario: The bindings differ as stated
- **WHEN** the public names of the Python package and of the wasm package are listed
- **THEN** both have the schema and validate functions
- **AND** Python has `ports`, `identify`, `read`, `read_diagnostic`, `read_record`, `device_info`, `files_list`, `files_export`, `write`, `restore`, `capture_export` and `capture_import`
- **AND** wasm/JS has no restore run, no live get or set and no capture function
