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
        for word in ["env::var", "run_session(", "GatedFrame", "FakeOpener"] {
            assert!(!text.contains(word), "{file} holds {word}");
        }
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
