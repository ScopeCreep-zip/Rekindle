use super::ForkedRandom;
use rekindle_utils::random::{OsRandom, RandomSource};

#[test]
fn a_fork_follows_its_parent_only() {
    let fork = |parent: &dyn RandomSource| {
        let child = ForkedRandom::fork(parent);
        (child.next_u32(), child.next_u32())
    };
    let (a, b) = (OsRandom, OsRandom);
    assert_ne!(fork(&a), fork(&b));
}

/// A parent that hands out the same bytes every time.
struct Fixed(u8);

rekindle_utils::crypto_rng_by_fill!(Fixed);

impl RandomSource for Fixed {
    fn fill(&self, dest: &mut [u8]) {
        dest.fill(self.0);
    }
}

fn draw(rng: &dyn RandomSource) -> [u8; 64] {
    let mut out = [0u8; 64];
    rng.fill(&mut out);
    out
}

#[test]
fn one_parent_seed_gives_one_sequence() {
    let (a, b) = (ForkedRandom::fork(&Fixed(7)), ForkedRandom::fork(&Fixed(7)));
    for _ in 0..4 {
        assert_eq!(draw(&a), draw(&b));
    }
    assert_ne!(draw(&ForkedRandom::fork(&Fixed(8))), draw(&b));
}

#[test]
fn captured_state_cannot_regenerate_earlier_output() {
    let rng = ForkedRandom::fork(&Fixed(7));
    let earlier = draw(&rng);
    // Everything the generator keeps after the fill, copied out as an
    // attacker who reads its memory would.
    let captured = rng.0.lock().clone();
    assert_ne!(*captured, [7u8; 32], "the seed was replaced");
    let copy = ForkedRandom::fork(&Fixed(0));
    *copy.0.lock() = captured;
    let mut replay = vec![0u8; 64 * 64];
    copy.fill(&mut replay);
    assert!(replay.windows(64).all(|w| w != earlier));
    // The copy can only follow the original forward.
    let copy = ForkedRandom::fork(&Fixed(0));
    *copy.0.lock() = rng.0.lock().clone();
    assert_eq!(draw(&copy), draw(&rng));
}

#[test]
fn seeded_draws_match_the_previous_chacha20_release() {
    let generator = ForkedRandom::from_seed(&[7; 32]);
    assert_eq!(
        hex::encode(draw(&generator)),
        concat!(
            "f400927857aaf64114f561baacb379708c79a1dc1476ab573216a4020764bde545",
            "c143dbb9609c22ab855d60925a997603d78a3f20d154abd8ddfa6974eedf6b"
        )
    );
    assert_eq!(
        hex::encode(draw(&generator)),
        concat!(
            "1ea84ac87634734e7360b7adbff6c5dc7ba0ad7120fb7f955b7d790b8966c9f018",
            "a75aadedf414a84b1a06d605be7de703ad5ffb4809e55088e6effdcd291cb1"
        )
    );
}
