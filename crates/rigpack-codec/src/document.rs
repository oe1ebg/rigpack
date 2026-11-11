//! The radio document (SPEC R5): the format-independent description of a radio's data, a JSON value in the shape of
//! `spec/schema/document.schema.json` plus the sections of the pack. A pack's schema extends the base.

use std::collections::BTreeMap;

use serde_json::Value;

use rigpack_spec::{Error, Result};

use crate::detect::Detected;
use crate::secrets::{Secrets, SecretsSource};

/// A radio document as JSON.
pub type Document = Value;

/// What `export` writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExportMode {
    /// Everything the format holds that the document can express, with unknown ranges as `unknown_hex`.
    #[default]
    Lossless,
    /// The plain document: decoded values only.
    Plain,
    /// Plain document plus every vendor field (`all`).
    All,
}

/// Options of `Parsed::export`.
#[derive(Debug, Clone, Default)]
pub struct ExportOptions {
    pub mode: ExportMode,
    /// Options of the pack (a name and a value each), for the pack's `Format` code.
    pub params: BTreeMap<String, Value>,
}

/// Options of `import`: which format to build and how to merge.
#[derive(Debug, Clone, Default)]
pub struct ImportOptions {
    /// Id of the pack, when two packs have a format of the same key.
    pub pack: Option<String>,
    /// Format key to build. Default: the `source.format` of the document.
    pub to: Option<String>,
    /// Existing file (bytes) whose content the document is merged into.
    pub template: Option<Vec<u8>>,
    /// Where the secret values of a redacted document come from (SPEC R20).
    pub secrets: SecretsSource,
    /// Options of the pack (a name and a value each), for the pack's `Format` code.
    pub params: BTreeMap<String, Value>,
}

/// What a format module decoded: the plain document (secrets already redacted), the keys only a lossless export
/// adds (dotted path, value), the `info` facts and the secret values.
#[derive(Debug, Clone, Default)]
pub struct Decoded {
    pub plain: Document,
    pub lossless_extra: Vec<(String, Value)>,
    pub info: Value,
    /// Data the pack's code carries from parse to export (not part of the document).
    pub context: Value,
    /// The secret values that were taken out of `plain`.
    pub secrets: Secrets,
}

/// A parsed file: the detection result, the bytes it came from and, for formats with a module, the decoded document.
#[derive(Debug, Clone)]
pub struct Parsed {
    detected: Detected,
    bytes: Vec<u8>,
    decoded: Option<Decoded>,
}

impl Parsed {
    pub fn new(detected: Detected, bytes: Vec<u8>) -> Self {
        Parsed {
            detected,
            bytes,
            decoded: None,
        }
    }

    pub fn with_decoded(mut self, d: Decoded) -> Self {
        self.decoded = Some(d);
        self
    }

    pub fn detected(&self) -> &Detected {
        &self.detected
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn decoded(&self) -> Option<&Decoded> {
        self.decoded.as_ref()
    }

    /// Export the radio document. `Lossless` and `All` add the keys only a lossless export holds; `Plain` is the
    /// document without them. Secret values are redacted in every mode.
    pub fn export(&self, options: ExportOptions) -> Result<Document> {
        let d = self
            .decoded()
            .ok_or(Error::Unsupported("export of this format"))?;
        let mut doc = d.plain.clone();
        if options.mode != ExportMode::Plain {
            for (path, value) in &d.lossless_extra {
                if let Some((parent, key)) = path.rsplit_once('.') {
                    if let Some(Value::Object(m)) =
                        crate::format::walker::get_path_mut(&mut doc, parent)
                    {
                        m.insert(key.to_owned(), value.clone());
                    }
                } else if let Value::Object(m) = &mut doc {
                    m.insert(path.clone(), value.clone());
                }
            }
        }
        Ok(doc)
    }

    /// The `info` facts of the file.
    pub fn info(&self) -> Result<Value> {
        self.decoded()
            .map(|d| d.info.clone())
            .ok_or(Error::Unsupported("info of this format"))
    }

    /// The secret values of the file (empty when it has none).
    pub fn secrets(&self) -> Secrets {
        self.decoded()
            .map(|d| d.secrets.clone())
            .unwrap_or_default()
    }

    /// The secrets document of a lossless export, or `None` when the file has no secrets (SPEC R20).
    pub fn secrets_document(&self) -> Option<Document> {
        let d = self.decoded()?;
        if d.secrets.is_empty() {
            return None;
        }
        Some(
            d.secrets
                .to_document(&self.detected.radio, d.plain.get("source")),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parsed(plain: Value, extra: Vec<(String, Value)>) -> Parsed {
        Parsed::new(Detected::new("f", "l", "R", 4), vec![0; 4]).with_decoded(Decoded {
            plain,
            lossless_extra: extra,
            info: json!({"k": 1}),
            ..Decoded::default()
        })
    }

    #[test]
    fn export_adds_lossless_keys_only_when_asked() {
        let p = parsed(
            json!({"radio": "R", "unknown_hex": []}),
            vec![
                ("unknown_hex.note".into(), json!("x")),
                ("top".into(), json!(1)),
                ("nowhere.key".into(), json!(2)),
            ],
        );
        let lossless = p.export(ExportOptions::default()).unwrap();
        assert_eq!(lossless["top"], 1);
        assert!(lossless.get("nowhere").is_none());
        let plain = p
            .export(ExportOptions {
                mode: ExportMode::Plain,
                ..ExportOptions::default()
            })
            .unwrap();
        assert!(plain.get("top").is_none());
        assert_eq!(p.info().unwrap()["k"], 1);
        assert_eq!(p.detected().format, "f");
        assert_eq!(p.bytes().len(), 4);
    }

    #[test]
    fn a_file_without_a_decoded_document_cannot_export() {
        let p = Parsed::new(Detected::new("f", "l", "R", 0), vec![]);
        assert!(matches!(
            p.export(ExportOptions::default()),
            Err(Error::Unsupported(_))
        ));
        assert!(matches!(p.info(), Err(Error::Unsupported(_))));
        assert!(p.secrets().is_empty());
        assert!(p.secrets_document().is_none());
    }

    #[test]
    fn the_secrets_document_is_made_only_when_there_are_secrets() {
        let mut p = parsed(json!({"radio": "R", "source": {"format": "f"}}), vec![]);
        assert!(p.secrets_document().is_none());
        let mut s = Secrets::new();
        s.insert("a.b", json!("x"));
        p.decoded.as_mut().unwrap().secrets = s;
        let doc = p.secrets_document().unwrap();
        assert_eq!(doc["radio"], "R");
        assert_eq!(doc["secrets"]["a.b"], "x");
        assert_eq!(doc["source"]["format"], "f");
    }
}
