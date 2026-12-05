//! Control lane task — Channel (0x01) + Datagram (0x03) frames,
//! heartbeat, pong timeout, control commands (sequenced sends, key
//! rotation), application outbound.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::mpsc;

use crate::v4::bulk::counters::BulkCounters;
use crate::v4::codec::channel::ping as ping_codec;
use crate::v4::io::control_loop::heartbeat::HeartbeatState;
use crate::v4::io::progress::IoProgress;
use crate::v4::io::control_loop::{ReadSignal, WriteError};
use crate::v4::io::read_task::SessionOutcome;
use crate::v4::router::{ConnectionInfo, ConnectionPhase, FrameRouter};
use crate::v4::session::state::{SessionEvent, SessionState};
use crate::v4::wire::frame_kind::{ChannelKind, FrameType};
use crate::v4::wire::outbound::{ControlCommand, OutboundFrame, Payload};

use super::state::ControlState;
use super::{FrameLoop, LaneExit};

pub async fn run(
    mut rx: crate::v4::io::control_loop::LaneInbox,
    mut state: ControlState,
    mut frame_loop: FrameLoop,
    router: Arc<dyn FrameRouter>,
    info: ConnectionInfo,
    mut write_error_rx: mpsc::Receiver<WriteError>,
    mut outbound_rx: crate::v4::wire::outbound::OutboundReceiver,
    mut command_rx: mpsc::Receiver<ControlCommand>,
    counters: Arc<BulkCounters>,
    progress: IoProgress,
) -> SessionOutcome {
    let mut heartbeat =
        HeartbeatState::new(Duration::from_millis(state.config.heartbeat_response_timeout_ms), counters, progress);

    let mut heartbeat_timer = tokio::time::interval_at(
        crate::v4::clock::timer_at(crate::v4::clock::now() + Duration::from_millis(state.config.heartbeat_interval_ms)),
        Duration::from_millis(state.config.heartbeat_interval_ms),
    );
    heartbeat_timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    // This lane's own handles on what the frame loop shares, taken once:
    // the loop is borrowed mutably while a frame is handled.
    let encoder = Arc::clone(frame_loop.encoder());
    let shared = Arc::clone(frame_loop.shared());

    tracing::debug!("control lane: task started");

    loop {
        tokio::select! {
            biased;

            Some(e) = write_error_rx.recv() => {
                tracing::error!(error = ?e, "control lane: write task failed — fatal");
                return terminate(router.as_ref(), &info, &frame_loop, SessionOutcome::SubstrateReadFailed {
                    detail: format!("write task failed: {e:?}"),
                });
            }

            // Frames before the heartbeat's timers: a PONG that has arrived
            // is taken before its window is judged to have passed.
            signal = rx.recv() => {
                match signal {
                    Some(ReadSignal::Frame(frame)) => {
                        tracing::debug!(
                            session_seq = frame.envelope.session_seq,
                            "control lane: frame received"
                        );
                        let rotation = frame.is_rotation();
                        let handled = frame_loop
                            .handle_frame(frame, |parts, outbound| {
                                // A PONG needs the heartbeat state, which only
                                // this lane holds.
                                if parts.frame == FrameType::Channel(ChannelKind::Pong) {
                                    if heartbeat.handle_pong(crate::v4::clock::now(), &mut state, parts.payload)? {
                                        tracing::debug!("control lane: heartbeat recovered — Degraded → Established");
                                        crate::v4::io::control_loop::util::notify_state_change(
                                            router.as_ref(), &info,
                                            ConnectionPhase::Degraded, ConnectionPhase::Established,
                                        );
                                    }
                                    return Ok(());
                                }
                                crate::v4::dispatch::inbound::dispatch_control(
                                    &mut state, &shared, router.as_ref(), &info, outbound, parts,
                                )
                            })
                            .await;
                        match handled {
                            // A PING or PONG may have advanced the peer's
                            // progress over our packets.
                            // A rotation frame's keys are installed once its
                            // answer is sealed, and the read task, which
                            // waits on every rotation frame, released.
                            Ok(()) if rotation => {
                                if state.rotation.settle().await.is_err() {
                                    tracing::debug!("control lane: audit chains ended during a rotation — exiting");
                                    return SessionOutcome::ConnectionLost;
                                }
                            }
                            Ok(()) => state.release_acknowledged(),
                            Err(LaneExit::Closed) => {
                                tracing::debug!("control lane: channel closed during frame drain — exiting");
                                return SessionOutcome::ConnectionLost;
                            }
                            Err(LaneExit::Fatal(error)) => {
                                return terminate(router.as_ref(), &info, &frame_loop, SessionOutcome::HandlerFatal {
                                    code: error.failure_code(),
                                    detail: error.to_string(),
                                });
                            }
                        }

                        if let Some(outcome) = check_deadlines(&mut state, &frame_loop, router.as_ref(), &info) {
                            return outcome;
                        }

                        if let Some(outcome) = terminal_outcome(&mut state, &frame_loop) {
                            return terminate(router.as_ref(), &info, &frame_loop, outcome);
                        }
                    }
                    Some(ReadSignal::Finished(outcome)) => {
                        tracing::info!(?outcome, "control lane: read task finished");
                        let session_state = frame_loop.shared().read().session_state;
                        let final_outcome = match (&outcome, session_state) {
                            (SessionOutcome::ConnectionLost, SessionState::Draining) => {
                                tracing::debug!("control lane: ConnectionLost during Draining → treating as Closed");
                                SessionOutcome::Closed { peer_initiated: true }
                            }
                            _ => outcome,
                        };
                        return terminate(router.as_ref(), &info, &frame_loop, final_outcome);
                    }
                    None => {
                        tracing::debug!("control lane: rx channel closed — exiting");
                        return terminate(router.as_ref(), &info, &frame_loop, SessionOutcome::ConnectionLost);
                    }
                }
            }

            () = heartbeat.answer_overdue() => {
                if let Some(outcome) = handle_pong_timeout(&mut heartbeat, &mut state, &frame_loop, router.as_ref(), &info) {
                    return outcome;
                }
            }

            _ = heartbeat_timer.tick() => {
                tracing::debug!("control lane: heartbeat tick");
                if let Some(outcome) = handle_heartbeat_tick(
                    &mut heartbeat, &mut state, &mut frame_loop, router.as_ref(), &info,
                ).await {
                    return outcome;
                }
            }

            Some(command) = command_rx.recv() => match command {
                ControlCommand::Send { frame, sent } => {
                    tracing::debug!(?frame, "control lane: sequenced frame");
                    if frame_loop.emit(frame).await.is_err() {
                        tracing::debug!("control lane: channel closed during sequenced send — exiting");
                        return SessionOutcome::ConnectionLost;
                    }
                    let _ = sent.send(());
                }
                ControlCommand::Rotate { done } => {
                    if let Some(init) = state.rotation.initiate(crate::v4::clock::now(), Some(done)) {
                        if frame_loop.emit(init).await.is_err() {
                            tracing::debug!("control lane: channel closed during ROTATE_INIT send — exiting");
                            return SessionOutcome::ConnectionLost;
                        }
                    }
                }
            },

            // The epoch's keys have sealed half their budget: rotate. One
            // already in progress, ours or the peer's, serves.
            () = encoder.rekey_due() => {
                if let Some(init) = state.rotation.initiate(crate::v4::clock::now(), None) {
                    if frame_loop.emit(init).await.is_err() {
                        tracing::debug!("control lane: channel closed during ROTATE_INIT send — exiting");
                        return SessionOutcome::ConnectionLost;
                    }
                }
            }

            Some(frame) = outbound_rx.recv() => {
                tracing::debug!("control lane: client outbound received");
                if let OutboundFrame::Channel { kind: ChannelKind::Goodbye, .. } = &frame {
                    tracing::info!(
                        local_goodbye_already_sent = state.local_goodbye_sent,
                        "control lane: outbound GOODBYE from application"
                    );
                    if !state.local_goodbye_sent {
                        let mut s = frame_loop.shared().write();
                        let _ = s.session_state.apply(SessionEvent::GoodbyeSent);
                        s.shutting_down = true;
                        drop(s);
                        state.local_goodbye_sent = true;
                        state.drain_deadline = Some(crate::v4::clock::now() + state.config.deadlines.drain);
                        state.send_seq = frame_loop.encoder().current_session_seq();
                        tracing::info!(
                            send_seq = state.send_seq,
                            "control lane: GOODBYE state applied, drain deadline set"
                        );
                    }
                }

                // Our answer to a request of the peer's frees its place.
                state.pending_requests.settle(&frame);

                if frame_loop.emit(frame).await.is_err() {
                    tracing::debug!("control lane: channel closed during client send — exiting");
                    return SessionOutcome::ConnectionLost;
                }

                if let Some(outcome) = terminal_outcome(&mut state, &frame_loop) {
                    return terminate(router.as_ref(), &info, &frame_loop, outcome);
                }
            }

            else => {
                tracing::debug!("control lane: all channels closed — exiting");
                return terminate(router.as_ref(), &info, &frame_loop, SessionOutcome::ConnectionLost);
            }
        }
    }
}

