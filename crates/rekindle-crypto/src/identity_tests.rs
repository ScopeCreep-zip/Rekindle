use super::*;

#[test]
fn rfc8032_ed25519_empty_message() {
    let seed = hex::decode(rekindle_test_fixtures::kat::RFC8032_ED25519_SEED).unwrap();
    let identity = Identity::from_secret_bytes(&seed.try_into().unwrap());
    assert_eq!(
        identity.public_key_hex(),
        "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a"
    );
    let signature = identity.sign(b"");
    assert_eq!(
        hex::encode(signature.to_bytes()),
        "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155\
         5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"
    );
    Identity::verify(&identity.public_key(), b"", &signature).unwrap();
}

#[test]
fn rfc7748_x25519_key_agreement() {
    use rekindle_test_fixtures::kat::{RFC7748_ALICE_SCALAR, RFC7748_BOB_SCALAR};
    use x25519_dalek::{PublicKey, StaticSecret};

    let alice_scalar: [u8; 32] = hex::decode(RFC7748_ALICE_SCALAR)
        .unwrap()
        .try_into()
        .unwrap();
    let bob_scalar: [u8; 32] = hex::decode(RFC7748_BOB_SCALAR).unwrap().try_into().unwrap();
    let alice = StaticSecret::from(alice_scalar);
    let bob = StaticSecret::from(bob_scalar);
    let alice_public = PublicKey::from(&alice);
    let bob_public = PublicKey::from(&bob);
    assert_eq!(
        hex::encode(alice_public.as_bytes()),
        "8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a"
    );
    assert_eq!(
        hex::encode(bob_public.as_bytes()),
        "de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f"
    );
    let shared = alice.diffie_hellman(&bob_public);
    assert_eq!(
        hex::encode(shared.as_bytes()),
        "4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742"
    );
    assert_eq!(
        shared.as_bytes(),
        bob.diffie_hellman(&alice_public).as_bytes()
    );
}

#[test]
fn a_record_key_fingerprint_ignores_the_encryption_key() {
    let opaque = "A".repeat(43);
    let plain = record_key_fingerprint(&format!("VLD0:{opaque}")).unwrap();
    let with_secret = record_key_fingerprint(&format!("VLD0:{opaque}:{}", "B".repeat(43))).unwrap();
    assert_eq!(plain, with_secret);
    assert_eq!(plain, key_fingerprint(&[0u8; 32]));
    assert!(record_key_fingerprint("not a key").is_none());
    assert!(record_key_fingerprint("VLD0:short").is_none());
}

#[test]
fn a_fingerprint_groups_the_key_hex_in_fours() {
    assert_eq!(
        key_fingerprint(&[0xab, 0xcd, 0x01, 0x23, 0xff]),
        "abcd 0123 ff"
    );
}

#[test]
fn generate_and_sign() {
    let identity = Identity::generate();
    let message = b"hello rekindle";

    let signature = identity.sign(message);
    assert!(Identity::verify(&identity.public_key(), message, &signature).is_ok());
}

#[test]
fn roundtrip_secret_bytes() {
    let identity = Identity::generate();
    let bytes = *identity.secret_key_bytes();
    let restored = Identity::from_secret_bytes(&bytes);
    assert_eq!(identity.public_key_bytes(), restored.public_key_bytes());
}

#[test]
fn x25519_derivation() {
    let alice = Identity::generate();
    let bob = Identity::generate();

    let alice_secret = alice.to_x25519_secret();
    let bob_public = bob.to_x25519_public();
    let bob_secret = bob.to_x25519_secret();
    let alice_public = alice.to_x25519_public();

    let shared_a = alice_secret.diffie_hellman(&bob_public);
    let shared_b = bob_secret.diffie_hellman(&alice_public);

    assert_eq!(shared_a.as_bytes(), shared_b.as_bytes());
}

#[test]
fn peer_ed25519_to_x25519_matches_own_derivation() {
    // Verify that peer_ed25519_to_x25519 (from public key bytes) produces
    // the same X25519 public key as to_x25519_public (from secret key).
    let identity = Identity::generate();
    let from_secret = identity.to_x25519_public();
    let from_public = Identity::peer_ed25519_to_x25519(&identity.public_key_bytes()).unwrap();
    assert_eq!(from_secret.as_bytes(), from_public.as_bytes());
}

#[test]
fn peer_x25519_dh_agreement() {
    // Alice uses her secret + peer_ed25519_to_x25519(bob's public key)
    // Bob uses his secret + peer_ed25519_to_x25519(alice's public key)
    // Both should derive the same shared secret.
    let alice = Identity::generate();
    let bob = Identity::generate();

    let alice_secret = alice.to_x25519_secret();
    let bob_x25519_pub = Identity::peer_ed25519_to_x25519(&bob.public_key_bytes()).unwrap();

    let bob_secret = bob.to_x25519_secret();
    let alice_x25519_pub = Identity::peer_ed25519_to_x25519(&alice.public_key_bytes()).unwrap();

    let shared_a = alice_secret.diffie_hellman(&bob_x25519_pub);
    let shared_b = bob_secret.diffie_hellman(&alice_x25519_pub);

    assert_eq!(shared_a.as_bytes(), shared_b.as_bytes());
}
