//! The pure default-folder rules (ADR 0022). Values are judged by the OS family that is given, so every family runs on
//! every host: unix-style values are `/` plus a neutral name, Windows-style values are UNC names built at run time, and
//! the one value that is a real path of the host comes from `std::env::temp_dir()`.

use std::collections::HashMap;
use std::path::PathBuf;

use crate::backup_dir::{data_base, default_backup_dir, default_dir_for, Os};

fn base() -> PathBuf {
    std::env::temp_dir()
}

/// An absolute value for the unix families.
fn rooted(name: &str) -> String {
    format!("/{name}")
}

/// An absolute value for the Windows family (a UNC name).
fn unc(name: &str) -> String {
    format!("{0}{0}host{0}{name}", '\\')
}

/// A drive-style value, built from parts so no drive-letter path is written out.
fn drive(letter: char, sep: char, rest: &str) -> String {
    format!("{letter}:{sep}{rest}")
}

fn vars(pairs: &[(&str, String)]) -> impl Fn(&str) -> Option<String> {
    let map: HashMap<String, String> = pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect();
    move |name| map.get(name).cloned()
}

#[test]
fn os_names_map_to_families() {
    assert_eq!(Os::from_platform("darwin"), Os::Darwin);
    assert_eq!(Os::from_platform("win32"), Os::Windows);
    assert_eq!(Os::from_platform("linux"), Os::Unix);
    assert_eq!(Os::from_platform(""), Os::Unix);
    let cur = Os::current();
    if cfg!(target_os = "macos") {
        assert_eq!(cur, Os::Darwin);
    } else if cfg!(windows) {
        assert_eq!(cur, Os::Windows);
    } else {
        assert_eq!(cur, Os::Unix);
    }
}

#[test]
fn absolute_is_judged_by_the_family() {
    assert!(Os::Unix.is_absolute(&rooted("a")));
    assert!(Os::Darwin.is_absolute(&rooted("a")));
    assert!(!Os::Unix.is_absolute("a/b"));
    assert!(!Os::Unix.is_absolute(&unc("a")));
    assert!(Os::Windows.is_absolute(&unc("a")));
    assert!(Os::Windows.is_absolute(&drive('q', '\\', "a")));
    assert!(Os::Windows.is_absolute(&drive('q', '/', "a")));
    assert!(!Os::Windows.is_absolute("q:"));
    assert!(!Os::Windows.is_absolute("q"));
    assert!(!Os::Windows.is_absolute(&drive('1', '\\', "a")));
    assert!(!Os::Windows.is_absolute("a\\b"));
    assert!(!Os::Windows.is_absolute(&rooted("a")));
}

#[test]
fn join_uses_the_separator_of_the_family() {
    assert_eq!(Os::Unix.join("/a", "b"), "/a/b");
    assert_eq!(Os::Unix.join("/a/", "b"), "/a/b");
    assert_eq!(Os::Windows.join("\\\\h\\s", "b"), "\\\\h\\s\\b");
    assert_eq!(Os::Windows.join("\\\\h\\s\\", "b"), "\\\\h\\s\\b");
    let d = drive('q', '/', "a/");
    assert_eq!(Os::Windows.join(&d, "b"), format!("{d}b"));
}

#[test]
fn unix_prefers_an_absolute_xdg_data_home() {
    let (x, h) = (rooted("xdg-a"), rooted("home-a"));
    let var = vars(&[("XDG_DATA_HOME", x.clone()), ("HOME", h)]);
    assert_eq!(data_base(Os::Unix, &var).unwrap(), x);
}

#[test]
fn unix_falls_back_to_home_local_share() {
    let h = rooted("home-a");
    let expected = format!("{h}/.local/share");
    // missing, empty and relative XDG_DATA_HOME all fall back
    let missing = vars(&[("HOME", h.clone())]);
    assert_eq!(data_base(Os::Unix, &missing).unwrap(), expected);
    let empty = vars(&[("XDG_DATA_HOME", String::new()), ("HOME", h.clone())]);
    assert_eq!(data_base(Os::Unix, &empty).unwrap(), expected);
    let relative = vars(&[("XDG_DATA_HOME", "rel/dir".to_owned()), ("HOME", h)]);
    assert_eq!(data_base(Os::Unix, &relative).unwrap(), expected);
}

