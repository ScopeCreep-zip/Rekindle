use std::time::Duration;

use tokio::time::{timeout, Instant};

use super::Frames;

const HOUR: Duration = Duration::from_secs(3600);

#[tokio::test(start_paused = true)]
async fn many_requests_draw_once_and_none_draws_nothing() {
    let mut frames = Frames::new(100.0);
    frames.at(Instant::now() + HOUR);
    frames.soon();
    frames.soon();
    assert!(timeout(Duration::from_millis(1), frames.due())
        .await
        .is_ok());
    assert!(timeout(HOUR * 2, frames.due()).await.is_err());
}

#[tokio::test(start_paused = true)]
async fn two_frames_are_never_closer_than_the_rate_allows() {
    let mut frames = Frames::new(100.0);
    frames.soon();
    frames.due().await;
    let first = Instant::now();
    frames.soon();
    frames.due().await;
    assert!(first.elapsed() >= Duration::from_millis(10));
}
