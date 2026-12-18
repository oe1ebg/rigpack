//! The made-up pack option `region` of toyclone (ADR 0047): region `b` has a transmit shift. An export in region `b`
//! adds the derived key `tx_hz` to every channel; an import checks that key and does not write it.

use serde_json::{json, Value};

use rigpack_codec::{Document, ExportOptions, PackOption, PackOptions, Parsed};
use rigpack_spec::{Error, Result};

const NAME: &str = "region";

pub(crate) static OPTIONS: [PackOption; 1] = [PackOption {
    name: NAME,
    values: &["a", "b"],
    default: "a",
    description: "The made-up region: b adds a transmit shift of 600 kHz.",
}];

/// The region of the call and its shift in Hz. No value means the default region.
fn region(options: &PackOptions) -> (&str, u64) {
    match options.get(NAME).map(String::as_str) {
        Some("b") => ("b", 600_000),
        _ => ("a", 0),
    }
}

/// The document of `parsed`, with `tx_hz` on every channel in a region with a shift.
pub(crate) fn export(
    parsed: &Parsed,
    export: ExportOptions,
    options: &PackOptions,
) -> Result<Document> {
    let mut doc = parsed.export(export)?;
    let (_, shift) = region(options);
    if shift == 0 {
        return Ok(doc);
    }
    if let Some(channels) = doc.get_mut("channels").and_then(Value::as_array_mut) {
        for channel in channels.iter_mut().filter_map(Value::as_object_mut) {
            if let Some(rx) = channel.get("rx_hz").and_then(Value::as_u64) {
                channel.insert("tx_hz".into(), (rx + shift).into());
            }
        }
    }
    Ok(doc)
}

/// Refuse a `tx_hz` that is not the receive frequency plus the shift of the region.
pub(crate) fn check(doc: &Value, options: &PackOptions) -> Result<()> {
    let (name, shift) = region(options);
    let Some(channels) = doc.get("channels").and_then(Value::as_array) else {
        return Ok(());
    };
    for (i, channel) in channels.iter().enumerate() {
        let Some(tx) = channel.get("tx_hz") else {
            continue;
        };
        let rx = channel.get("rx_hz").and_then(Value::as_u64);
        if rx.is_none() || tx.as_u64() != rx.and_then(|rx| rx.checked_add(shift)) {
            return Err(Error::Document(format!(
                "channels.{i}.tx_hz is not rx_hz plus the shift of region {name}"
            )));
        }
    }
    Ok(())
}

/// Add the optional derived key `tx_hz` to the channel entries of a generated document schema.
pub(crate) fn extend_schema(schema: &mut Value) {
    if let Some(keys) = schema
        .pointer_mut("/properties/channels/items/properties")
        .and_then(Value::as_object_mut)
    {
        if keys.contains_key("rx_hz") {
            keys.insert(
                "tx_hz".into(),
                json!({"type": "integer", "minimum": 0, "description": "Derived: rx_hz plus the shift of the region."}),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use rigpack_codec::doc_schema::ValidateOptions;
    use rigpack_codec::{ExportMode, Kit, Pack};

    use super::*;
    use crate::TOYCLONE;

    static KIT: Kit = Kit::new(&[&TOYCLONE]);

    fn options(name: &str, value: &str) -> PackOptions {
        PackOptions::from([(name.to_owned(), value.to_owned())])
    }

    /// An image built from the defaults, with one channel frequency.
    fn parsed() -> Parsed {
        let params = [("model".to_owned(), json!("TC1A"))].into_iter().collect();
        let (bytes, _) = KIT
            .build_from_defaults(
                "toyclone",
                "tc_image",
                "TC1A",
                &params,
                &json!({"channels": [{"name": "N0", "rx_hz": 145_700_000}]}),
            )
            .unwrap();
        KIT.parse(&bytes).unwrap()
    }

    fn lossless(given: &PackOptions) -> Result<Value> {
        let mode = ExportMode::Lossless;
        KIT.export(&parsed(), ExportOptions { mode }, given)
    }

    #[test]
    fn the_pack_declares_region_and_the_kit_accepts_it() {
        KIT.validate().unwrap();
        assert_eq!(KIT.pack_options("toyclone").unwrap(), TOYCLONE.options());
        assert_eq!(TOYCLONE.options()[0].name, "region");
    }

    #[test]
    fn region_b_adds_tx_hz_and_import_checks_it_on_every_path() {
        let a = lossless(&PackOptions::new()).unwrap();
        assert_eq!(lossless(&options("region", "a")).unwrap(), a);
        let b = lossless(&options("region", "b")).unwrap();
        assert_eq!(b["channels"][0]["tx_hz"], 146_300_000);
        assert!(a["channels"][0].get("tx_hz").is_none());

        let report = KIT
            .validate_document(
                &b,
                &ValidateOptions {
                    lossless: true,
                    ..ValidateOptions::default()
                },
            )
            .unwrap();
        assert_eq!(report["valid"], true, "{report}");

        let template = parsed();
        let region_b = options("region", "b");
        let secrets = rigpack_codec::SecretsSource::Original(template.secrets());
        let import = |given: &PackOptions| {
            KIT.import(
                &b,
                &rigpack_codec::ImportOptions {
                    secrets: secrets.clone(),
                    options: given.clone(),
                    ..Default::default()
                },
            )
        };
        assert_eq!(import(&region_b).unwrap(), template.bytes());
        for given in [PackOptions::new(), options("region", "a")] {
            let e = import(&given).unwrap_err().to_string();
            assert!(e.contains("tx_hz") && e.contains("region a"), "{e}");
        }
        let delta = json!({"channels": b["channels"]});
        assert!(KIT.merge_into_template(&template, &delta).is_err());
        KIT.merge_into_template_with(&template, &delta, &region_b)
            .unwrap();
    }

    #[test]
    fn an_unknown_option_and_value_c_are_refused_on_every_path() {
        let template = parsed();
        for given in [options("colour", "red"), options("region", "c")] {
            let name = given.keys().next().unwrap().clone();
            for e in [
                lossless(&given).map(|_| ()),
                KIT.merge_into_template_with(&template, &json!({}), &given)
                    .map(|_| ()),
                KIT.build_from_defaults_with(
                    "toyclone",
                    "tc_image",
                    "TC1A",
                    &Default::default(),
                    &json!({}),
                    &given,
                )
                .map(|_| ()),
            ] {
                let e = e.unwrap_err();
                assert!(matches!(e, Error::Request(_)), "{e}");
                assert!(e.to_string().contains(&name), "{e}");
            }
        }
    }
}
