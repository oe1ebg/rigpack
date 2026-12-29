use crate::hex::{decode, encode};

#[test]
fn hex_round_trips_lowercase() {
    assert_eq!(encode(&[0x00, 0xab, 0xff]), "00abff");
    assert_eq!(decode("00abff").unwrap(), vec![0x00, 0xab, 0xff]);
    assert_eq!(decode("").unwrap(), Vec::<u8>::new());
}

#[test]
fn decoding_refuses_a_bad_character_and_names_its_offset() {
    let e = decode("00g1").unwrap_err();
    assert_eq!(e.offset, 2);
    let e = decode("abCd").unwrap_err();
    assert_eq!(e.offset, 2);
    assert!(e.to_string().contains("uppercase"));
    let e = decode("abc").unwrap_err();
    assert_eq!(e.offset, 3);
    assert!(e.to_string().contains("odd"));
}

#[test]
fn a_hex_error_names_the_offset_and_the_fault_and_not_the_character() {
    let e = decode("00Zz").unwrap_err().to_string();
    assert!(
        e.contains("character 2") && e.contains("not a hex digit"),
        "{e}"
    );
    assert!(!e.contains('Z'), "{e}");
    // an uppercase hex digit is told apart from an uppercase letter that is no digit
    let e = decode("00F0").unwrap_err().to_string();
    assert!(
        e.contains("character 2") && e.contains("uppercase digit"),
        "{e}"
    );
    let e = decode("00Z0").unwrap_err();
    assert_eq!(e.offset, 2);
    assert!(e.to_string().contains("not a hex digit"), "{e}");
    let e = decode("00zz").unwrap_err().to_string();
    assert!(e.contains("not a hex digit") && !e.contains('z'), "{e}");
}
