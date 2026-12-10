//! No way to put a fake radio behind the command line (SPEC R13, G3). This test runs in a normal build, with no
//! integration feature: the real entry point has no option that selects a scripted or fake transport, and the source
//! of the crate holds nothing that could open one, build a frame, run a session loop or read the environment.

use std::path::Path;

use rigpack_cli::Product;
use rigpack_codec::Kit;
use rigpack_pack_toyclone::TOYCLONE;

static KIT: Kit = Kit::new(&[&TOYCLONE]);

static PRODUCT: Product = Product {
    name: "toykit",
    version: "0",
    about: "A product without radios",
    kit: &KIT,
    extensions: &[],
    radios: &[],
};

fn run(args: &[&str]) -> (u8, String, String) {
    let mut full = vec!["toykit".to_owned()];
    full.extend(args.iter().map(|s| (*s).to_owned()));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = rigpack_cli::run(&PRODUCT, &full, &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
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
        assert!(out.is_empty());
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
    assert!(names.len() >= 12, "{names:?}");
    for name in names {
        let (code, text, _) = run(&[&name, "--help"]);
        assert_eq!(code, 0, "{name}");
        let text = text.to_lowercase();
        for word in ["transcript", "fake", "script"] {
            assert!(!text.contains(word), "{name} --help names {word}: {text}");
        }
    }
}

fn sources(dir: &Path, out: &mut Vec<(String, String)>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            sources(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs")
            && !p
                .file_name()
                .unwrap()
                .to_string_lossy()
                .ends_with("tests.rs")
        {
            out.push((
                p.display().to_string(),
                std::fs::read_to_string(&p).unwrap(),
            ));
        }
    }
}

#[test]
fn the_source_has_no_environment_session_loop_frame_or_fake() {
    let mut all = Vec::new();
    sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut all);
    assert!(all.len() >= 10, "{} files", all.len());
    for (file, text) in &all {
        // the one file that locates the user's folder may read the environment (ADR 0022); see the next test
        // so may secret.rs, for the one read named by --secret-env; see the test after the next
        let words: &[&str] = if file.ends_with("backup_dir.rs") || file.ends_with("secret.rs") {
            &["run_session(", "GatedFrame", "FakeOpener"]
        } else {
            &["env::var", "run_session(", "GatedFrame", "FakeOpener"]
        };
        for word in words {
            assert!(!text.contains(word), "{file} holds {word}");
        }
    }
}

fn src(name: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(name)).unwrap()
}

#[test]
fn only_backup_dir_reads_the_environment_and_only_the_three_standard_variables() {
    let text = src("backup_dir.rs");
    // exactly one read of the process environment, of a name that the function limits to the three
    assert_eq!(text.matches("env::").count(), 1, "one use of std::env");
    assert_eq!(text.matches("std::env::var_os(name)").count(), 1);
    let mut names: Vec<&str> = text
        .split("var(\"")
        .skip(1)
        .filter_map(|t| t.split('"').next())
        .collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names, ["APPDATA", "HOME", "XDG_DATA_HOME"]);
    assert!(text.contains("matches!(name, \"HOME\" | \"XDG_DATA_HOME\" | \"APPDATA\")"));
}

#[test]
fn secret_rs_has_one_environment_read_and_its_name_comes_only_from_the_option() {
    let text = src("secret.rs");
    assert_eq!(text.matches("env::var").count(), 1, "one env::var read");
    assert_eq!(text.matches("std::env::var(name)").count(), 1);
    // no literal name: the read sits in a closure whose argument is the name given by --secret-env
    assert!(!text.contains("var(\""), "a literal variable name");
    // the reader is called once, with the name taken from the --secret-env option
    assert_eq!(text.matches("(io.secrets.env)(name)").count(), 1);
    assert!(text.contains("else if let Some(name) = env {"));
}

#[test]
fn the_backup_paths_never_name_the_temp_directory() {
    for file in [
        "radio.rs",
        "radio_write.rs",
        "mcp_write.rs",
        "backup_dir.rs",
    ] {
        assert!(!src(file).contains("temp_dir"), "{file} holds temp_dir");
    }
}

#[test]
fn the_mcp_sources_reach_radios_only_through_the_crates_run_with() {
    for file in ["mcp.rs", "mcp_write.rs"] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(file);
        let text = std::fs::read_to_string(&path).unwrap();
        for word in [
            "rigpack_io",
            "Driver",
            "Opener",
            "env::var",
            "env::args",
            "StreamTransport",
            "run_session",
        ] {
            assert!(!text.contains(word), "{file} holds {word}");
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
