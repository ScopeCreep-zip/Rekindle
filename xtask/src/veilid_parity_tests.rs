use super::*;

#[test]
fn altered_upstream_reference_fails_before_comparison() {
    let root = tempfile::tempdir().unwrap();
    let fixture = root.path().join(UPSTREAM_LOCK);
    std::fs::create_dir_all(fixture.parent().unwrap()).unwrap();
    let upstream = include_str!("../../contract/veilid/upstream/v0.5.8.lock");
    std::fs::write(&fixture, upstream).unwrap();
    read_upstream_lock(root.path()).unwrap();
    std::fs::write(fixture, format!("{upstream}\n")).unwrap();
    assert!(read_upstream_lock(root.path())
        .unwrap_err()
        .to_string()
        .contains(UPSTREAM_COMMIT));
}

#[test]
fn checks_both_locks_and_rejects_an_extra_version_even_if_one_matches() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    std::fs::create_dir_all(root.join("contract/veilid")).unwrap();
    let shared = "[[package]]\nname = 'example'\nversion = '1.0.0'\n";
    let extra = "[[package]]\nname = 'example'\nversion = '2.0.0'\n";
    let unrelated = "[[package]]\nname = 'unrelated'\nversion = '9.0.0'\n";
    std::fs::write(root.join(PROJECT_LOCKS[0]), with_published_veilid(shared)).unwrap();
    std::fs::write(
        root.join(PROJECT_LOCKS[1]),
        with_published_veilid(&format!("{shared}{unrelated}")),
    )
    .unwrap();
    let expected = versions(packages(&shared.parse().unwrap()).unwrap()).unwrap();
    check_locks(root, &expected).unwrap();

    for lock in PROJECT_LOCKS {
        std::fs::write(
            root.join(lock),
            with_published_veilid(&format!("{shared}{extra}")),
        )
        .unwrap();
        assert!(
            check_locks(root, &expected).is_err(),
            "{lock} should reject an extra major"
        );
        std::fs::write(root.join(lock), with_published_veilid(shared)).unwrap();
    }
}

#[test]
fn a_reviewed_security_pin_replaces_the_vulnerable_stock_version() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    std::fs::create_dir_all(root.join("contract/veilid")).unwrap();
    let stock = "[[package]]\nname = 'example'\nversion = '1.0.0'\n";
    let fixed = "[[package]]\nname = 'example'\nversion = '1.0.1'\n";
    let mut expected = versions(packages(&stock.parse().unwrap()).unwrap()).unwrap();
    replace_stock_pins(&mut expected, &[("example", "1.0.1")]).unwrap();
    std::fs::write(root.join(PROJECT_LOCKS[0]), with_published_veilid(fixed)).unwrap();
    std::fs::write(
        root.join(PROJECT_LOCKS[1]),
        with_published_veilid(&format!("{fixed}{stock}")),
    )
    .unwrap();
    assert!(check_locks(root, &expected).is_err());
    std::fs::write(root.join(PROJECT_LOCKS[1]), with_published_veilid(fixed)).unwrap();
    check_locks(root, &expected).unwrap();
}

fn with_published_veilid(packages: &str) -> String {
    let mut lock = packages.to_owned();
    for name in VEILID_CRATES {
        lock.push_str(&format!(
            "[[package]]\nname = '{name}'\nversion = '0.5.8'\nsource = '{CRATES_IO}'\n"
        ));
    }
    lock
}

#[test]
fn a_same_version_fork_fails_the_source_check() {
    let lock = with_published_veilid("");
    let document = lock.parse().unwrap();
    check_published_source(packages(&document).unwrap()).unwrap();
    let document = lock
        .replacen(CRATES_IO, "git+https://example.com/veilid", 1)
        .parse()
        .unwrap();
    assert!(check_published_source(packages(&document).unwrap()).is_err());
}
