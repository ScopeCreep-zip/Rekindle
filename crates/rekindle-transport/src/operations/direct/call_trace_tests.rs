use std::sync::Arc;

use parking_lot::Mutex;

use super::{received, DmTypeId};

struct Writer(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Writer {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn control_receive_traces_have_only_categories() {
    let output = Arc::new(Mutex::new(Vec::new()));
    let capture = output.clone();
    let subscriber = tracing_subscriber::fmt()
        .without_time()
        .with_ansi(false)
        .with_max_level(tracing::Level::DEBUG)
        .with_writer(move || Writer(capture.clone()))
        .finish();
    let peer = "dd".repeat(32);
    tracing::subscriber::with_default(subscriber, || {
        for operation in [
            DmTypeId::GroupCallAccept,
            DmTypeId::GroupCallDecline,
            DmTypeId::GroupCallParticipantJoined,
            DmTypeId::GroupCallParticipantLeft,
        ] {
            received(operation, &peer, false);
        }
    });
    let lines = String::from_utf8(output.lock().clone()).unwrap();
    assert_eq!(lines.lines().count(), 4);
    assert!(lines.lines().all(|line| {
        line.contains("group call control")
            && line.contains("received")
            && !line.contains(&peer)
            && !line.contains("from=")
    }));
}
