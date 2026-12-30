## Decision

[ADR 0057](../../../../docs/adr/0057-list-capacity-from-its-own-place.md) holds the name rule. `Spec::is_settings_record` and `Spec::doc_name` of `rigpack-spec` are the one place of the rule; the codec and the loader call them.
