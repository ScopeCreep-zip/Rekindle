use rekindle_transport_ipc::fixture::Handshake;
use rekindle_transport_ipc::v4::crypto::keys::{DerivedKeys, EpochSecret};
use rekindle_transport_ipc::v4::session::handshake::HandshakeConfig;

use super::all_keys;

fn keys_of(secret: u8) -> Vec<[u8; 32]> {
    all_keys(&DerivedKeys::derive(&EpochSecret::new([secret; 32]))).to_vec()
}

#[test]
fn the_nine_keys_are_distinct() {
    let keys = keys_of(0xAA);
    for (i, a) in keys.iter().enumerate() {
        for b in &keys[i + 1..] {
            assert_ne!(a, b, "HKDF labels collide");
        }
    }
}

#[test]
fn derivation_is_a_function_of_its_input() {
    assert_eq!(keys_of(0xAA), keys_of(0xAA));
    assert!(keys_of(0xAA).iter().zip(&keys_of(0xBB)).all(|(x, y)| x != y));
}

#[test]
fn the_first_epochs_secret_takes_the_handshakes_key_agreement_not_only_its_transcript() {
    let split = ([1; 32], [2; 32]);
    let hash = [3; 32];
    let of = |split: &([u8; 32], [u8; 32]), hash: &[u8; 32]| {
        all_keys(&DerivedKeys::derive(&EpochSecret::of_handshake(split, hash))).to_vec()
    };
    assert_eq!(of(&split, &hash), of(&split, &hash));
    // The same transcript with another agreed key gives other keys.
    assert_ne!(of(&split, &hash), of(&([9; 32], [2; 32]), &hash));
    assert_ne!(of(&split, &hash), of(&split, &[4; 32]));
    // The hash alone, which the handshake's messages give anyone, derives
    // none of them.
    assert!(of(&split, &hash).iter().zip(&keys_of(3)).all(|(x, y)| x != y));
}

#[tokio::test]
async fn a_sessions_keys_are_not_those_its_public_handshake_hash_derives() {
    let (dialler, _) = Handshake::new(HandshakeConfig::default(), HandshakeConfig::default()).run().await.established();
    let from_hash = all_keys(&DerivedKeys::derive(&EpochSecret::new(dialler.handshake_hash)));
    assert!(all_keys(&dialler.keys).iter().zip(&from_hash).all(|(x, y)| x != y));
}
