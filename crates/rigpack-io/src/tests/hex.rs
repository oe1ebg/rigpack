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
