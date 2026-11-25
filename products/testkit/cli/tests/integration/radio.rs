//! The radio subcommands without a port on the built binary: nothing is opened, the documented exit code comes back.
//! Only the serial toyclone radio is used: a USB radio without a port would scan for the device.

use crate::common::{run, Dir};

#[test]
fn identify_without_a_port_fails_and_names_the_flag() {
    let d = Dir::new("identify");
    let o = run(&d, &["identify", "--radio", "toyclone"]);
    assert_eq!(o.code, i32::from(rigpack_cli::FAILED));
    assert!(o.out.is_empty(), "{}", o.out);
    assert!(o.err.contains("--port"), "{}", o.err);
}

#[test]
fn read_without_a_port_is_not_implemented_and_writes_nothing() {
    let d = Dir::new("read");
    let (out, backups) = (d.path("out"), d.path("b"));
    let o = run(
        &d,
        &[
            "read",
            "--radio",
            "toyclone",
            "--model",
            "TC1A",
            "-o",
            &out,
            "--backup-dir",
            &backups,
        ],
    );
    assert_eq!(o.code, i32::from(rigpack_cli::NOT_IMPLEMENTED), "{}", o.err);
    assert!(o.err.contains("--port"), "{}", o.err);
    assert!(!d.has("out"));
}

#[test]
fn read_of_an_unknown_model_writes_nothing() {
    let d = Dir::new("read-unknown");
    let (out, backups) = (d.path("out"), d.path("b"));
    let o = run(
        &d,
        &[
            "read",
            "--radio",
            "toyclone",
            "--model",
            "NO-SUCH-MODEL",
            "-o",
            &out,
            "--backup-dir",
            &backups,
        ],
    );
    assert_eq!(o.code, i32::from(rigpack_cli::NOT_IMPLEMENTED), "{}", o.err);
    assert!(!d.has("out"));
}
