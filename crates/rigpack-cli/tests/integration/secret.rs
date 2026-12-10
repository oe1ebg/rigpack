//! The per-run secret of `read` and `write` in the CLI (SPEC R13, G3, ADR 0040 WP-A4, capability row P63), over the
//! locked toy image of `conformance/toypacket/unlock/` and the fake sources of the run: the secret comes from the one
//! source a run names (a prompt, standard input or one named variable), never from an option value, and it appears in
//! no output.

use std::io::Cursor;

use rigpack_cli::{EnvError, SecretIo};

use crate::common::{root, s, Rig};

/// The made-up valid secret of the locked toy radio (two to four ASCII characters).
const VALID: &str = "q7z9";
const VALID_HEX: &str = "71377a39";
/// Five characters: too long for the slot.
const TOO_LONG: &str = "q7z9x";
const TOO_LONG_HEX: &str = "71377a3978";

fn image() -> String {
    s(&root("toypacket").join("unlock/radio_locked.tpimg"))
}

/// Sources that fail the test when read: a run that names no source must not touch them.
fn untouchable() -> SecretIo {
    struct Boom;
    impl std::io::Read for Boom {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            panic!("standard input was read");
        }
    }
    SecretIo {
        stdin: Box::new(Boom),
        env: Box::new(|name| panic!("the variable {name} was read")),
        prompt: Some(Box::new(|| panic!("the terminal was asked"))),
        preset: None,
    }
}

fn from_stdin(text: &str) -> SecretIo {
    SecretIo {
        stdin: Box::new(Cursor::new(text.as_bytes().to_vec())),
        ..SecretIo::none()
    }
}

/// A variable `name` that holds `value`; every other name is unset.
fn from_env(name: &'static str, value: &'static str) -> SecretIo {
    SecretIo {
        env: Box::new(move |n| {
            if n == name {
                Ok(value.to_owned())
            } else {
                Err(EnvError::NotPresent)
            }
        }),
        ..SecretIo::none()
    }
}

fn from_prompt(text: &'static str) -> SecretIo {
    SecretIo {
        prompt: Some(Box::new(move || Ok(format!("{text}\n")))),
        ..SecretIo::none()
    }
}

fn code_of(out: &str) -> String {
    serde_json::from_str::<serde_json::Value>(out.lines().next().unwrap_or("{}"))
        .ok()
        .and_then(|v| v["code"].as_str().map(str::to_owned))
        .unwrap_or_default()
}

#[test]
fn a_dry_run_without_a_secret_option_ends_with_secret_missing_and_touches_no_source() {
    let rig = Rig::none();
    let o = rig.run_secrets(&["write", "--json", &image()], untouchable());
    assert_eq!(code_of(&o.out), "secret-missing", "{}{}", o.out, o.err);
    assert_eq!(rig.opens(), 0);
}

#[test]
fn each_source_gives_the_secret_to_the_run() {
    let rig = Rig::none();
    let img = image();
    let runs = [
        (vec!["--secret-stdin"], from_stdin(VALID)),
        (
            vec!["--secret-env", "RUN_SECRET"],
            from_env("RUN_SECRET", VALID),
        ),
        (vec!["--secret-prompt"], from_prompt(VALID)),
    ];
    for (opts, io) in runs {
        let mut args = vec!["write", "--json"];
        args.extend(opts.iter().copied());
        args.push(&img);
        let o = rig.run_secrets(&args, io);
        assert_eq!(o.code, 0, "{opts:?}: {}{}", o.out, o.err);
        assert!(o.out.contains("\"dry-run\""), "{opts:?}: {}", o.out);
    }
}

#[test]
fn a_secret_of_the_wrong_length_or_encoding_ends_with_secret_invalid_from_every_source() {
    let rig = Rig::none();
    let img = image();
    for text in [TOO_LONG, "q", "q7é"] {
        let text: &'static str = Box::leak(text.to_owned().into_boxed_str());
        let runs = [
            (vec!["--secret-stdin"], from_stdin(text)),
            (
                vec!["--secret-env", "RUN_SECRET"],
                from_env("RUN_SECRET", text),
            ),
            (vec!["--secret-prompt"], from_prompt(text)),
        ];
        for (opts, io) in runs {
            let mut args = vec!["write", "--json"];
            args.extend(opts.iter().copied());
            args.push(&img);
            let o = rig.run_secrets(&args, io);
            assert_eq!(
                code_of(&o.out),
                "secret-invalid",
                "{opts:?}: {}{}",
                o.out,
                o.err
            );
            assert!(!o.out.contains(text) && !o.err.contains(text), "{opts:?}");
        }
    }
}

#[test]
fn the_variable_option_reads_the_named_variable_and_nothing_else() {
    let rig = Rig::none();
    let img = image();
    // another variable holds a valid secret, the named one holds none
    let o = rig.run_secrets(
        &["write", "--secret-env", "OTHER_NAME", &img],
        from_env("RUN_SECRET", VALID),
    );
    assert_eq!(o.code, 2, "{}{}", o.out, o.err);
    assert!(o.err.contains("OTHER_NAME"), "{}", o.err);
    assert!(!o.err.contains(VALID) && !o.out.contains(VALID));
    assert_eq!(rig.opens(), 0);
}

