//! The secret sources of a run (ADR 0040 WP-A4): the line end, the refused value option and the closed default sources.

use std::io::Read;

use crate::secret::{value_option, without_line_end, EnvError, SecretIo};

#[test]
fn one_trailing_line_end_is_removed() {
    assert_eq!(without_line_end("abc"), "abc");
    assert_eq!(without_line_end("abc\n"), "abc");
    assert_eq!(without_line_end("abc\r\n"), "abc");
    assert_eq!(without_line_end("abc\n\n"), "abc\n");
    assert_eq!(without_line_end("abc\r"), "abc\r");
    assert_eq!(without_line_end(""), "");
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|w| (*w).to_owned()).collect()
}

#[test]
fn a_value_option_is_found_and_the_refusal_names_no_value() {
    let refusal = |a: &[&str]| value_option(&words(a));
    assert!(refusal(&["x", "write", "--secret", "abc9", "f"]).is_some());
    assert!(refusal(&["x", "write", "--secret=abc9", "f"]).is_some());
    for w in [
        &["x", "write", "--secret-stdin", "f"][..],
        &["x", "write", "--secret-env", "NAME", "f"],
        &["x", "write", "--secret-prompt", "--", "--secret"],
    ] {
        assert!(refusal(w).is_none(), "{w:?}");
    }
    let text = refusal(&["x", "--secret=abc9"]).unwrap();
    assert!(!text.contains("abc9"));
}

#[test]
fn the_closed_sources_hold_nothing() {
    let mut io = SecretIo::none();
    let mut text = String::new();
    io.stdin.read_to_string(&mut text).unwrap();
    assert!(text.is_empty());
    assert_eq!((io.env)("ANY"), Err(EnvError::NotPresent));
    assert!(io.prompt.is_none() && io.preset.is_none());
}

#[test]
fn the_system_sources_read_only_a_named_variable() {
    let mut io = SecretIo::system();
    assert_eq!(
        (io.env)("RIGPACK_TEST_NO_SUCH_VARIABLE_FOR_SECRETS"),
        Err(EnvError::NotPresent)
    );
    assert!(io.preset.is_none());
}
