# bindings Specification

## Purpose

The bindings give a product the kit's functions in Python and in wasm/JS. They let a product, a script or a web page use the same file, lookup, edit and radio functions without a second implementation.

## Requirements

### Requirement: R12.1 Python binding crate
The kit SHALL provide a Python binding crate, built with PyO3 as an abi3 wheel, that a product instantiates with its packs. The decision for the product wheel is in [ADR 0024](../../../docs/adr/0024-python-binding-product-wheel-and-radio-access.md).

Tests: products/testkit/py/tests/integration/test_conformance_files.py, products/testkit/py/tests/unit/test_package.py

#### Scenario: The test product wheel loads both packs
- **WHEN** the test product wheel is imported and a fixture of `toyclone` and one of `toypacket` is detected
- **THEN** each fixture is detected by its own pack

### Requirement: R12.2 wasm/JS binding crate
The kit SHALL provide a wasm/JS binding crate, built with wasm-bindgen, that a product instantiates with its packs. The decision for the wasm library and the test product package is in [ADR 0025](../../../docs/adr/0025-wasm-binding-kit-library-and-test-product-package.md).

Tests: packages/rigpack-js/tests/integration/files.test.ts, packages/rigpack-js/tests/unit/wasmPackage.test.ts, tools/tests/test_wasm_binding.py

#### Scenario: The wasm package exports the expected functions
- **WHEN** the test product wasm package is built
- **THEN** it exports exactly the expected functions and the class `Session`

### Requirement: R12.3 A product supplies the packs
A product SHALL instantiate each binding with its own packs, and a binding SHALL NOT load a pack at run time. The pack list is compile-time data of the product, as [ARCHITECTURE.md](../../../docs/ARCHITECTURE.md) describes.

Tests: tools/tests/test_wasm_binding.py, products/testkit/py/tests/unit/test_package.py

#### Scenario: Binding sources load nothing at run time
- **WHEN** the sources of the binding crates are scanned
- **THEN** they hold no code that loads a pack, a spec or an allowlist from a file or an environment variable

### Requirement: R12.4 API follows the binding API schema
The API of both bindings SHALL follow the kit's binding API schema for the file functions: detect, check, info, export, build, diff, dump, regions, and the document to and from YAML. The schema is [binding_api.json](../../../spec/dictionary/binding_api.json).

Tests: products/testkit/py/tests/integration/test_conformance_files.py, packages/rigpack-js/tests/integration/files.test.ts, products/testkit/py/tests/unit/test_files.py

#### Scenario: A file function gives the recorded result
- **WHEN** `detect`, `check` or `export` runs on a synthetic fixture in either binding
- **THEN** the result equals the sidecar of that fixture

### Requirement: R12.5 Lookup and edit functions
The API SHALL include the lookup functions and the get and set functions for channels and settings, as the binding API schema defines them. [ADR 0031](../../../docs/adr/0031-binding-api-completion.md) holds the decision.

Tests: products/testkit/py/tests/unit/test_edits.py, products/testkit/py/tests/integration/test_conformance_api_edits.py, packages/rigpack-js/tests/integration/lookup.test.ts

#### Scenario: A lookup case gives the recorded outcome
- **WHEN** a lookup case of the conformance harness runs in a binding
- **THEN** the binding gives the recorded result or names the recorded error kind

#### Scenario: An edit case gives the recorded bytes
- **WHEN** an edit case of the conformance harness runs in a binding
- **THEN** the binding gives the recorded bytes or the recorded refusal

### Requirement: R12.6 Port classification
The API SHALL include port classification (`classifyPorts` in wasm/JS, `classify_ports` in Python), and a port class SHALL be a hint and never a permission. [SAFETY.md](../../../docs/SAFETY.md) holds the safety rule.

Tests: products/testkit/py/tests/integration/test_conformance_ports.py, packages/rigpack-js/tests/integration/ports.test.ts, products/testkit/py/tests/unit/test_ports.py

#### Scenario: A port case gives the recorded outcome
- **WHEN** a port case of either pack runs in a binding
- **THEN** the binding gives the recorded class for each port

### Requirement: R12.7 Machines through the session core
The API SHALL give machines as the session object of the session core, and no binding SHALL export a raw protocol machine. The `machines` section of [binding_api.json](../../../spec/dictionary/binding_api.json) describes the session object.

Tests: products/testkit/py/tests/unit/test_package.py, packages/rigpack-js/tests/unit/wasmPackage.test.ts

#### Scenario: No function takes frames
- **WHEN** the public names of the Python package and of the wasm package are listed
- **THEN** no function takes raw frames and `Session` has only `start`, `step` and `free`

### Requirement: R12.8 TypeScript types from the schemas
The kit SHALL generate the TypeScript types from the schemas. A product runs the generator with its own config for its own schemas.

Tests: packages/rigpack-js/tests/unit/gen-types-config.test.ts, packages/rigpack-js/tests/integration/product.test.ts

#### Scenario: A product generates its types
- **WHEN** a product depends on the kit packages at one commit and runs the type generator
- **THEN** the types of the kit schemas and of the product schemas are generated

### Requirement: R12.9 Transports
The wasm/JS binding SHALL provide the transports WebSerial, Node serial, WebUSB and Web Bluetooth. The decision for the Bluetooth backend is in [ADR 0038](../../../docs/adr/0038-web-bluetooth-backend.md).

Tests: packages/rigpack-js/tests/integration/bluetooth.test.ts, packages/rigpack-js/tests/unit/webserial.test.ts, packages/rigpack-js/tests/unit/node-serial.test.ts, packages/rigpack-js/tests/unit/webusb.test.ts, packages/rigpack-js/tests/unit/webbluetooth.test.ts

#### Scenario: A transport sends a frame once
- **WHEN** a transport opens with the settings of a link and sends one frame
- **THEN** it writes the frame once and a second send writes nothing

#### Scenario: A radio session runs over the toypacket Bluetooth variant
- **WHEN** a session of `toypacketble` runs over the fake Bluetooth device
- **THEN** the session ends as the recorded transcript says

### Requirement: R12.10 Test product builds a wheel and an npm package
A test product with both synthetic packs SHALL build a Python wheel and an npm package. The npm package is `pnpm pack` of `rigpack-js` built from `products/testkit/wasm` ([ADR 0029](../../../docs/adr/0029-releases.md)).

Tests: products/testkit/py/tests/unit/test_package.py, packages/rigpack-js/tests/unit/package.test.ts

#### Scenario: Both packages are built
- **WHEN** the unit tier of the CI runs
- **THEN** the test product wheel is built and installed, and the npm package of the test product is built from the wasm crate

### Requirement: R12.11 Conformance harness over both bindings
The conformance harness SHALL run over both bindings, with the same fixtures and fake radios that every other implementation uses.

Tests: products/testkit/py/tests/integration/test_conformance_files.py, packages/rigpack-js/tests/integration/files.test.ts, packages/rigpack-js/tests/unit/api.test.ts

#### Scenario: Both bindings pass the same fixture list
- **WHEN** the integration tier runs the file cases in Python and in JS
- **THEN** every listed fixture is collected and matches its sidecar in both
