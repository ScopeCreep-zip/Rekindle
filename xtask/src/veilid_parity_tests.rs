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
fn the_packaged_reference_rejects_resolved_drift() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    for file in [
        REFERENCE,
        LOCKS[0],
        LOCKS[1],
        "Cargo.toml",
        "contract/veilid/Cargo.toml",
        veilid_deviations::FILE,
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
            LOCKS[1],
            "name = \"serde_json\"\nversion = \"1.0.157\"",
            "name = \"serde_json\"\nversion = \"1.0.158\"",
        ),
        (
            LOCKS[0],
            "name = \"veilid-core\"\nversion = \"0.5.8\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"",
            "name = \"veilid-core\"\nversion = \"0.5.8\"\nsource = \"git+https://example.invalid/veilid\"",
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

#[test]
fn workspace_can_resolve_an_independent_copy() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let stock = reference(repo).unwrap();
    let deviations = deviations(repo, &stock).unwrap();
    let mut project: Lock = parse(&read(repo, LOCKS[0]).unwrap(), LOCKS[0]).unwrap();
    let old = project.resolve("capnp 0.26.2").unwrap();
    for dep in project
        .package
        .iter_mut()
        .flat_map(|pkg| &mut pkg.dependencies)
    {
        if dep == "capnp" {
            *dep = "capnp 0.26.2".into();
        }
    }
    let copy = if let Ok(existing) = project.resolve("capnp 0.28.3") {
        existing
    } else {
        project.package.push(Package {
            name: "capnp".into(),
            version: "0.28.3".into(),
            source: Some(CRATES_IO.into()),
            checksum: Some("test".into()),
            dependencies: Vec::new(),
        });
        project.package.len() - 1
    };
    project.package[copy].checksum = Some("unrelated alternate copy".into());
    compare_graph(LOCKS[0], &stock, &project, &deviations, false).unwrap();

    project.package[old].checksum = Some("wrong packaged checksum".into());
    assert!(compare_graph(LOCKS[0], &stock, &project, &deviations, false).is_err());
}

#[test]
fn a_declared_dependency_keeps_majors_and_loses_releases_above_veilids_line() {
    let v = |s| semver::Version::parse(s).unwrap();
    assert_eq!(next_line(&v("1.53.3")), Some(v("2.0.0")));
    assert_eq!(next_line(&v("0.26.2")), Some(v("0.27.0")));
    assert_eq!(next_line(&v("0.6.0-rc.8")), Some(v("0.7.0")));
    assert_eq!(next_line(&v("0.0.3")), None);
    let block = render(&[
        Ignore::All("libc"),
        Ignore::Above("getrandom", BTreeSet::from([v("0.2.17"), v("0.3.4")])),
        Ignore::Above("tiny", BTreeSet::from([v("0.0.3")])),
        Ignore::Above("tokio", BTreeSet::from([v("1.53.3")])),
    ])
    .unwrap();
    assert_eq!(
        block,
        "\n      - dependency-name: \"libc\"\
         \n      - dependency-name: \"getrandom\"\
         \n        versions: [\">0.2.17, <0.3.0\", \">0.3.4, <0.4.0\"]\
         \n      - dependency-name: \"tokio\"\
         \n        versions: [\">1.53.3, <2.0.0\"]\n"
    );
}

#[test]
fn the_dependabot_block_matches_the_locks_and_drift_fails() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let expected = expected_ignores(repo, &reference(repo).unwrap()).unwrap();
    let config = read(repo, DEPENDABOT).unwrap();
    compare_ignores(&config, &expected).unwrap();
    for (from, to) in [
        ("versions: [\">1.", "versions: [\">9."),
        ("      - dependency-name: \"libc\"\n", ""),
    ] {
        assert!(config.contains(from), "{DEPENDABOT} must contain {from}");
        let drifted = config.replacen(from, to, 1);
        assert!(
            compare_ignores(&drifted, &expected).is_err(),
            "drift must fail: {from}"
        );
    }
}
