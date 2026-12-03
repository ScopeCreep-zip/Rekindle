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
