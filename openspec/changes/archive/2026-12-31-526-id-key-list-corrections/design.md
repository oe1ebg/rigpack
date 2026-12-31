# Design

No new decision. ADR 0059 stays as accepted. The error text is made in one function (`id_key_refusal` in
`crates/rigpack-codec/src/edit.rs`) that the edit engine and the edit API call. Lists without `id_key` keep their texts.
The duplicated number lookup of the engine and the edit API is not changed in this change.