// ── Arm handler functions ───────────────────────────────────────

fn handle_pong_timeout(
    heartbeat: &mut HeartbeatState,
    state: &mut ControlState,
    frame_loop: &FrameLoop,
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
) -> Option<SessionOutcome> {
    heartbeat.counters().event(&heartbeat.counters().heartbeat_pong_timeouts);

    let was_degraded = state.heartbeat_miss_count > 0;
    let now = crate::v4::clock::now();
    let (window, silent_for) = (heartbeat.answer_window(now), heartbeat.since_received(now));
    let io = heartbeat.io(now);
    // This end's read task is holding the peer back (no receive buffer
    // free, or its bulk pipeline full) and reads nothing: the silence is
    // this end's own.
    let held_back = io.waiting_for_admission.is_some();

    if silent_for < window || held_back {
        tracing::debug!(
            was_degraded, ?window, ?silent_for, held_back, ?io,
            "control lane: PONG late, and the peer has sent within its window or is being held back — not a miss"
        );
        state.heartbeat_miss_count = 0;
        state.previous_ping_nonce = state.last_ping_nonce.take();
        heartbeat.cancel_pong_timer();
        if was_degraded {
            crate::v4::io::control_loop::util::notify_state_change(
                router, info,
                ConnectionPhase::Degraded, ConnectionPhase::Established,
            );
        }
        return None;
    }

    let was_healthy = state.heartbeat_miss_count == 0;
    state.heartbeat_miss_count += 1;
    // What the connection's I/O was in the middle of says why: a packet
    // half received, a send the peer has not taken, or nothing at all.
    tracing::warn!(
        conn_id = info.conn_id,
        miss_count = state.heartbeat_miss_count,
        miss_limit = state.config.heartbeat_miss_limit,
        ?window, ?silent_for,
        round_trip = ?heartbeat.round_trip(),
        ?io,
        send_buffers = ?state.config.bulk.send.stats(),
        recv_buffers = ?state.config.bulk.recv.stats(),
        "control lane: no PONG and nothing received within the answer window — miss counted"
    );

    if was_healthy {
        crate::v4::io::control_loop::util::notify_state_change(router, info, ConnectionPhase::Established, ConnectionPhase::Degraded);
    }

    state.previous_ping_nonce = state.last_ping_nonce.take();
    heartbeat.cancel_pong_timer();

    if state.heartbeat_miss_count >= state.config.heartbeat_miss_limit {
        tracing::error!(
            miss_count = state.heartbeat_miss_count,
            "control lane: heartbeat miss limit reached — terminating"
        );
        Some(terminate(router, info, frame_loop, SessionOutcome::HeartbeatTimeout {
            last_ping_at: crate::v4::clock::wall_now().as_nanos(),
        }))
    } else {
        None
    }
}

