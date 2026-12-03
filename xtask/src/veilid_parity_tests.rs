use super::*;

#[test]
fn resolves_lock_edges_across_versions_and_ignores_unreachable_copies() {
    let lock: Lock = toml_edit::de::from_str(
        r#"
        [[package]]
        name = "veilid-core"
        version = "0.5.8"
        dependencies = ["shared 1.0.0"]
        [[package]]
        name = "shared"
        version = "1.0.0"
        [[package]]
        name = "shared"
        version = "2.0.0"
        "#,
    )
    .unwrap();
    assert_eq!(lock.veilid_graph().unwrap(), BTreeSet::from([0, 1]));
    assert!(lock.resolve("shared").is_err());
}

#[test]
fn the_packaged_reference_rejects_project_lock_and_policy_drift() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    for file in [
        REFERENCE,
        EXCEPTIONS,
        DEPENDABOT,
        LOCKS[0],
        LOCKS[1],
        "Cargo.toml",
        "contract/veilid/Cargo.toml",
    ] {
        let dest = root.join(file);
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::copy(repo.join(file), dest).unwrap();
    }
    check(root, false).unwrap();

    for (file, from, to) in [
        (
            LOCKS[1],
            "name = \"chacha20\"\nversion = \"0.10.1\"",
            "name = \"chacha20\"\nversion = \"0.10.2\"",
        ),
        (LOCKS[0], CORE_DIGEST, ""),
        (
            LOCKS[0],
            "name = \"veilid-core\"\nversion = \"0.5.8\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"",
            "name = \"veilid-core\"\nversion = \"0.5.8\"\nsource = \"git+https://example.invalid/veilid\"",
        ),
        (DEPENDABOT, "      - dependency-name: \"capnp\"\n", ""),
        (
            "Cargo.toml",
            "[workspace.package]",
            "[patch.crates-io]\ncustom = { package = \"capnp\", path = \"fake\" }\n\n[workspace.package]",
        ),
        (
            EXCEPTIONS,
            "[[extra]]",
            "[[extra]]\nlock = \"Cargo.lock\"\npackage = \"missing 1.0.0\"\nparents = []\nreason = \"fixture\"\nreview_by = \"2027-02-20\"\n\n[[extra]]",
        ),
    ] {
        let original = read(root, file).unwrap();
        assert!(original.contains(from), "{file} fixture must contain {from}");
        std::fs::write(root.join(file), original.replacen(from, to, 1)).unwrap();
        assert!(check(root, false).is_err(), "{file} drift must fail: {from}");
        std::fs::write(root.join(file), original).unwrap();
    }
    check(root, false).unwrap();
}