#[test]
fn unix_without_a_usable_home_is_an_error() {
    for var in [
        vars(&[]),
        vars(&[("HOME", String::new())]),
        vars(&[("HOME", "rel".to_owned())]),
    ] {
        let e = data_base(Os::Unix, &var).unwrap_err();
        assert!(e.contains("HOME") && e.contains("--backup-dir"), "{e}");
    }
}

#[test]
fn darwin_uses_application_support_and_ignores_xdg() {
    let (h, x) = (rooted("home-a"), rooted("xdg-a"));
    let var = vars(&[("HOME", h.clone()), ("XDG_DATA_HOME", x)]);
    assert_eq!(
        data_base(Os::Darwin, &var).unwrap(),
        format!("{h}/Library/Application Support")
    );
}

#[test]
fn darwin_without_a_usable_home_is_an_error() {
    for var in [
        vars(&[]),
        vars(&[("HOME", String::new())]),
        vars(&[("HOME", "rel".to_owned())]),
    ] {
        let e = data_base(Os::Darwin, &var).unwrap_err();
        assert!(e.contains("HOME"), "{e}");
    }
}

#[test]
fn windows_uses_appdata_resolved_by_its_family() {
    let a = unc("appdata-a");
    let var = vars(&[("APPDATA", a.clone()), ("HOME", rooted("home-a"))]);
    assert_eq!(data_base(Os::Windows, &var).unwrap(), a);
}

#[test]
fn windows_without_a_usable_appdata_is_an_error() {
    for var in [
        vars(&[("HOME", rooted("home-a"))]),
        vars(&[("APPDATA", String::new())]),
        vars(&[("APPDATA", "rel".to_owned())]),
        // a unix-style value is not absolute on Windows
        vars(&[("APPDATA", rooted("appdata-a"))]),
    ] {
        let e = data_base(Os::Windows, &var).unwrap_err();
        assert!(e.contains("APPDATA") && e.contains("--backup-dir"), "{e}");
    }
}

#[test]
fn default_backup_dir_is_product_backups() {
    let b = base();
    let b = b.to_str().unwrap();
    let got = default_backup_dir(Os::current(), "prod", b).unwrap();
    // the host's own path API gives the same folder as the family's join, up to the separator
    let expected = PathBuf::from(b).join("prod").join("backups");
    assert_eq!(PathBuf::from(&got), expected);
    assert_eq!(
        default_backup_dir(Os::Unix, "prod", "/x").unwrap(),
        "/x/prod/backups"
    );
    assert_eq!(
        default_backup_dir(Os::Windows, "prod", &unc("x")).unwrap(),
        format!("{}\\prod\\backups", unc("x"))
    );
}

#[test]
fn default_backup_dir_rejects_unusable_product_names() {
    for bad in ["", ".", "..", "a/b", "a\\b", "a\0b"] {
        let e = default_backup_dir(Os::Unix, bad, "/x").unwrap_err();
        assert!(e.contains("--backup-dir"), "{bad:?}: {e}");
    }
}

#[test]
fn default_dir_for_combines_both_steps() {
    let h = rooted("home-a");
    let var = vars(&[("HOME", h.clone())]);
    assert_eq!(
        default_dir_for(Os::Unix, "prod", &var).unwrap(),
        format!("{h}/.local/share/prod/backups")
    );
    assert_eq!(
        default_dir_for(Os::Darwin, "prod", &var).unwrap(),
        format!("{h}/Library/Application Support/prod/backups")
    );
    let a = unc("appdata-a");
    let var = vars(&[("APPDATA", a.clone())]);
    assert_eq!(
        default_dir_for(Os::Windows, "prod", &var).unwrap(),
        format!("{a}\\prod\\backups")
    );
    assert!(default_dir_for(Os::Unix, "prod", &vars(&[])).is_err());
    assert!(default_dir_for(Os::Unix, "a/b", &var).is_err());
}
