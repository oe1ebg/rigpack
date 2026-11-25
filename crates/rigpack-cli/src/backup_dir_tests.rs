use super::*;

/// An absolute base that exists on every OS, built from the platform, with no literal path.
fn base() -> PathBuf {
    std::env::temp_dir()
}

fn vars(pairs: Vec<(&'static str, PathBuf)>) -> impl Fn(&str) -> Option<OsString> {
    move |name: &str| {
        pairs
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.clone().into_os_string())
    }
}

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let p = base().join(format!("rigpack-bd-ut-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        Dir(p)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn darwin_uses_home_library() {
    let h = base();
    let got = data_base(Os::Darwin, &vars(vec![("HOME", h.clone())])).unwrap();
    assert_eq!(got, h.join("Library").join("Application Support"));
}

#[test]
fn unix_prefers_xdg_then_home() {
    let h = base();
    let x = base().join("xdg");
    let got = data_base(
        Os::Unix,
        &vars(vec![("HOME", h.clone()), ("XDG_DATA_HOME", x.clone())]),
    )
    .unwrap();
    assert_eq!(got, x);
    let got = data_base(Os::Unix, &vars(vec![("HOME", h.clone())])).unwrap();
    assert_eq!(got, h.join(".local").join("share"));
}

#[test]
fn unix_ignores_relative_xdg() {
    let h = base();
    let got = data_base(Os::Unix, &|n: &str| match n {
        "XDG_DATA_HOME" => Some(OsString::from("relative")),
        "HOME" => Some(h.clone().into_os_string()),
        _ => None,
    })
    .unwrap();
    assert_eq!(got, h.join(".local").join("share"));
}

#[test]
fn windows_uses_appdata() {
    let a = base();
    let got = data_base(Os::Windows, &vars(vec![("APPDATA", a.clone())])).unwrap();
    assert_eq!(got, a);
}

#[test]
fn missing_empty_or_relative_variables_are_errors() {
    for os in [Os::Darwin, Os::Unix, Os::Windows] {
        assert!(data_base(os, &|_: &str| None).is_err());
        assert!(data_base(os, &|_: &str| Some(OsString::new())).is_err());
        assert!(data_base(os, &|_: &str| Some(OsString::from("relative"))).is_err());
    }
    let e = data_base(Os::Unix, &|_: &str| None).unwrap_err();
    assert!(e.contains("--backup-dir"), "{e}");
}

#[test]
fn system_var_knows_only_three_names() {
    assert!(system_var("RIGPACK_SOMETHING_ELSE").is_none());
    assert!(system_var("PATH").is_none());
}

#[test]
fn default_dir_is_product_backups() {
    let b = base();
    let got = default_backup_dir("prod", &b).unwrap();
    assert_eq!(got, b.join("prod").join("backups"));
}

#[test]
fn default_dir_rejects_unusable_product_names() {
    let b = base();
    for bad in ["", "..", ".", "a/b", "a\\b"] {
        let e = default_backup_dir(bad, &b).unwrap_err();
        assert!(e.contains("--backup-dir"), "{bad:?}: {e}");
    }
}

#[test]
fn ready_creates_a_missing_folder_and_leaves_no_probe() {
    let d = Dir::new("create");
    let sub = d.0.join("a").join("b");
    ready(&sub).unwrap();
    assert!(sub.is_dir());
    assert_eq!(std::fs::read_dir(&sub).unwrap().count(), 0);
    ready(&sub).unwrap();
}

#[cfg(unix)]
#[test]
fn ready_creates_with_mode_0700() {
    use std::os::unix::fs::PermissionsExt;
    let d = Dir::new("mode");
    ready(&d.0).unwrap();
    let mode = std::fs::metadata(&d.0).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
}

#[test]
fn ready_refuses_a_file() {
    let d = Dir::new("file");
    std::fs::create_dir_all(&d.0).unwrap();
    let f = d.0.join("plain");
    std::fs::write(&f, b"x").unwrap();
    let e = ready(&f).unwrap_err();
    assert!(
        e.contains("not a folder") && e.contains("--backup-dir"),
        "{e}"
    );
}

#[test]
fn ready_refuses_when_the_parent_is_a_file() {
    let d = Dir::new("parent");
    std::fs::create_dir_all(&d.0).unwrap();
    let f = d.0.join("plain");
    std::fs::write(&f, b"x").unwrap();
    let e = ready(&f.join("sub")).unwrap_err();
    assert!(
        e.contains("cannot be created") && e.contains("--backup-dir"),
        "{e}"
    );
}