async fn handle_heartbeat_tick(
    heartbeat: &mut HeartbeatState,
    state: &mut ControlState,
    frame_loop: &mut FrameLoop,
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
) -> Option<SessionOutcome> {
    let interval_ms = state.config.heartbeat_interval_ms;
    let now = crate::v4::clock::now();
    if heartbeat.since_received(now) >= Duration::from_millis(interval_ms) && !heartbeat.awaiting_pong() {
        let nonce = crate::v4::io::control_loop::util::rand_nonce();
        let recv_next = state.audit_links.recv_next_seq.load(std::sync::atomic::Ordering::Acquire);
        tracing::debug!(nonce, recv_next_seq = recv_next, "control lane: emitting PING");
        let ping = ping_codec::PingPayload {
            ping_nonce: nonce,
            sender_epoch_ns: crate::v4::clock::wall_now().as_nanos(),
            remote_next_seq: recv_next,
        };
        state.last_ping_nonce = Some(nonce);

        let frame = OutboundFrame::Channel {
            kind: ChannelKind::Ping,
            payload: Payload::write(|buf| ping_codec::encode(&ping, buf)),
        };
        if frame_loop.emit(frame).await.is_err() {
            tracing::debug!(nonce, "control lane: channel closed during PING send — exiting");
            return Some(SessionOutcome::ConnectionLost);
        }

        // Sent now, not when the tick fired: the emit above may have waited.
        let sent = crate::v4::clock::now();
        heartbeat.ping_sent(sent);
        tracing::debug!(nonce, window = ?heartbeat.answer_window(sent), "control lane: PING sent");
    }

    state.pending_requests.sweep_expired(now);

    check_deadlines(state, frame_loop, router, info)
}

