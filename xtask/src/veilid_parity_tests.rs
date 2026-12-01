use super::*;

#[test]
fn checks_both_locks_and_rejects_an_extra_version_even_if_one_matches() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    std::fs::create_dir_all(root.join("contract/veilid/upstream")).unwrap();
    let shared = "[[package]]\nname = 'example'\nversion = '1.0.0'\n";
    let extra = "[[package]]\nname = 'example'\nversion = '2.0.0'\n";
    let unrelated = "[[package]]\nname = 'unrelated'\nversion = '9.0.0'\n";
    std::fs::write(root.join(UPSTREAM_LOCK), shared).unwrap();
    std::fs::write(root.join(PROJECT_LOCKS[0]), shared).unwrap();
    std::fs::write(root.join(PROJECT_LOCKS[1]), format!("{shared}{unrelated}")).unwrap();
    check(root).unwrap();

    for lock in PROJECT_LOCKS {
        std::fs::write(root.join(lock), format!("{shared}{extra}")).unwrap();
        assert!(check(root).is_err(), "{lock} should reject an extra major");
        std::fs::write(root.join(lock), shared).unwrap();
    }
}
