# Architecture Decision Records

MADR format, one file per decision, numbered, never edited after acceptance (supersede instead).
`tools/check_adr_index.py` checks this index. Template: `0000-template.md`.

| No. | Title | Status | Date |
|---|---|---|---|
| [0001](0001-record-architecture-decisions.md) | Record architecture decisions as ADRs | accepted | 2026-11-10 |
| [0002](0002-kit-and-packs.md) | A radio-neutral kit, with radios added as packs | accepted | 2026-11-10 |
| [0003](0003-packs-linked-at-compile-time.md) | Packs are Rust crates linked at compile time | accepted | 2026-11-10 |
| [0004](0004-seed-from-jayt-freeze-and-switchover.md) | Seed from jayt, freeze jayt's copies, switch over layer by layer | accepted, seed and freeze superseded by 0010 | 2026-11-10 |
| [0005](0005-kit-owns-schemas.md) | The kit owns the schemas, products own the radio dictionaries | accepted | 2026-11-10 |
| [0006](0006-safety-mechanism-in-kit-rules-in-packs.md) | The kit enforces the safety invariants, packs supply the rules | accepted, the explicit backup-directory wording superseded in part by 0022 | 2026-11-10 |
| [0007](0007-crate-and-package-layout.md) | Crate and package layout | accepted | 2026-11-10 |
| [0008](0008-pack-interface.md) | The pack interface: a Spec value per pack and small traits | accepted, the K2 extension of `Pack` superseded by 0014 | 2026-11-10 |
| [0009](0009-oracles-for-design-and-checks.md) | Both products' oracles guide the kit's design and local checks | accepted, who consults and where the mapping lives superseded in part by 0042 | 2026-11-10 |
| [0010](0010-seed-and-freeze-per-layer.md) | Seed and freeze jayt per layer | accepted | 2026-11-22 |
| [0011](0011-factory-delivery-and-automation-signing.md) | Changes delivered by the factory, signed with an automation identity | accepted | 2026-11-22 |
| [0012](0012-gate-matcher-model-and-image-write-policy.md) | Gate matcher model and image-level write policy | accepted | 2026-11-22 |
| [0013](0013-usb-transport.md) | USB transport | accepted, the part on control transfers superseded in part by 0015 | 2026-11-22 |
| [0014](0014-driver-pack-trait-and-rule-order.md) | Driver pack trait and rule order of the driver | accepted, the trait list superseded in part by 0017, the explicit backup-directory wording superseded in part by 0022, the trait list superseded in part by 0023 | 2026-11-22 |
| [0015](0015-vendor-control-requests-and-packet-stream-adapter.md) | Gated USB vendor control requests and a packet-to-stream adapter | accepted | 2026-11-23 |
| [0016](0016-table-edits-references-and-derived-values.md) | Table edits, references and derived values | accepted | 2026-11-24 |
| [0017](0017-live-get-and-set-through-the-driver.md) | Live get and live set through the driver | accepted, the explicit backup-directory wording superseded in part by 0022 | 2026-11-24 |
| [0018](0018-conversion-with-notes-and-build-from-defaults.md) | Conversion with notes, and build from defaults or a template | accepted | 2026-11-24 |
| [0019](0019-cli-product-entry-and-subcommand-extension-point.md) | CLI product entry and a subcommand extension point | accepted | 2026-11-24 |
| [0020](0020-cli-radio-entries-and-test-transport-injection.md) | CLI radio entries and test transport injection | accepted, the explicit backup-directory wording superseded in part by 0022 | 2026-11-24 |
| [0021](0021-mcp-shell-tiers-plan-tokens-and-in-process-serving.md) | MCP shell: tiers, plan tokens and in-process serving | accepted (owner, 2026-11-25), the line that radio_identify is not registered superseded in part by 0023, the line that the lookup, channels and settings tools are not registered superseded in part by 0031 | 2026-11-24 |
| [0022](0022-default-backup-folder-for-live-writes-and-reads.md) | Default backup folder for live writes and reads | accepted | 2026-11-24 |
| [0023](0023-identify-through-the-driver.md) | Identify through the driver | accepted (owner, 2026-11-25) | 2026-11-25 |
| [0024](0024-python-binding-product-wheel-and-radio-access.md) | Python binding: a library over a product, the test product's wheel and radio access | accepted (owner, 2026-11-27), the line that the 11 available functions are exported and the planned functions are absent superseded in part by 0030 and 0031 | 2026-11-25 |
| [0025](0025-wasm-binding-kit-library-and-test-product-package.md) | WebAssembly binding: a library over a kit, the test product's package and no radio access in 5e1 | accepted (owner, 2026-11-27), the No radio access line and the Split dependency list superseded in part by 0028, the line that the 11 available functions are exported and the planned functions and machines are absent superseded in part by 0030 and 0031, the open point on the npm package name and scope answered by 0029, loading the module on import superseded by 0036 | 2026-11-25 |
| [0026](0026-request-driven-write.md) | Request-driven write | accepted (owner, 2026-11-28) | 2026-11-25 |
| [0027](0027-soft-model-mismatch.md) | Soft model mismatch | accepted (owner, 2026-11-28) | 2026-11-25 |
| [0028](0028-radio-sessions-in-the-js-binding.md) | Radio sessions in the JS binding | accepted (owner, 2026-11-25) | 2026-11-25 |
| [0029](0029-releases.md) | Releases of the kit | accepted | 2026-11-26 |
| [0030](0030-ui-shell.md) | UI shell | accepted, the folder split and the saveFile result superseded in part by 0043, the K4 write exclusion by 0044 | 2026-11-26 |
| [0031](0031-binding-api-completion.md) | Binding API completion | accepted (owner, 2026-11-27) | 2026-11-27 |
| [0032](0032-capability-rows-for-1-0.md) | Capability rows for 1.0 | accepted (owner, 2026-11-27) for the plan; the safety changes (a) to (d) are approved separately when their packages start; approvals (b) and (c) were given on 2026-11-28; approval (a) given on 2026-11-28 in the form of ADR 0026 option 2 (driver check before the gate; gate and twin unchanged) | 2026-11-27 |
| [0033](0033-capability-rows-from-the-1-0-oracle-check.md) | Capability rows from the 1.0 oracle check | accepted (owner, 2026-11-29) for the plan; the safety changes (a) to (e) are approved separately when their packages start (approval (a) given on 2026-11-30); WP20 (P52) follows the owner's decision of 2026-12-01: the mechanism is a slot in the kit, any counter across radios stays in the product | 2026-11-28 |
| [0034](0034-public-repository.md) | Public repository | accepted (owner, 2026-11-29) | 2026-11-29 |
| [0035](0035-in-use-records-in-byte-accounting.md) | In-use records in byte accounting | accepted (owner, 2026-12-05) | 2026-12-01 |
| [0036](0036-js-packages-as-git-dependencies.md) | The JS packages as git dependencies of a product | accepted (owner, 2026-12-05) | 2026-12-05 |
| [0037](0037-bluetooth-transport.md) | Bluetooth transport: a GATT adapter on the packet transport | accepted | 2026-12-06 |
| [0038](0038-web-bluetooth-backend.md) | Web Bluetooth backend of the GATT transport | accepted | 2026-12-06 |
| [0039](0039-read-back-record-scope-and-verification-read.md) | Read-back record scope, verification read and verify-pass marker | accepted (owner, 2026-12-09) | 2026-12-09 |
| [0040](0040-secret-unlock-registration-events-and-firmware-patch.md) | Secret unlock, registration, event subscription and firmware patch | accepted (owner, 2026-12-09) | 2026-12-09 |
| [0041](0041-freeze-kit-schemas-for-1-0.md) | Freeze the kit schemas for 1.0 | accepted (owner, 2026-12-09) | 2026-12-09 |
| [0042](0042-oracle-use-through-the-factory.md) | Oracle use through the factory | accepted | 2026-12-13 |
| [0043](0043-two-ui-shells-and-the-kit-product-split.md) | Two UI shells, kit and product ownership, presentation data and the R15 delta | accepted, the sentence "no write control" of decision 6 superseded in part by 0044 | 2026-12-13 |
| [0044](0044-ui-write-workflow.md) | Safety decision for a radio write started from the UI | accepted | 2026-12-14 |
| [0045](0045-ui-component-base.md) | SVAR as the component base of the UI | accepted (owner, 2026-12-16) | 2026-12-16 |
| [0046](0046-list-limits-and-reference-targets.md) | List limits, tagged references and eligible targets | accepted | 2026-12-16 |
| [0047](0047-pack-options.md) | Pack options for export and import | proposed | 2026-12-18 |
| [0048](0048-table-name-and-substitute.md) | Table name declaration with a substitute | accepted (owner, 2026-12-20) | 2026-12-18 |
| [0049](0049-neutral-channel-profile.md) | A neutral channel profile, mapped by each pack as data | accepted (owner, 2026-12-20) | 2026-12-18 |
| [0050](0050-import-notes-and-canonical-form.md) | Notes from every import, and a canonical form that the round trip accepts | accepted (owner, 2026-12-21) | 2026-12-21 |
| [0051](0051-requirements-in-openspec.md) | The requirements live in OpenSpec | accepted (owner, 2026-12-22) | 2026-12-22 |
| [0052](0052-value-that-means-not-set.md) | A value outside the range that means "not set" | accepted (owner, 2026-12-22) | 2026-12-22 |
| [0053](0053-configuration-over-a-base-image.md) | A configuration document applied over a base image | accepted (owner, 2026-12-27) | 2026-12-26 |
| [0054](0054-ctrl-c-for-extensions-that-open-a-radio.md) | Ctrl-C for extensions that open a radio | proposed | 2026-12-28 |
| [0055](0055-answer-narrows-a-read-session-bound.md) | An accepted answer narrows a read-path session bound | proposed | 2026-12-27 |
| [0056](0056-driver-pack-spec-method.md) | DriverPack has a required spec() method and the driver checks the model status | accepted (owner, 2026-12-30) | 2026-12-29 |
| [0057](0057-list-capacity-from-its-own-place.md) | List capacity from the list's own place, settings named by their path | accepted (owner, 2026-12-29) | 2026-12-29 |
| [0058](0058-conversion-between-different-channel-lists.md) | Conversion between radios whose channel lists differ | proposed | 2026-12-30 |
| [0059](0059-list-number-from-the-format-and-shared-records.md) | A list number that the format gives, and no list limit from a shared place | proposed | 2026-12-31 |
| [0060](0060-mcp-tool-fixed-arguments.md) | An extension's MCP tool can leave out arguments of its command and fix their values | proposed | 2027-01-02 |