fn check_deadlines(
    state: &mut ControlState,
    frame_loop: &FrameLoop,
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
) -> Option<SessionOutcome> {
    let now = crate::v4::clock::now();

    if let Some(deadline) = state.drain_deadline {
        if now >= deadline {
            tracing::info!("control lane: drain deadline reached — terminating");
            let mut s = frame_loop.shared().write();
            let _ = s.session_state.apply(SessionEvent::DrainTimeout);
            drop(s);
            return Some(terminate(router, info, frame_loop, SessionOutcome::DrainTimeout {
                local_goodbye_sent: state.local_goodbye_sent,
                peer_goodbye_received: state.peer_final_session_seq.is_some(),
                active_streams: 0,
            }));
        }
    }

    if let Some(deadline) = state.quiescence_deadline {
        if now >= deadline {
            tracing::info!("control lane: quiescence deadline reached — terminating");
            let mut s = frame_loop.shared().write();
            let _ = s.session_state.apply(SessionEvent::QuiescenceTimeout);
            drop(s);
            return Some(terminate(router, info, frame_loop, SessionOutcome::QuiescenceTimeout {
                duration_ms: 0,
            }));
        }
    }

    if state.rotation.timed_out(now) {
        tracing::info!("control lane: rotation deadline reached — terminating");
        return Some(terminate(router, info, frame_loop, SessionOutcome::RotationTimeout));
    }

    None
}

/// The session's outcome once its state is terminal: the peer's
/// CHANNEL_ERROR when it sent one, a close otherwise.
fn terminal_outcome(state: &mut ControlState, frame_loop: &FrameLoop) -> Option<SessionOutcome> {
    let session_state = frame_loop.shared().read().session_state;
    if !session_state.is_terminal() {
        return None;
    }
    tracing::debug!(?session_state, "control lane: terminal state reached");
    Some(match state.peer_error.take() {
        Some(error) => SessionOutcome::ChannelError { code: error.code, message: error.message },
        None => SessionOutcome::Closed { peer_initiated: state.peer_final_session_seq.is_some() },
    })
}

fn terminate(
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
    frame_loop: &FrameLoop,
    outcome: SessionOutcome,
) -> SessionOutcome {
    tracing::debug!(?outcome, "control lane: terminating");
    let session_state = frame_loop.shared().read().session_state;
    crate::v4::io::control_loop::util::terminate(router, info, session_state, outcome)
}
