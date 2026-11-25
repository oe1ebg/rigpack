//! No way to put a fake radio behind the test product's binary (SPEC R13, R7, G3). This test runs in a normal build,
//! with no integration feature, on the real binary: it has no option that selects a scripted or fake transport. No
//! test here opens a port or a device.

use std::process::Command;

fn run(args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_rigpack-testkit"))
        .args(args)
        .output()
        .unwrap();
    (
        o.status.code().unwrap(),
        String::from_utf8(o.stdout).unwrap(),
        String::from_utf8(o.stderr).unwrap(),
    )
}

#[test]
fn a_test_transcript_or_fake_option_is_a_usage_error() {
    let base = ["read", "--radio", "r", "--model", "m", "-o", "o"];
    for extra in [
        vec!["--test-transcript", "x"],
        vec!["--fake"],
        vec!["--script", "x"],
        vec!["--transcript", "x"],
    ] {
        let args: Vec<&str> = base.iter().copied().chain(extra.iter().copied()).collect();
        let (code, out, _) = run(&args);
        assert_eq!(code, 2, "{args:?}");
        assert!(out.is_empty(), "{args:?}");
    }
    let (code, _, _) = run(&["write", "f", "--fake"]);
    assert_eq!(code, 2);
}

#[test]
fn no_built_in_subcommand_names_a_transcript_fake_or_script_argument() {
    let (code, help, _) = run(&["--help"]);
    assert_eq!(code, 0);
    let names: Vec<String> = help
        .lines()
        .skip_while(|l| !l.starts_with("Commands:"))
        .skip(1)
        .take_while(|l| l.starts_with("  "))
        .filter_map(|l| l.split_whitespace().next().map(str::to_owned))
        .filter(|n| n != "help")
        .collect();
    assert!(names.len() >= 13, "{names:?}");
    for name in names {
        let (code, text, _) = run(&[&name, "--help"]);
        assert_eq!(code, 0, "{name}");
        let text = text.to_lowercase();
        for word in ["transcript", "fake", "script"] {
            assert!(!text.contains(word), "{name} --help names {word}: {text}");
        }
    }
}

#[test]
fn the_mcp_help_names_no_test_transport_option() {
    let (code, text, _) = run(&["mcp", "--help"]);
    assert_eq!(code, 0);
    assert!(!text.contains("not implemented"), "{text}");
    let text = text.to_lowercase();
    for word in ["transcript", "fake", "script", "test"] {
        assert!(!text.contains(word), "mcp --help names {word}: {text}");
    }
}

#[test]
fn the_manifest_has_one_feature_and_no_rigpack_io() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")).unwrap();
    let section = |name: &str| -> Vec<String> {
        text.lines()
            .skip_while(|l| l.trim() != name)
            .skip(1)
            .take_while(|l| !l.trim_start().starts_with('['))
            .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
            .map(|l| l.trim().to_owned())
            .collect()
    };
    let features = section("[features]");
    assert_eq!(features, ["integration = []"], "{features:?}");
    let deps = section("[dependencies]");
    assert!(!deps.is_empty());
    assert!(deps.iter().all(|d| !d.contains("rigpack-io")), "{deps:?}");
}
