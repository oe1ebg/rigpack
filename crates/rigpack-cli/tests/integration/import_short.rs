//! A plain document that lists fewer slots than its table holds is refused by `import`, also over a template
//! (SPEC R5.11, ADR 0053): the message names `apply`, and no file is written.

use crate::common::{cli, root, s, Dir};

#[test]
fn import_refuses_a_short_slot_table_with_a_template_and_without() {
    let files = root("toyclone").join("files");
    let template = s(&files.join("image_a_basic.tcimg"));
    let doc = s(&files.join("image_a_basic.plain.json"));
    let d = Dir::new("import-short");
    let out = d.path("out.bin");
    let o = cli(&["import", &doc, "--template", &template, "-o", &out]);
    assert_eq!(o.code, 1, "{}", o.err);
    assert!(o.err.contains("apply"), "{}", o.err);
    assert!(!d.has("out.bin"));
    let o = cli(&["import", &doc, "-o", &out]);
    assert_eq!(o.code, 1, "{}", o.err);
    assert!(o.err.contains("apply"), "{}", o.err);
    assert!(!d.has("out.bin"));
    // a document without the identity key keeps the positional merge
    let case = root("toyclone").join("template/merge_edit_a");
    let o = cli(&[
        "import",
        &s(&case.join("document.json")),
        "--template",
        &s(&case.join("template.tcimg")),
        "-o",
        &out,
    ]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(
        d.get("out.bin"),
        std::fs::read(case.join("expected.bin")).unwrap()
    );
}
