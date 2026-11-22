//! Error type of the kit's sans-IO crates. Every parse error carries the offset and the name of the region it was
//! found in (AGENTS.md).

use std::fmt;

/// Result alias used by the sans-IO crates.
pub type Result<T> = std::result::Result<T, Error>;

/// Where in a file a problem was found: absolute byte offset and the key of the smallest enclosing region of the
/// pack's `fields.json` (or the format key when the problem concerns the whole file).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    pub offset: usize,
    pub region: String,
}

impl Location {
    pub fn new(offset: usize, region: impl Into<String>) -> Self {
        Location {
            offset,
            region: region.into(),
        }
    }
}

impl fmt::Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at offset {}", self.region, self.offset)
    }
}

/// Errors of the sans-IO crates.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The bytes are not (or not completely) a file of the format; the location says where.
    #[error("{location}: {message}")]
    Parse { location: Location, message: String },
    /// Content detection found no known format (or more than one).
    #[error("not a recognised file: {0}")]
    UnknownFormat(String),
    /// A pack's spec is inconsistent, does not follow a kit schema, or lacks a fact the operation needs. This is a
    /// bug in the pack's spec or in the code.
    #[error("spec: {0}")]
    Spec(String),
    /// A document (import input) is invalid.
    #[error("document: {0}")]
    Document(String),
    /// A pack-registered field type could not decode or encode a value. The codec adds the location.
    #[error("field type: {0}")]
    FieldType(String),
    /// The operation exists in the API but a pack has not implemented it.
    #[error("not implemented: {0}")]
    Unsupported(&'static str),
    /// A request that cannot be served as asked (unknown region name, files of different radios).
    #[error("{0}")]
    Request(String),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
}

impl Error {
    /// A parse error at `offset` in `region`.
    pub fn parse(offset: usize, region: impl Into<String>, message: impl Into<String>) -> Self {
        Error::Parse {
            location: Location::new(offset, region),
            message: message.into(),
        }
    }

    /// An error of a pack-registered field type (see [`Error::FieldType`]).
    pub fn field_type(message: impl Into<String>) -> Self {
        Error::FieldType(message.into())
    }

    /// The location of a parse error, if this is one.
    pub fn location(&self) -> Option<&Location> {
        match self {
            Error::Parse { location, .. } => Some(location),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_error_carries_offset_and_region() {
        let e = Error::parse(93, "demo.header", "bad checksum");
        let loc = e.location().expect("location");
        assert_eq!(loc.offset, 93);
        assert_eq!(loc.region, "demo.header");
        assert_eq!(e.to_string(), "demo.header at offset 93: bad checksum");
    }

    #[test]
    fn other_errors_have_no_location() {
        assert!(Error::Unsupported("x").location().is_none());
        assert!(Error::UnknownFormat("x".into()).location().is_none());
        assert_eq!(Error::Spec("s".into()).to_string(), "spec: s");
        assert_eq!(Error::Document("d".into()).to_string(), "document: d");
        assert_eq!(Error::field_type("t").to_string(), "field type: t");
        assert_eq!(Error::Request("r".into()).to_string(), "r");
        let j: Error = serde_json::from_str::<u8>("x").unwrap_err().into();
        assert!(j.to_string().starts_with("json: "));
    }
}