#[test]
fn a_trailing_line_end_of_standard_input_is_removed() {
    let rig = Rig::none();
    let img = image();
    for text in ["abc", "abc\n", "abc\r\n"] {
        let o = rig.run_secrets(
            &["write", "--json", "--secret-stdin", &img],
            from_stdin(text),
        );
        // three characters: valid for the slot, so all three runs end alike
        assert_eq!(o.code, 0, "{text:?}: {}{}", o.out, o.err);
    }
    // only one line end goes: the second one is part of the secret and makes it longer than the slot
    let o = rig.run_secrets(
        &["write", "--json", "--secret-stdin", &img],
        from_stdin("abcd\n\n"),
    );
    assert_eq!(code_of(&o.out), "secret-invalid");
}

#[test]
fn a_value_option_is_a_usage_error_that_does_not_carry_the_value() {
    let rig = Rig::none();
    let img = image();
    for args in [
        vec!["write", &img, "--secret", "abc9"],
        vec!["write", &img, "--secret=abc9"],
        vec![
            "read",
            "--radio",
            "toypacket",
            "--model",
            "TP1A",
            "--secret=abc9",
        ],
    ] {
        let o = rig.run_secrets(&args, untouchable());
        assert_eq!(o.code, 2, "{args:?}");
        assert!(
            !o.out.contains("abc9") && !o.err.contains("abc9"),
            "{args:?}: {}{}",
            o.out,
            o.err
        );
    }
    assert_eq!(rig.opens(), 0);
}

#[test]
fn two_sources_a_missing_name_an_empty_secret_and_a_missing_terminal_are_usage_errors_before_any_open(
) {
    let rig = Rig::none();
    let img = image();
    let cases: Vec<(Vec<&str>, SecretIo)> = vec![
        (
            vec!["--secret-stdin", "--secret-env", "X"],
            from_stdin(VALID),
        ),
        (vec!["--secret-prompt", "--secret-stdin"], from_stdin(VALID)),
        (
            vec!["--secret-prompt", "--secret-env", "X"],
            from_prompt(VALID),
        ),
        (
            vec!["--secret-env", "X", "--secret-env", "Y"],
            from_env("X", VALID),
        ),
        (vec!["--secret-env"], from_env("X", VALID)),
        (vec!["--secret-env", "UNSET"], from_env("X", VALID)),
        (vec!["--secret-env", "X"], from_env("X", "")),
        (vec!["--secret-stdin"], from_stdin("")),
        (vec!["--secret-stdin"], from_stdin("\n")),
        (vec!["--secret-prompt"], SecretIo::none()),
    ];
    for (opts, io) in cases {
        let mut args = vec!["write"];
        args.extend(opts.iter().copied());
        args.push(&img);
        let o = rig.run_secrets(&args, io);
        assert_eq!(o.code, 2, "{opts:?}: {}{}", o.out, o.err);
        assert!(!o.err.contains(VALID) && !o.out.contains(VALID), "{opts:?}");
    }
    assert_eq!(rig.opens(), 0);
}

#[test]
fn only_read_and_write_take_a_secret_option() {
    let rig = Rig::none();
    let img = image();
    for args in [
        vec!["restore", "--secret-stdin", &img],
        vec!["identify", "--secret-stdin"],
        vec![
            "read-diagnostic",
            "--secret-stdin",
            "--radio",
            "toypacket",
            "--model",
            "TP1A",
            "--region",
            "1",
        ],
        vec!["restore", "--secret-env", "X", &img],
        vec!["identify", "--secret-prompt"],
    ] {
        let o = rig.run_secrets(&args, untouchable());
        assert_eq!(o.code, 2, "{args:?}: {}{}", o.out, o.err);
    }
    assert_eq!(rig.opens(), 0);
}

#[test]
fn the_secret_appears_in_no_output_and_a_later_run_has_none() {
    let rig = Rig::none();
    let img = image();
    let wire = crate::common::Dir::new("secret-wire");
    let wire_path = wire.path("wire.pcapng");
    for (text, hex, source) in [
        (VALID, VALID_HEX, "ok"),
        (TOO_LONG, TOO_LONG_HEX, "invalid"),
    ] {
        let _ = source;
        let o = rig.run_secrets(
            &[
                "write",
                "--json",
                "--progress",
                "--wire-log",
                &wire_path,
                "--force-capture",
                "--secret-stdin",
                &img,
            ],
            from_stdin(text),
        );
        let seen = format!("{}{}", o.out, o.err);
        assert!(
            !seen.contains(text) && !seen.to_lowercase().contains(hex),
            "{seen}"
        );
        if wire.has("wire.pcapng") {
            let bytes = wire.get("wire.pcapng");
            assert!(!bytes.windows(text.len()).any(|w| w == text.as_bytes()));
        }
        let text_mode = rig.run_secrets(&["write", "--secret-stdin", &img], from_stdin(text));
        let seen = format!("{}{}", text_mode.out, text_mode.err);
        assert!(!seen.contains(text), "{seen}");
    }
    // two runs of one rig: the first gives a valid secret, the second none
    let first = rig.run_secrets(
        &["write", "--json", "--secret-stdin", &img],
        from_stdin(VALID),
    );
    assert_eq!(first.code, 0, "{}{}", first.out, first.err);
    let second = rig.run_secrets(&["write", "--json", &img], untouchable());
    assert_eq!(code_of(&second.out), "secret-missing");
}

#[test]
fn a_preset_secret_of_a_binding_is_used_once() {
    let rig = Rig::none();
    let img = image();
    let mut io = SecretIo::none();
    io.preset = Some(VALID.to_owned());
    let o = rig.run_secrets(&["write", "--json", &img], io);
    assert_eq!(o.code, 0, "{}{}", o.out, o.err);
    assert!(!o.out.contains(VALID) && !o.err.contains(VALID));
}
