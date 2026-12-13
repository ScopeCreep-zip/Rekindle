use super::digest;

/// Each of the secret, the group, the creator and the generation changes it.
#[test]
fn the_digest_binds_the_secret_the_group_the_creator_and_the_generation() {
    let base = digest(&[1; 32], &[2; 16], &[4; 32], &[3; 16]);
    assert_eq!(base, digest(&[1; 32], &[2; 16], &[4; 32], &[3; 16]));
    assert_ne!(base, digest(&[9; 32], &[2; 16], &[4; 32], &[3; 16]));
    assert_ne!(base, digest(&[1; 32], &[9; 16], &[4; 32], &[3; 16]));
    assert_ne!(base, digest(&[1; 32], &[2; 16], &[9; 32], &[3; 16]));
    assert_ne!(base, digest(&[1; 32], &[2; 16], &[4; 32], &[9; 16]));
}
