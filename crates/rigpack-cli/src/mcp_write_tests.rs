//! Unit tests of the write tier (SPEC R14, G3): the plan table, the token rules, the order of the checks of
//! `radio_write`, and the write-tier extension tools. Every refusal says that nothing was opened or sent, and the
//! counting `RadioIo` proves it.

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
use std::time::Instant;

use serde_json::{json, Value};

use super::*;
use crate::mcp::tests::{Counted, Tmp, EXT_LOCK, PLAIN, WITH_EXT, W_EXT};
use crate::mcp::{call, table, Ctx};

fn args(v: Value) -> Args {
    v.as_object().unwrap().clone()
}

fn image_plan(file: &str, sha: &str) -> PlanKind {
    PlanKind::Image {
        port: Some("PORT1".into()),
        radio: "toyclone".into(),
        file: file.into(),
        sha256: sha.into(),
        options: WriteOptions::default(),
    }
}

/// Make every plan of the tier expire now, without a wait and without a short lifetime.
fn expire_all(t: &WriteTier) {
    let now = Instant::now();
    for p in t.plans.lock().unwrap().values_mut() {
        p.expires = now;
    }
}

#[test]
fn a_hundred_tokens_are_distinct_hex_of_at_least_128_bits() {
    let t = WriteTier::new(PathBuf::from("."));
    let all: BTreeSet<String> = (0..100).map(|_| t.token()).collect();
    assert_eq!(all.len(), 100);
    for x in &all {
        assert!(x.len() >= 32, "{x}");
        assert!(x.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')), "{x}");
    }
}

#[test]
fn a_token_is_single_use() {
    let t = WriteTier::new(PathBuf::from("."));
    let token = t.issue(image_plan("f", "s")).unwrap();
    assert_eq!(t.open_plans(), 1);
    assert!(t.take(&token).is_ok());
    assert_eq!(t.take(&token).unwrap_err(), TokenError::Unknown);
    assert_eq!(t.open_plans(), 0);
    assert_eq!(t.take("nope").unwrap_err(), TokenError::Unknown);
}

#[test]
fn an_expired_token_is_refused_and_gone() {
    let t = WriteTier::new(PathBuf::from("."));
    let token = t.issue(image_plan("f", "s")).unwrap();
    assert_eq!(t.open_plans(), 1);
    expire_all(&t);
    assert_eq!(t.open_plans(), 0);
    assert_eq!(t.take(&token).unwrap_err(), TokenError::Expired);
    assert_eq!(t.take(&token).unwrap_err(), TokenError::Unknown);
    assert!(t.refusal(&TokenError::Expired).contains("expired"));
    assert!(t.refusal(&TokenError::Unknown).contains("single use"));
}

#[test]
fn at_most_16_plans_wait_and_a_used_or_expired_one_makes_room() {
    let t = WriteTier::new(PathBuf::from("."));
    let tokens: Vec<String> = (0..MAX_OPEN_PLANS)
        .map(|_| t.issue(image_plan("f", "s")).unwrap())
        .collect();
    let e = t.issue(image_plan("f", "s")).unwrap_err();
    assert!(e.contains("16 plans wait"), "{e}");
    assert!(e.contains("Nothing was opened or sent"));
    t.take(&tokens[0]).unwrap();
    assert!(t.issue(image_plan("f", "s")).is_ok());
    let full = WriteTier::new(PathBuf::from("."));
    for _ in 0..MAX_OPEN_PLANS {
        full.issue(image_plan("f", "s")).unwrap();
    }
    assert!(full.issue(image_plan("f", "s")).is_err());
    expire_all(&full);
    assert!(full.issue(image_plan("f", "s")).is_ok());
}

#[test]
fn the_write_argv_carries_the_variant_confirmation_only_when_the_plan_did() {
    let plain = write_argv(None, "r", &WriteOptions::default(), None, "t");
    assert!(!plain.iter().any(|a| a.contains("confirm")));
    let o = WriteOptions {
        confirm_variant: true,
        ..WriteOptions::default()
    };
    let confirmed = write_argv(None, "r", &o, Some(std::path::Path::new("d")), "t");
    assert_eq!(
        confirmed,
        [
            "write",
            "--radio=r",
            "--live",
            "--backup-dir=d",
            "--confirm-variant",
            "--",
            "t"
        ]
    );
}

#[test]
fn the_host_values_reach_a_live_write_only_and_never_a_debug_print() {
    let o = WriteOptions {
        host_name: Some("secret-host".to_owned()),
        adapter_address: Some("02005e000001".to_owned()),
        ..WriteOptions::default()
    };
    let dry = write_argv(None, "r", &o, None, "t");
    assert!(!dry
        .iter()
        .any(|a| a.contains("host") || a.contains("adapter")));
    let live = write_argv(None, "r", &o, Some(std::path::Path::new("d")), "t");
    assert!(live.contains(&"--host-name=secret-host".to_owned()));
    assert!(live.contains(&"--adapter-address=02005e000001".to_owned()));
    assert!(!format!("{o:?}").contains("secret-host"));
}

#[test]
fn the_write_argv_is_dry_without_live_and_keeps_values_apart() {
    let o = WriteOptions {
        all_blocks: true,
        ..WriteOptions::default()
    };
    assert_eq!(
        write_argv(Some("--p"), "r", &o, None, "t"),
        [
            "write",
            "--port=--p",
            "--radio=r",
            "--all-blocks",
            "--",
            "t"
        ]
    );
    let live = write_argv(
        None,
        "r",
        &WriteOptions::default(),
        Some(Path::new("/b")),
        "--t",
    );
    assert_eq!(
        live,
        [
            "write",
            "--radio=r",
            "--live",
            "--backup-dir=/b",
            "--",
            "--t"
        ]
    );
}

/// Run a write tool against a counting `RadioIo`; returns the answer and what was opened.
fn run_tool(
    write: Option<&WriteTier>,
    product: &'static crate::Product,
    tool: &str,
    a: Value,
) -> (Result<Value, String>, usize) {
    let (counts, mut io) = Counted::new();
    let tools = table(product, true).unwrap();
    let mut ctx = Ctx {
        product,
        io: &mut io,
        write,
    };
    let r = call(&mut ctx, &tools, tool, &args(a));
    (r, counts.opens.get() + counts.listed.get())
}

fn says_nothing_was_sent(r: Result<Value, String>) {
    let e = r.unwrap_err();
    assert!(e.contains("Nothing was opened or sent"), "{e}");
}

#[test]
fn every_refusal_before_the_live_write_says_nothing_was_opened_or_sent() {
    let dir = Tmp::new("refuse");
    let backup = Tmp::new("refuse-backup");
    let tier = WriteTier::new(backup.0.clone());
    // no write tier
    let (r, opened) = run_tool(None, &PLAIN, "radio_write", json!({"token": "x"}));
    says_nothing_was_sent(r);
    assert_eq!(opened, 0);
    let (r, _) = run_tool(None, &PLAIN, "radio_write_plan", json!({"file": "f"}));
    says_nothing_was_sent(r);
    // an unknown token
    let (r, opened) = run_tool(Some(&tier), &PLAIN, "radio_write", json!({"token": "x"}));
    says_nothing_was_sent(r);
    assert_eq!(opened, 0);
    // a used token
    let file = dir.path("img");
    std::fs::write(&file, b"abc").unwrap();
    let sha = sha256_hex(b"abc");
    let token = tier.issue(image_plan("/nonexistent/gone", &sha)).unwrap();
    let (r, opened) = run_tool(Some(&tier), &PLAIN, "radio_write", json!({"token": token}));
    says_nothing_was_sent(r); // the planned file is gone
    assert_eq!(opened, 0);
    let (r, _) = run_tool(Some(&tier), &PLAIN, "radio_write", json!({"token": token}));
    says_nothing_was_sent(r); // and now the token is unknown
                              // a changed file: the token is gone, a retry is unknown
    let token = tier.issue(image_plan(&file, &sha)).unwrap();
    std::fs::write(&file, b"abd").unwrap();
    let (r, opened) = run_tool(Some(&tier), &PLAIN, "radio_write", json!({"token": token}));
    assert!(r
        .clone()
        .unwrap_err()
        .contains("has changed since the plan"));
    says_nothing_was_sent(r);
    assert_eq!(opened, 0);
    let (r, _) = run_tool(Some(&tier), &PLAIN, "radio_write", json!({"token": token}));
    assert!(r.unwrap_err().contains("unknown plan token"));
    // an expired token
    let short = WriteTier::new(backup.0.clone());
    let token = short.issue(image_plan(&file, &sha)).unwrap();
    expire_all(&short);
    let (r, opened) = run_tool(Some(&short), &PLAIN, "radio_write", json!({"token": token}));
    assert!(r.clone().unwrap_err().contains("expired"));
    says_nothing_was_sent(r);
    assert_eq!(opened, 0);
    assert_eq!(std::fs::read_dir(&backup.0).unwrap().count(), 0);
}

#[test]
fn a_busy_server_refuses_before_it_takes_the_token() {
    let tier = WriteTier::new(PathBuf::from("."));
    let token = tier.issue(image_plan("f", "s")).unwrap();
    {
        let _held = tier.running.lock().unwrap();
        let (r, opened) = run_tool(Some(&tier), &PLAIN, "radio_write", json!({"token": token}));
        let e = r.unwrap_err();
        assert!(e.contains("another write is running"), "{e}");
        assert!(e.contains("Nothing was opened or sent"));
        assert_eq!(opened, 0);
    }
    assert_eq!(tier.open_plans(), 1);
    assert!(tier.take(&token).is_ok());
}

#[test]
fn a_plan_that_the_dry_run_cannot_make_issues_no_token() {
    let dir = Tmp::new("plan");
    let tier = WriteTier::new(dir.0.clone());
    let junk = dir.path("junk");
    std::fs::write(&junk, b"not an image").unwrap();
    for a in [
        json!({"file": "/nonexistent/img"}),
        json!({"file": junk}),
        json!({"file": junk, "radio": "nope"}),
        json!({"file": junk, "port": "  "}),
    ] {
        let (r, opened) = run_tool(Some(&tier), &PLAIN, "radio_write_plan", a);
        says_nothing_was_sent(r);
        assert_eq!(opened, 0);
        assert_eq!(tier.open_plans(), 0);
    }
}

// ---- write-tier extension tools ----------------------------------------------------------------------------------------

#[test]
fn a_write_tier_extension_plans_with_a_dry_run_and_writes_live_with_the_token() {
    let _lock = EXT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Tmp::new("ext");
    let backup = Tmp::new("ext-backup");
    let tier = WriteTier::new(backup.0.clone());
    let input = dir.path("in.bin");
    std::fs::write(&input, b"abc").unwrap();
    let (live0, runs0) = (
        W_EXT.live_runs.load(Ordering::SeqCst),
        W_EXT.runs.load(Ordering::SeqCst),
    );
    let (r, opened) = run_tool(
        Some(&tier),
        &WITH_EXT,
        "wtool",
        json!({"file": input, "count": 2, "tag": ["a"], "loud": true}),
    );
    let plan = r.unwrap();
    assert_eq!(opened, 0);
    assert_eq!(plan["live"], false);
    assert_eq!(plan["token_valid_seconds"], 600);
    let token = plan["plan_token"].as_str().unwrap().to_owned();
    assert_eq!(W_EXT.runs.load(Ordering::SeqCst), runs0 + 1);
    assert_eq!(W_EXT.live_runs.load(Ordering::SeqCst), live0);
    // an unknown token and a changed file are refused before the extension runs live
    let (r, _) = run_tool(Some(&tier), &WITH_EXT, "radio_write", json!({"token": "x"}));
    says_nothing_was_sent(r);
    assert_eq!(W_EXT.live_runs.load(Ordering::SeqCst), live0);
    let token2 = run_tool(Some(&tier), &WITH_EXT, "wtool", json!({"file": input}))
        .0
        .unwrap()["plan_token"]
        .as_str()
        .unwrap()
        .to_owned();
    // the live write
    let (r, _) = run_tool(
        Some(&tier),
        &WITH_EXT,
        "radio_write",
        json!({"token": token}),
    );
    let done = r.unwrap();
    assert_eq!(done["live"], true);
    assert_eq!(done["backup_dir"], backup.0.display().to_string());
    assert_eq!(done["count"], "2");
    assert_eq!(done["tags"], json!(["a"]));
    assert_eq!(W_EXT.live_runs.load(Ordering::SeqCst), live0 + 1);
    // a second use is refused
    let (r, _) = run_tool(
        Some(&tier),
        &WITH_EXT,
        "radio_write",
        json!({"token": token}),
    );
    assert!(r.unwrap_err().contains("unknown plan token"));
    // a changed input file
    std::fs::write(&input, b"changed").unwrap();
    let (r, _) = run_tool(
        Some(&tier),
        &WITH_EXT,
        "radio_write",
        json!({"token": token2}),
    );
    assert!(r.unwrap_err().contains("has changed since the plan"));
    assert_eq!(W_EXT.live_runs.load(Ordering::SeqCst), live0 + 1);
}

#[test]
fn a_fixed_argument_is_used_by_the_dry_run_and_the_live_run_of_a_write_tier_extension() {
    use crate::mcp::tests::{FW_EXT, P_FIXED};
    let _lock = EXT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let backup = Tmp::new("ext-fixed");
    let tier = WriteTier::new(backup.0.clone());
    let (r, _) = run_tool(
        Some(&tier),
        &P_FIXED,
        "fwtool",
        json!({"file": "f", "loud": true}),
    );
    assert!(r.unwrap_err().contains("unknown argument"));
    assert_eq!(FW_EXT.runs.load(Ordering::SeqCst), 0);
    let (r, _) = run_tool(Some(&tier), &P_FIXED, "fwtool", json!({"file": "f"}));
    let plan = r.unwrap();
    assert_eq!(
        (plan["loud"].clone(), plan["count"].clone()),
        (json!(true), json!("7"))
    );
    let token = plan["plan_token"].as_str().unwrap().to_owned();
    let (r, _) = run_tool(
        Some(&tier),
        &P_FIXED,
        "radio_write",
        json!({"token": token}),
    );
    let done = r.unwrap();
    assert_eq!(done["live"], true);
    assert_eq!(
        (done["loud"].clone(), done["count"].clone()),
        (json!(true), json!("7"))
    );
}

#[test]
fn a_refused_extension_dry_run_issues_no_token_and_a_refused_live_run_burns_it() {
    let _lock = EXT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let backup = Tmp::new("ext-refuse");
    let tier = WriteTier::new(backup.0.clone());
    let (r, _) = run_tool(
        Some(&tier),
        &WITH_EXT,
        "wtool",
        json!({"file": "/nonexistent/x", "count": 99}),
    );
    says_nothing_was_sent(r);
    assert_eq!(tier.open_plans(), 0);
    // no write tier: the tool is not in a read-only table, and the plan function refuses
    let (counts, mut io) = Counted::new();
    let mut ctx = Ctx {
        product: &WITH_EXT,
        io: &mut io,
        write: None,
    };
    says_nothing_was_sent(ext_plan(&mut ctx, 0, &args(json!({"file": "x"}))));
    assert_eq!(counts.opens.get(), 0);
    let ro = table(&WITH_EXT, false).unwrap();
    assert!(call(&mut ctx, &ro, "wtool", &args(json!({"file": "x"}))).is_err());
    // a live refusal carries the exit code
    let token = tier
        .issue(PlanKind::Ext {
            tool: "wtool".into(),
            argv: vec!["--count=99".into(), "--".into(), "x".into()],
            hashes: vec![],
        })
        .unwrap();
    let (r, _) = run_tool(
        Some(&tier),
        &WITH_EXT,
        "radio_write",
        json!({"token": token}),
    );
    let e = r.unwrap_err();
    assert!(
        e.contains("the tool refused") && e.contains("exit code 4"),
        "{e}"
    );
    assert_eq!(tier.open_plans(), 0);
}

#[test]
fn the_token_never_reaches_a_file() {
    let backup = Tmp::new("tokenfile");
    let tier = WriteTier::new(backup.0.clone());
    let token = tier.issue(image_plan("f", "s")).unwrap();
    assert_eq!(std::fs::read_dir(&backup.0).unwrap().count(), 0);
    assert!(!format!("{:?}", tier.refusal(&TokenError::Unknown)).contains(&token));
}

#[test]
fn the_restore_command_line_passes_every_value_as_an_option_and_the_file_after_dashes() {
    use super::{restore_argv, WriteOptions};
    let items = vec![
        ("squelch".to_owned(), serde_json::json!(4)),
        ("backlight".to_owned(), serde_json::json!("high")),
    ];
    let dry = restore_argv(
        Some("/dev/x"),
        "toyclone",
        &items,
        &WriteOptions::default(),
        None,
        "f.bin",
    );
    assert_eq!(
        dry,
        [
            "restore",
            "--port=/dev/x",
            "--radio=toyclone",
            "--set=squelch=4",
            "--set=backlight=\"high\"",
            "--",
            "f.bin"
        ]
    );
    let options = WriteOptions {
        host_name: Some("h".into()),
        ..WriteOptions::default()
    };
    let live = restore_argv(
        None,
        "toyclone",
        &[],
        &options,
        Some(std::path::Path::new("/bk")),
        "f.bin",
    );
    assert!(live.contains(&"--live".to_owned()) && live.contains(&"--backup-dir=/bk".to_owned()));
    assert!(live.contains(&"--host-name=h".to_owned()));
}

#[test]
fn the_argv_of_write_and_restore_carry_allow_unverified_only_when_the_plan_did() {
    let plain = write_argv(None, "r", &WriteOptions::default(), None, "t");
    assert!(!plain.iter().any(|a| a.contains("unverified")));
    let o = WriteOptions {
        allow_unverified: true,
        ..WriteOptions::default()
    };
    assert!(write_argv(None, "r", &o, None, "t").contains(&"--allow-unverified".to_owned()));
    assert!(
        write_argv(None, "r", &o, Some(std::path::Path::new("d")), "t")
            .contains(&"--allow-unverified".to_owned())
    );
    let none = restore_argv(None, "r", &[], &WriteOptions::default(), None, "t");
    assert!(!none.iter().any(|a| a.contains("unverified")));
    let some = restore_argv(None, "r", &[], &o, Some(std::path::Path::new("d")), "t");
    assert!(some.contains(&"--allow-unverified".to_owned()));
    assert!(format!("{o:?}").contains("allow_unverified: true"));
}

#[test]
fn the_write_argv_carries_clone_only_when_the_plan_did_and_a_restore_never_does() {
    let plain = write_argv(None, "r", &WriteOptions::default(), None, "t");
    assert!(!plain.iter().any(|a| a.contains("clone")));
    let o = WriteOptions {
        clone: true,
        ..WriteOptions::default()
    };
    assert!(write_argv(None, "r", &o, None, "t").contains(&"--clone".to_owned()));
    assert!(
        write_argv(None, "r", &o, Some(std::path::Path::new("d")), "t")
            .contains(&"--clone".to_owned())
    );
    let restore = restore_argv(None, "r", &[], &o, Some(std::path::Path::new("d")), "t");
    assert!(!restore.iter().any(|a| a.contains("clone")));
    assert!(format!("{o:?}").contains("clone: true"));
}

#[test]
fn the_write_argv_carries_allow_secret_change_only_when_the_plan_did_and_a_restore_never_does() {
    let plain = write_argv(None, "r", &WriteOptions::default(), None, "t");
    assert!(!plain.iter().any(|a| a.contains("secret")));
    let o = WriteOptions {
        allow_secret_change: true,
        ..WriteOptions::default()
    };
    assert!(write_argv(None, "r", &o, None, "t").contains(&"--allow-secret-change".to_owned()));
    assert!(
        write_argv(None, "r", &o, Some(std::path::Path::new("d")), "t")
            .contains(&"--allow-secret-change".to_owned())
    );
    let restore = restore_argv(None, "r", &[], &o, Some(std::path::Path::new("d")), "t");
    assert!(!restore.iter().any(|a| a.contains("secret")));
    assert!(format!("{o:?}").contains("allow_secret_change: true"));
}

#[test]
fn the_write_and_restore_argv_carry_the_operator_values_of_their_plan_only() {
    let plain = write_argv(None, "r", &WriteOptions::default(), None, "t");
    assert!(!plain.iter().any(|a| a.contains("operator")));
    let o = WriteOptions {
        operator_values: vec![("unit".to_owned(), "1234".to_owned())],
        ..WriteOptions::default()
    };
    for live in [None, Some(std::path::Path::new("d"))] {
        assert!(
            write_argv(None, "r", &o, live, "t").contains(&"--operator-value=unit=1234".to_owned())
        );
    }
    // another plan's options carry other values: nothing is inherited from the first
    let second = WriteOptions::default();
    assert!(!write_argv(None, "r", &second, None, "t")
        .iter()
        .any(|a| a.contains("operator")));
    for live in [None, Some(std::path::Path::new("d"))] {
        let restore = restore_argv(None, "r", &[], &o, live, "t");
        assert!(restore.contains(&"--operator-value=unit=1234".to_owned()));
        let none = restore_argv(None, "r", &[], &second, live, "t");
        assert!(!none.iter().any(|a| a.contains("operator")));
    }
    assert!(format!("{o:?}").contains("operator_values"));
}

#[test]
fn the_operator_values_argument_takes_integers_and_decimal_strings_only() {
    let args = |v: serde_json::Value| {
        let mut m = serde_json::Map::new();
        m.insert("operator_values".to_owned(), v);
        m
    };
    assert!(super::operator_values(&serde_json::Map::new())
        .unwrap()
        .is_empty());
    let ok = super::operator_values(&args(serde_json::json!({"b": 7, "a": "0042"}))).unwrap();
    assert_eq!(
        ok,
        vec![
            ("a".to_owned(), "0042".to_owned()),
            ("b".to_owned(), "7".to_owned())
        ]
    );
    for bad in [
        serde_json::json!([1]),
        serde_json::json!({"a": -1}),
        serde_json::json!({"a": 1.5}),
        serde_json::json!({"a": true}),
    ] {
        assert!(super::operator_values(&args(bad)).is_err());
    }
}

#[test]
fn the_write_argv_carries_the_expected_plan_to_a_live_write_only() {
    let o = WriteOptions {
        expected_plan: Some("a".repeat(64)),
        ..WriteOptions::default()
    };
    let want = format!("--expected-plan={}", "a".repeat(64));
    assert!(!write_argv(None, "r", &o, None, "t").contains(&want));
    assert!(write_argv(None, "r", &o, Some(Path::new("d")), "t").contains(&want));
    assert!(!restore_argv(None, "r", &[], &o, Some(Path::new("d")), "t")
        .iter()
        .any(|a| a.contains("expected-plan")));
}

static TC_RADIOS: [crate::RadioEntry; 1] =
    [crate::RadioEntry::of::<rigpack_pack_toyclone::gate::TcGate>(|_| None)];

/// The plain test product with one radio, so that `radio_write` reaches the core.
static WITH_RADIO: crate::Product = crate::Product {
    name: "toykit",
    version: "1.2.3",
    about: "A test product",
    kit: PLAIN.kit,
    extensions: &[],
    radios: &TC_RADIOS,
};

#[test]
fn a_token_with_another_planned_digest_ends_with_plan_differs_and_opens_nothing() {
    let dir = std::env::temp_dir().join(format!("rigpack-mcp-plan-{}", std::process::id()));
    let backups = dir.join("bk");
    std::fs::create_dir_all(&backups).unwrap();
    let image = std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../conformance/toyclone/files/image_a_edit.tcimg"),
    )
    .unwrap();
    let file = dir.join("image.tcimg");
    std::fs::write(&file, &image).unwrap();
    let tier = WriteTier::new(backups.clone());
    let token = tier
        .issue(PlanKind::Image {
            port: Some("PORT1".into()),
            radio: "toyclone".into(),
            file: file.to_string_lossy().into_owned(),
            sha256: sha256_hex(&image),
            options: WriteOptions {
                expected_plan: Some("0".repeat(64)),
                ..WriteOptions::default()
            },
        })
        .unwrap();
    // the opener of this `RadioIo` has no session: a run that opened the line would end with an I/O error instead
    let (r, _) = run_tool(
        Some(&tier),
        &WITH_RADIO,
        "radio_write",
        json!({"token": token}),
    );
    let e = r.unwrap_err();
    assert!(e.contains("plan-differs"), "{e}");
    assert_eq!(std::fs::read_dir(&backups).unwrap().count(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}
