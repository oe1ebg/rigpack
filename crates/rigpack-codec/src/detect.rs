//! The result of content detection (never by file extension) and the rule that exactly one format may match.
//! The detectors themselves are the packs' (`Format::detect`).

use std::collections::BTreeMap;

use serde::Serialize;

use rigpack_spec::{Error, ModelStatus, Result, Spec};

/// The result of a successful detection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Detected {
    /// Id of the pack whose format matched (the kit fills it in; a format leaves it empty).
    pub pack: String,
    /// Format key of the pack's `fields.json`.
    pub format: String,
    /// Layout name within the format.
    pub layout: String,
    /// The radio (as the pack names it) the file belongs to.
    pub radio: String,
    /// Size of the input in bytes.
    pub size: usize,
    /// The model code the file reports, if the format has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// What the pack's model list says about `model` (capability F22). Only meaningful with a model.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_status: Option<ModelStatus>,
    /// Offset of the model code in the file: where `check` reports an unverified or unknown model.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_offset: Option<usize>,
    /// Facts the detector found that a pack wants to carry along (a marker, a kind), by name.
    pub attributes: BTreeMap<String, String>,
    /// Deviations from the full detection rule that do not stop identification (reported by `check`).
    pub notes: Vec<String>,
}

impl Detected {
    /// A detection of `format` in `layout` for a file of `size` bytes (the pack id is filled in by the kit).
    pub fn new(
        format: impl Into<String>,
        layout: impl Into<String>,
        radio: impl Into<String>,
        size: usize,
    ) -> Self {
        Detected {
            pack: String::new(),
            format: format.into(),
            layout: layout.into(),
            radio: radio.into(),
            size,
            model: None,
            model_status: None,
            model_offset: None,
            attributes: BTreeMap::new(),
            notes: Vec::new(),
        }
    }

    /// Record the model code of the file, found at `offset`, and its status in the pack's model list
    /// (`version.json`: verified, unverified or unknown).
    pub fn with_model(mut self, spec: &Spec, code: impl Into<String>, offset: usize) -> Self {
        let code = code.into();
        self.model_status = Some(spec.model_status(&code));
        self.model = Some(code);
        self.model_offset = Some(offset);
        self
    }
}

/// Exactly one hit is a detection; none and several are errors.
pub fn decide(len: usize, mut hits: Vec<Detected>) -> Result<Detected> {
    match hits.len() {
        1 => Ok(hits.remove(0)),
        0 => Err(Error::UnknownFormat(format!("{len} bytes match no format"))),
        _ => Err(Error::UnknownFormat(format!(
            "{len} bytes match more than one format ({})",
            hits.iter()
                .map(|d| format!("{}/{}", d.pack, d.format))
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_model_status_comes_from_the_pack_list() {
        use crate::testkit::demo_spec;
        let spec = demo_spec();
        let d = Detected::new("f", "l", "R", 3);
        assert_eq!((d.model.as_deref(), d.model_status), (None, None));
        let d = d.with_model(spec, "D1", 5);
        assert_eq!(d.model.as_deref(), Some("D1"));
        assert_eq!(d.model_status, Some(ModelStatus::Verified));
        assert_eq!(d.model_offset, Some(5));
        let d = Detected::new("f", "l", "R", 3).with_model(spec, "D2", 5);
        assert_eq!(d.model_status, Some(ModelStatus::Unverified));
        let d = Detected::new("f", "l", "R", 3).with_model(spec, "ZZ", 5);
        assert_eq!(d.model_status, Some(ModelStatus::Unknown));
        let j = serde_json::to_value(&d).unwrap();
        assert_eq!(j["model_status"], "unknown");
    }

    #[test]
    fn exactly_one_hit_is_a_detection() {
        let d = |p: &str, f: &str| {
            let mut d = Detected::new(f, "l", "R", 3);
            d.pack = p.into();
            d
        };
        assert_eq!(decide(3, vec![d("a", "x")]).unwrap().format, "x");
        let none = decide(3, vec![]).unwrap_err().to_string();
        assert!(none.contains("3 bytes match no format"), "{none}");
        let many = decide(3, vec![d("a", "x"), d("b", "y")])
            .unwrap_err()
            .to_string();
        assert!(many.contains("more than one format (a/x, b/y)"), "{many}");
    }

    fn detect_valid(v: &serde_json::Value) -> Result<()> {
        rigpack_spec::schema::validate("detect.schema.json", v, "detect result")
    }

    #[test]
    fn serialised_detections_follow_the_detect_schema() {
        use crate::testkit::demo_spec;
        let spec = demo_spec();
        let mut d = Detected::new("f", "l", "R", 3);
        d.pack = "demo".into();
        detect_valid(&serde_json::to_value(&d).unwrap()).unwrap();
        for (code, status) in [("D1", "verified"), ("D2", "unverified"), ("ZZ", "unknown")] {
            let mut d = d.clone().with_model(spec, code, 5);
            d.attributes.insert("marker".into(), "x".into());
            d.notes.push("a note".into());
            let j = serde_json::to_value(&d).unwrap();
            assert_eq!(j["model_status"], status);
            detect_valid(&j).unwrap();
        }
    }

    #[test]
    fn malformed_detections_fail_the_detect_schema() {
        use crate::testkit::demo_spec;
        let mut d = Detected::new("f", "l", "R", 3).with_model(demo_spec(), "D1", 5);
        d.pack = "demo".into();
        let v = serde_json::to_value(&d).unwrap();
        detect_valid(&v).unwrap();
        let mut extra = v.clone();
        extra["image_state"] = serde_json::json!("x");
        assert!(detect_valid(&extra).is_err());
        let mut null_model = v.clone();
        null_model["model"] = serde_json::Value::Null;
        assert!(detect_valid(&null_model).is_err());
        let mut no_attrs = v.clone();
        no_attrs.as_object_mut().unwrap().remove("attributes");
        assert!(detect_valid(&no_attrs).is_err());
        let mut bad_attr = v.clone();
        bad_attr["attributes"] = serde_json::json!({"k": 1});
        assert!(detect_valid(&bad_attr).is_err());
    }
}
