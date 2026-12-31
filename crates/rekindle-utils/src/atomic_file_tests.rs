use super::*;

#[test]
fn a_file_is_replaced_whole_and_nothing_is_left_beside_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("value");
    replace(&path, b"a longer first value").unwrap();
    replace(&path, b"second").unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"second");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

/// `Path::parent` of a bare name is there and empty, and cannot be opened.
#[test]
fn a_bare_name_is_in_the_current_directory() {
    assert_eq!(directory(Path::new("value")), Path::new("."));
    settle(Path::new("value")).unwrap();
}

#[test]
fn a_write_that_fails_leaves_the_old_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("value");
    replace(&path, b"kept").unwrap();
    // The partial file cannot be opened where a directory stands.
    std::fs::create_dir(dir.path().join("value.tmp")).unwrap();
    assert!(replace(&path, b"lost").is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"kept");
}

#[cfg(unix)]
#[test]
fn only_the_owner_can_read_it() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("value");
    replace(&path, b"private").unwrap();
    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

/// Also over a file only its owner could read, and the other way round: the
/// mode is the last writer's, never the replaced file's.
#[cfg(unix)]
#[test]
fn a_public_file_can_be_read_by_everyone() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("value");
    let mode = || std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    replace(&path, b"private").unwrap();
    replace_public(&path, b"public").unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"public");
    assert_eq!(mode(), 0o644);
    replace(&path, b"private").unwrap();
    assert_eq!(mode(), 0o600);
}
