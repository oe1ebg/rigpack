//! The pack field type `tc_digits` (capability F9): a packed digit string, 4 bits per digit, high nibble first.
//! Digits `0` to `9` are the nibbles 0 to 9, `*` is 0xA and `#` is 0xB. The nibble 0xF ends the string, and every
//! nibble after it is 0xF, too. A string that fills the field has no terminator. The document value is a string.

use rigpack_codec::FieldType;
use rigpack_spec::{Error, Field, Result};
use serde_json::Value;

/// The field type `tc_digits`.
pub struct TcDigits;

const END: u8 = 0xF;

fn nibbles(bytes: &[u8]) -> impl Iterator<Item = u8> + '_ {
    bytes.iter().flat_map(|b| [b >> 4, b & 0x0F])
}

impl FieldType for TcDigits {
    fn name(&self) -> &'static str {
        "tc_digits"
    }

    fn value_schema(&self, field: &Field) -> Value {
        // a digit string of at most two digits per byte: the digits, `*` and `#`
        serde_json::json!({"type": "string", "pattern": "^[0-9*#]*$", "maxLength": field.size * 2})
    }

    fn decode(&self, _field: &Field, bytes: &[u8]) -> Result<Value> {
        let mut text = String::new();
        let mut ended = false;
        for n in nibbles(bytes) {
            if ended {
                if n != END {
                    return Err(Error::field_type("a nibble follows the terminator"));
                }
                continue;
            }
            match n {
                0..=9 => text.push(char::from(b'0' + n)),
                0xA => text.push('*'),
                0xB => text.push('#'),
                END => ended = true,
                _ => return Err(Error::field_type("a nibble is not a digit")),
            }
        }
        Ok(Value::String(text))
    }

    fn encode(&self, _field: &Field, value: &Value, out: &mut [u8]) -> Result<()> {
        let text = value
            .as_str()
            .ok_or_else(|| Error::field_type("expected a digit string"))?;
        if text.chars().count() > out.len() * 2 {
            return Err(Error::field_type("the digit string is too long"));
        }
        let mut codes: Vec<u8> = Vec::with_capacity(out.len() * 2);
        for c in text.chars() {
            codes.push(match c {
                '0'..='9' => c as u8 - b'0',
                '*' => 0xA,
                '#' => 0xB,
                _ => return Err(Error::field_type("only 0-9, * and # are digits")),
            });
        }
        codes.resize(out.len() * 2, END);
        for (b, pair) in out.iter_mut().zip(codes.chunks(2)) {
            *b = (pair[0] << 4) | pair[1];
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field() -> Field {
        serde_json::from_value(
            serde_json::json!({"key": "t.d", "record": "t", "offset": 0, "size": 3,
            "type": "tc_digits", "kind": "decoded"}),
        )
        .unwrap()
    }

    #[test]
    fn digits_round_trip() {
        let f = field();
        for (text, bytes) in [
            ("", [0xFF, 0xFF, 0xFF]),
            ("1", [0x1F, 0xFF, 0xFF]),
            ("123", [0x12, 0x3F, 0xFF]),
            ("*07#", [0xA0, 0x7B, 0xFF]),
            ("12345", [0x12, 0x34, 0x5F]),
            ("123456", [0x12, 0x34, 0x56]),
        ] {
            let v = TcDigits.decode(&f, &bytes).unwrap();
            assert_eq!(v, text);
            let mut out = [0u8; 3];
            TcDigits.encode(&f, &v, &mut out).unwrap();
            assert_eq!(out, bytes, "{text}");
        }
    }

    #[test]
    fn bad_bytes_and_bad_values_are_refused() {
        let f = field();
        assert!(TcDigits.decode(&f, &[0x1F, 0x2F, 0xFF]).is_err());
        assert!(TcDigits.decode(&f, &[0x1C, 0xFF, 0xFF]).is_err());
        let mut out = [0u8; 3];
        assert!(TcDigits.encode(&f, &Value::from(5), &mut out).is_err());
        assert!(TcDigits.encode(&f, &Value::from("12a"), &mut out).is_err());
        assert!(TcDigits
            .encode(&f, &Value::from("1234567"), &mut out)
            .is_err());
        assert_eq!(TcDigits.name(), "tc_digits");
    }
}
