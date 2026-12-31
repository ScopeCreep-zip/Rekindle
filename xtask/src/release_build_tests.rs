use super::ARGS;

#[test]
fn checks_every_member_in_release_and_leaves_none_out() {
    for wanted in ["--release", "--workspace"] {
        assert!(ARGS.contains(&wanted), "missing {wanted}");
    }
    assert!(
        !ARGS.contains(&"--exclude"),
        "a member that does not build in release breaks the workspace's build"
    );
    assert!(
        !ARGS.contains(&"--all-targets"),
        "tests name debug-only helpers"
    );
}
