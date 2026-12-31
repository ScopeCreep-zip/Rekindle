use super::{LevelMeter, LEVEL_WINDOW};

/// What the meter tells over `windows` windows of a voice this loud.
fn told(meter: &mut LevelMeter, amplitude: f32, windows: usize) -> Vec<u8> {
    let frame = [0.0, -amplitude, amplitude / 2.0];
    (0..windows * usize::from(LEVEL_WINDOW))
        .filter_map(|_| meter.note(&frame))
        .collect()
}

#[test]
fn each_loudness_has_its_step_and_is_told_once() {
    let mut meter = LevelMeter::default();
    for (amplitude, expected) in [
        (0.005, vec![1]),
        (0.02, vec![2]),
        (0.1, vec![3]),
        (0.9, vec![4]),
        (0.9, vec![]),
        (0.0, vec![0]),
    ] {
        assert_eq!(told(&mut meter, amplitude, 3), expected, "{amplitude}");
    }
}

#[test]
fn a_voice_that_stopped_begins_again_from_silence() {
    let mut meter = LevelMeter::default();
    assert_eq!(told(&mut meter, 0.9, 1), [4]);
    meter.stop();
    assert_eq!(
        told(&mut meter, 0.9, 1),
        [4],
        "the same level is news again"
    );
}
