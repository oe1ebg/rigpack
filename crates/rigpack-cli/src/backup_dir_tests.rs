use super::*;

/// An absolute base that exists on every OS, built from the platform, with no literal path.
fn base() -> PathBuf {
    std::env::temp_dir()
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
fn system_var_knows_only_three_names() {
    assert!(system_var("RIGPACK_SOMETHING_ELSE").is_none());
    assert!(system_var("PATH").is_none());
}

#[test]
fn default_dir_is_product_backups_and_rejects_bad_names() {
    let b = base();
    assert_eq!(
        default_dir("prod", &b).unwrap(),
        b.join("prod").join("backups")
    );
    let e = default_dir("a/b", &b).unwrap_err();
    assert!(e.contains("--backup-dir"), "{e}");
}

#[test]
fn system_data_base_is_absolute_or_names_the_option() {
    match system_data_base() {
        Ok(p) => assert!(p.is_absolute()),
        Err(e) => assert!(e.contains("--backup-dir"), "{e}"),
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

/// Make `dir` read-only; false when the process can write anyway (for example as root).
#[cfg(unix)]
fn read_only(dir: &std::path::Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o500)).unwrap();
    std::fs::write(dir.join(".can-write"), b"").is_err()
}

#[cfg(unix)]
#[test]
fn ready_refuses_a_read_only_folder_and_names_it() {
    use std::os::unix::fs::PermissionsExt;
    let d = Dir::new("readonly");
    std::fs::create_dir_all(&d.0).unwrap();
    let blocked = read_only(&d.0);
    let result = ready(&d.0);
    std::fs::set_permissions(&d.0, std::fs::Permissions::from_mode(0o700)).unwrap();
    if blocked {
        let e = result.unwrap_err();
        assert!(
            e.contains("does not accept files")
                && e.contains("--backup-dir")
                && e.contains(&d.0.display().to_string()),
            "{e}"
        );
    }
}
