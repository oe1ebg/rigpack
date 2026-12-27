# Support report: one file for the pack developer, and observed packets in the CLI capture

## Why

A user who meets a problem with a radio has no single file to send to the developer of a pack. The developer needs the versions, the identity, the findings of the check, the content of undecoded ranges that the pack has not seen and what the session looked like on the wire, but never the codeplug, a secret, a serial number or the frames themselves. The schema `support_report` 1.0.0 is on main (change 466, schema part); no command writes it yet. The packets of an observed USB endpoint go only into an observation log that no output shows.

## What changes

- The CLI shell gets the `report` subcommand. `report FILE --out OUT` reports on a radio file. `report --radio ID --out OUT` reports on one read-only session. A failed session still writes the report, with the failure and the list of the null parts. `--json` prints source and output only.
- The debug capture holds a line `<ms> observe <endpoint> <hex>` for each packet of an observed USB endpoint. Replay and `capture decode` skip these lines.
- R13.12 and R13.13 are ADDED to the cli-shell capability. `AGENTS.md`, the architecture, safety and capability docs, the changelog and the decision log describe them.

## Impact

No dependency, schema, gate, driver or MCP change. `PacketTransport` gets the defaulted method `observed`. The report is built from codes, offsets, lengths and the content of undecoded ranges only.
