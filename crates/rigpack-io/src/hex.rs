//! Lowercase hexadecimal, as transcripts and captures write frames.

use thiserror::Error;

/// A hex string that is not lowercase hex of an even length.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("bad hex at character {offset}: {message}")]
pub struct HexError {
    /// Offset of the offending character (the length of the text for an odd length).
    pub offset: usize,
    /// What is wrong.
    pub message: String,
}

/// Lowercase hex of `bytes`.
pub(crate) fn encode(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

fn nibble(c: char) -> Option<u8> {
    c.to_digit(16)
        .filter(|_| !c.is_ascii_uppercase())
        .map(|d| d as u8)
}

/// Strict decoding: lowercase digits only, an even number of them. The error names the character offset.
pub fn decode(text: &str) -> Result<Vec<u8>, HexError> {
    let mut out = Vec::with_capacity(text.len() / 2);
    let mut high: Option<u8> = None;
    let mut len = 0;
    for (offset, c) in text.chars().enumerate() {
        len = offset + 1;
        let Some(n) = nibble(c) else {
            let message = if c.is_ascii_uppercase() && c.is_ascii_hexdigit() {
                "uppercase digit".to_string()
            } else {
                "not a hex digit".to_string()
            };
            return Err(HexError { offset, message });
        };
        match high.take() {
            None => high = Some(n),
            Some(h) => out.push(h << 4 | n),
        }
    }
    if high.is_some() {
        return Err(HexError {
            offset: len,
            message: "odd number of digits".to_string(),
        });
    }
    Ok(out)
}
