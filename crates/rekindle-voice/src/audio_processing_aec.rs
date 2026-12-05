//! Own the AEC graph on the thread that creates and drives it.

use std::sync::mpsc::{sync_channel, SyncSender};
use std::thread::{self, JoinHandle};

use aec3::nodes::audio::AudioFormat;
use aec3::pipelines::linear;
use nnnoiseless::DenoiseState;

type Frame = [f32; DenoiseState::FRAME_SIZE];

enum Request {
    Render(Box<Frame>),
    Capture(Box<Capture>),
}

struct Capture {
    input: Frame,
    render: Frame,
    reply: SyncSender<Option<Frame>>,
}

pub(super) struct EchoCanceller {
    requests: Option<SyncSender<Request>>,
    thread: Option<JoinHandle<()>>,
}

impl EchoCanceller {
    pub(super) fn start() -> std::io::Result<Self> {
        let (requests, receiver) = sync_channel(0);
        let thread = thread::Builder::new()
            .name("voice-aec".into())
            .spawn(move || {
                let format = AudioFormat::ten_ms(crate::SAMPLE_RATE_HZ, crate::CHANNELS);
                let mut aec = match linear::builder(format, format)
                    .enable_high_pass_filter(false)
                    .enable_noise_suppression(false)
                    .enable_gain_controller2(false)
                    .enable_post_filter(false)
                    .build()
                {
                    Ok(aec) => aec,
                    Err(error) => {
                        tracing::warn!(?error, "failed to initialize echo cancellation");
                        return;
                    }
                };
                for request in receiver {
                    match request {
                        Request::Render(frame) => {
                            if let Err(error) = aec.handle_render_frame(frame.as_slice()) {
                                tracing::trace!(?error, "AEC3 render feed failed");
                            }
                        }
                        Request::Capture(capture) => {
                            let Capture {
                                input,
                                render,
                                reply,
                            } = *capture;
                            let mut output = [0.0; DenoiseState::FRAME_SIZE];
                            let result = aec
                                .handle_render_frame(&render)
                                .and_then(|()| aec.process_capture_frame(&input, &mut output));
                            let processed = match result {
                                Ok(produced) => produced.then_some(output),
                                Err(error) => {
                                    tracing::trace!(?error, "AEC3 capture processing failed");
                                    None
                                }
                            };
                            if reply.send(processed).is_err() {
                                break;
                            }
                        }
                    }
                }
            })?;
        Ok(Self {
            requests: Some(requests),
            thread: Some(thread),
        })
    }

    pub(super) fn feed_render(&mut self, frame: &Frame) {
        if let Some(requests) = &self.requests {
            if requests.send(Request::Render(Box::new(*frame))).is_err() {
                self.requests = None;
            }
        }
    }

    pub(super) fn process(&mut self, input: &[f32], render: &[f32]) -> Option<Frame> {
        let input = input.try_into().ok()?;
        let render = render.try_into().ok()?;
        let (reply, output) = sync_channel(0);
        if self
            .requests
            .as_ref()?
            .send(Request::Capture(Box::new(Capture {
                input,
                render,
                reply,
            })))
            .is_err()
        {
            self.requests = None;
            return None;
        }
        output.recv().ok().flatten()
    }
}

impl Drop for EchoCanceller {
    fn drop(&mut self) {
        drop(self.requests.take());
        if let Some(thread) = self.thread.take() {
            if thread.join().is_err() {
                tracing::warn!("echo cancellation thread panicked");
            }
        }
    }
}
