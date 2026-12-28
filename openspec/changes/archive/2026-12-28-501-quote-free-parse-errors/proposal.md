## Why

Several file parsers put file content into their error texts: a whole capture line, a pcapng packet comment, the
`schema_version` text of a transcript, a YAML number or key, the radio text of a document, and a hex character. For a
binary file given to `capture export`, the capture line is the start of the file, so the error can show secrets.

## What changes

- Add R20.8: an error of a file parser names the place and the reason and quotes no file content.
- A capture line error names its 1-based physical line number and the fault.
- The hex decoder names the offset and the kind of fault, without the character.
- Errors of the pcapng comments, the transcript version, the control numbers, the YAML reader, the document radio
  check and the codec range check name no content.

Error kinds, event indexes, exit codes and the Python `offset` attribute do not change. The redaction key of
`Transcript::restored` stays: it names the host value that the caller must supply and is not a parse error.
