//! Control lane task — Channel (0x01) + Datagram (0x03) frames,
//! heartbeat, pong timeout, control commands (sequenced sends, key
//! rotation), application outbound.
//!
//! # Time
//!
//! What the lane does by time alone has five sources, each kept by its
//! owner as the instant it is due: the next look at the peer's silence
//! and the outstanding PING's answer (`HeartbeatState`), the end of a
//! drain (`ControlState::drain_deadline`), a rotation's COMMIT
//! (`KeyRotation::commit_due`), the reply time of a request the
//! application took and has not answered
//! (`PendingRequestTracker::next_reply_time`). The lane waits on one
//! timer, set to the earliest of them ([`next_deadline`]), and when it
//! fires asks each what is due at that instant. A deadline is therefore acted on when it
//! passes, not at the next frame or the next heartbeat.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::mpsc;

use crate::v4::bulk::counters::BulkCounters;
use crate::v4::clock::{self, timer_at, Instant};
use crate::v4::codec::channel::ping as ping_codec;
use crate::v4::io::control_loop::heartbeat::HeartbeatState;
use crate::v4::io::progress::IoProgress;
use crate::v4::io::control_loop::WriteError;
use crate::v4::io::read_task::SessionOutcome;
use crate::v4::router::{ConnectionInfo, ConnectionPhase, FrameRouter};
use crate::v4::session::state::{SessionEvent, SessionState};
use crate::v4::wire::failure::FailureCode;
use crate::v4::wire::frame_kind::{ChannelKind, FrameType};
use crate::v4::wire::outbound::{ControlCommand, OutboundFrame, Payload};

use crate::v4::handlers::channel::deliveries;

use super::state::ControlState;
use super::{FrameLoop, Handled, LaneShutdown};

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
    mut lane_ended: tokio::sync::watch::Receiver<super::LaneEnd>,
    mut read_ended: tokio::sync::oneshot::Receiver<SessionOutcome>,
) -> SessionOutcome {
    let mut heartbeat = HeartbeatState::new(
        clock::now(),
        Duration::from_millis(state.config.heartbeat_interval_ms),
        Duration::from_millis(state.config.heartbeat_response_timeout_ms),
        counters,
        progress,
    );

    // The lane's one timer, and the instant it is set to: `None` once it
    // has fired, so that it is set again whatever is next.
    let mut armed = Some(next_deadline(&heartbeat, &state));
    let deadline = tokio::time::sleep_until(timer_at(next_deadline(&heartbeat, &state)));
    tokio::pin!(deadline);
    // This lane's own handles on what the frame loop shares, taken once:
    // the loop is borrowed mutably while a frame is handled.
    let encoder = Arc::clone(frame_loop.encoder());
    let shared = Arc::clone(frame_loop.shared());

    tracing::debug!("control lane: task started");

    loop {
        let next = next_deadline(&heartbeat, &state);
        if armed != Some(next) {
            deadline.as_mut().reset(timer_at(next));
            armed = Some(next);
        }

        tokio::select! {
            biased;

            Some(WriteError::Io(error)) = write_error_rx.recv() => {
                let outcome = gone(&frame_loop, "the write task", SessionOutcome::write_failed(&error));
                return terminate(router.as_ref(), &info, &frame_loop, outcome);
            }

            // Another lane ended for a reason of its own: that is why the
            // session ends, and what the application is told.
            Ok(()) = lane_ended.changed() => {
                let reason = lane_ended.borrow_and_update().clone();
                if let Some(outcome) = reason {
                    let outcome = gone(&frame_loop, "another lane", outcome);
                    return terminate(router.as_ref(), &info, &frame_loop, outcome);
                }
            }

            // Frames before the heartbeat's timers: a PONG that has arrived
            // is taken before its window is judged to have passed.
            frame = rx.recv() => {
                // The read task has ended and every frame it delivered is
                // handled. Its reason was left before the inbox closed;
                // with none (it ended because a lane did) the connection
                // is lost.
                let Some(frame) = frame else {
                    let outcome = read_ended.try_recv().unwrap_or(SessionOutcome::ConnectionLost);
                    let outcome = gone(&frame_loop, "the read task", outcome);
                    return terminate(router.as_ref(), &info, &frame_loop, outcome);
                };
                tracing::debug!(
                    session_seq = frame.envelope.session_seq,
                    "control lane: frame received"
                );
                let rotation = frame.is_rotation();
                // A delivery is numbered as it arrives, whatever becomes of
                // it: its sender numbered it as it left.
                let delivery = frame.frame_type.ok().filter(|frame| deliveries::is_delivery(*frame)).map(|_| state.received.arrived());
                let handled = frame_loop
                    .handle_frame(frame, delivery, |parts, outbound| {
                        // A PONG needs the heartbeat state, which only this
                        // lane holds.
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
                            &mut state, &shared, router.as_ref(), &info, outbound, delivery, parts,
                        )
                    })
                    .await;
                match handled {
                    // A rotation frame's keys are installed once its answer
                    // is sealed, and the read task, which waits on every
                    // rotation frame, released.
                    Ok(_) if rotation => {
                        let before = state.rotation.epoch();
                        if state.rotation.settle().await.is_err() {
                            tracing::debug!("control lane: audit chains ended during a rotation — exiting");
                            return terminate(router.as_ref(), &info, &frame_loop, LaneShutdown::Closed.outcome());
                        }
                        // A rotation frame that installed the next epoch
                        // is this end's rotation, counted once.
                        if state.rotation.epoch() != before {
                            heartbeat.counters().event(&heartbeat.counters().key_rotations);
                        }
                    }
                    // A delivery applied is one the application took; one
                    // refused was answered as it was. A PING or PONG may
                    // have advanced the peer's progress over our packets.
                    Ok(handled) => {
                        if let (Handled::Applied, Some(delivery)) = (handled, delivery) {
                            state.received.taken(delivery);
                        }
                        state.release_acknowledged();
                    }
                    Err(exit) => {
                        tracing::debug!(?exit, "control lane: ended by the frame it handled");
                        return terminate(router.as_ref(), &info, &frame_loop, exit.outcome());
                    }
                }

                // Deliveries taken are acknowledged together: when nothing
                // more waits to be handled, or when enough are owed that
                // their sender should not wait on the rest.
                if let Err(shutdown) = acknowledge(&mut state, &mut frame_loop, rx.is_empty()).await {
                    tracing::debug!(?shutdown, "control lane: CHANNEL_ACK not sent — exiting");
                    return terminate(router.as_ref(), &info, &frame_loop, shutdown.outcome());
                }

                if let Err(shutdown) = answer_unanswered(&mut state, &mut frame_loop, clock::now()).await {
                    return terminate(router.as_ref(), &info, &frame_loop, shutdown.outcome());
                }

                if let Some(outcome) = check_deadlines(&mut state, &frame_loop, router.as_ref(), &info) {
                    return outcome;
                }

                if let Some(outcome) = terminal_outcome(&mut state, &frame_loop) {
                    return terminate(router.as_ref(), &info, &frame_loop, outcome);
                }
            }

            // The earliest deadline has passed: each owner is asked what is
            // due now. After the frames above, so that an answer already
            // here is taken before its window is judged.
            () = &mut deadline => {
                armed = None;
                // The timer says `next` has passed, whatever a clock read
                // on another footing makes of it.
                let now = clock::now().max(next);
                if let Err(shutdown) = answer_unanswered(&mut state, &mut frame_loop, now).await {
                    return terminate(router.as_ref(), &info, &frame_loop, shutdown.outcome());
                }
                if heartbeat.answer_due().is_some_and(|due| now >= due) {
                    if let Some(outcome) = handle_pong_timeout(&mut heartbeat, &mut state, &frame_loop, router.as_ref(), &info) {
                        return outcome;
                    }
                }
                if now >= heartbeat.ping_due() {
                    tracing::debug!("control lane: heartbeat tick");
                    heartbeat.looked(now);
                    if let Some(outcome) = handle_heartbeat_tick(
                        &mut heartbeat, &mut state, &mut frame_loop, router.as_ref(), &info,
                    ).await {
                        return outcome;
                    }
                }
                if let Some(outcome) = check_deadlines(&mut state, &frame_loop, router.as_ref(), &info) {
                    return outcome;
                }
            }

            Some(command) = command_rx.recv() => match command {
                ControlCommand::Send { frame, sent } => {
                    tracing::debug!(?frame, "control lane: sequenced frame");
                    if let Err(shutdown) = frame_loop.emit(frame).await {
                        tracing::debug!(?shutdown, "control lane: sequenced frame not sent — exiting");
                        return terminate(router.as_ref(), &info, &frame_loop, shutdown.outcome());
                    }
                    let _ = sent.send(());
                }
                ControlCommand::Rotate { done } => {
                    if let Err(shutdown) = rotate(&mut state, &mut frame_loop, Some(done)).await {
                        return terminate(router.as_ref(), &info, &frame_loop, shutdown.outcome());
                    }
                }
            },

            // The epoch's keys have sealed half their budget: rotate. One
            // already in progress, ours or the peer's, serves; one that
            // cannot start now is asked for again at each heartbeat tick.
            () = encoder.rekey_due() => {
                if let Err(shutdown) = rotate(&mut state, &mut frame_loop, None).await {
                    return terminate(router.as_ref(), &info, &frame_loop, shutdown.outcome());
                }
            }

            // No rotation came in the second half of the budget: the
            // session ends before its keys seal beyond it.
            () = encoder.key_budget_spent() => {
                if encoder.is_key_budget_spent() {
                    tracing::error!("control lane: the epoch's key budget is spent with no rotation — terminating");
                    let told = OutboundFrame::channel_error(FailureCode::NonceExhausted, None, "key budget spent");
                    if let Err(shutdown) = frame_loop.emit(told).await {
                        tracing::debug!(?shutdown, "control lane: CHANNEL_ERROR not sent");
                    }
                    return terminate(router.as_ref(), &info, &frame_loop, SessionOutcome::NonceExhausted);
                }
            }

            // The application's frames, in the order it queued them, and
            // none while as many deliveries as the session allows await
            // the peer's answer: the frames then wait in the send window,
            // which is what holds the application back.
            Some(queued) = outbound_rx.recv(), if !state.unacknowledged.is_full() => {
                tracing::debug!("control lane: client outbound received");
                if let OutboundFrame::Channel { kind: ChannelKind::Goodbye, .. } = &queued.frame {
                    tracing::info!(
                        local_goodbye_already_sent = state.local_goodbye_sent,
                        "control lane: outbound GOODBYE from application"
                    );
                    if !state.local_goodbye_sent {
                        let _ = frame_loop.shared().write().session_state.apply(SessionEvent::GoodbyeSent);
                        state.local_goodbye_sent = true;
                        state.drain_deadline = Some(crate::v4::clock::now() + state.config.deadlines.drain);
                        tracing::info!("control lane: GOODBYE state applied, drain deadline set");
                    }
                }

                // Our answer to a request of the peer's frees its place. An
                // answer to a request this end does not owe one is not
                // sent: an end answers only what it was asked, once, within
                // the time its requester waits.
                if let Err(unasked) = state.pending_requests.settle(clock::now(), &queued.frame) {
                    tracing::warn!(conn_id = info.conn_id, request = unasked.0, "control lane: answer to a request not owed one — not sent");
                    // An answer whose body went ahead of it leaves that
                    // body with the peer, named by nothing: the peer is
                    // told to hold it no longer.
                    if let Some(reset) = unnamed_body(&queued.frame) {
                        if let Err(shutdown) = frame_loop.emit(reset).await {
                            return terminate(router.as_ref(), &info, &frame_loop, shutdown.outcome());
                        }
                    }
                    continue;
                }
                // A delivery of ours is numbered as it leaves, in the
                // order the peer receives it; a request among them is
                // kept until its answer.
                if let Some(sent) = deliveries::sent(&queued.frame) {
                    let number = state.unacknowledged.sent(sent.message_id, sent.asks);
                    tracing::trace!(message_id = %sent.message_id, number, asks = sent.asks, "control lane: delivery sent");
                }

                if let Err(shutdown) = frame_loop.emit_queued(queued).await {
                    tracing::debug!(?shutdown, "control lane: the application's frame not sent — exiting");
                    return terminate(router.as_ref(), &info, &frame_loop, shutdown.outcome());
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

/// When the lane next has something to do by time alone (the module's
/// "Time").
fn next_deadline(heartbeat: &HeartbeatState, state: &ControlState) -> Instant {
    earliest(
        heartbeat.ping_due(),
        [heartbeat.answer_due(), state.drain_deadline, state.rotation.commit_due(), state.pending_requests.next_reply_time()],
    )
}

/// Answer, for the application that has not, every request whose reply
/// time has come at `now`: its requester is told
/// (`FailureCode::ReplyTimeout`) when it stops waiting, and the request
/// is owed nothing more. A request is thereby answered once whatever its
/// taker does, so its requester's record of it ends.
async fn answer_unanswered(state: &mut ControlState, frame_loop: &mut FrameLoop, now: Instant) -> Result<(), LaneShutdown> {
    while let Some(request) = state.pending_requests.unanswered(now) {
        tracing::debug!(request = request.get(), "control lane: a request unanswered at its reply time — rejected for its application");
        frame_loop
            .emit(OutboundFrame::reject(request, FailureCode::ReplyTimeout, "not answered within the time its requester waits"))
            .await?;
    }
    Ok(())
}

/// The STREAM_RESET of the body `frame` names, when it is a datagram
/// whose body was sent ahead of it: what is sent in place of a datagram
/// that is not, so its body is not left with the peer. The body's
/// transfer has ended, so the reset names it on whichever body stream.
fn unnamed_body(frame: &OutboundFrame) -> Option<OutboundFrame> {
    let OutboundFrame::Datagram { kind, payload } = frame else { return None };
    let sent_ahead = crate::v4::codec::datagram::body_transfer(*kind, payload)?;
    Some(OutboundFrame::stream_reset(crate::v4::wire::constants::FIRST_BODY_STREAM, sent_ahead, FailureCode::ReplyTimeout))
}

/// The earliest of `always`, which is always due at some instant, and
/// those of `sometimes` that are due at all.
fn earliest<const N: usize>(always: Instant, sometimes: [Option<Instant>; N]) -> Instant {
    sometimes.into_iter().flatten().fold(always, Instant::min)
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
    // A PING asks whether an established session's peer is still there. A
    // closing session does not ask: its drain deadline bounds it, and its
    // peer may have hung up already.
    let established = frame_loop.shared().read().session_state == SessionState::Established;
    if established && heartbeat.since_received(now) >= Duration::from_millis(interval_ms) && !heartbeat.awaiting_pong() {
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
        if let Err(shutdown) = frame_loop.emit(frame).await {
            tracing::debug!(nonce, ?shutdown, "control lane: PING not sent — exiting");
            return Some(terminate(router, info, frame_loop, shutdown.outcome()));
        }

        // Sent now, not when the tick fired: the emit above may have waited.
        let sent = crate::v4::clock::now();
        heartbeat.ping_sent(sent);
        tracing::debug!(nonce, window = ?heartbeat.answer_window(sent), "control lane: PING sent");
    }

    // A rotation that came due and did not start (its request lost to
    // the peer's, which then did not complete) is still due.
    if frame_loop.encoder().is_rekey_due() {
        if let Err(shutdown) = rotate(state, frame_loop, None).await {
            return Some(terminate(router, info, frame_loop, shutdown.outcome()));
        }
    }

    check_deadlines(state, frame_loop, router, info)
}

/// Send the CHANNEL_ACK owed for the deliveries the application took,
/// when one is due: with the inbox `idle` whatever is owed, otherwise only
/// once a stride of them is (`config::Queues::acknowledgement_stride`).
async fn acknowledge(state: &mut ControlState, frame_loop: &mut FrameLoop, idle: bool) -> Result<(), LaneShutdown> {
    let owed = state.received.owed();
    if owed == 0 || !(idle || owed >= state.config.queues.acknowledgement_stride()) {
        return Ok(());
    }
    match state.received.acknowledge() {
        Some(through) => frame_loop.emit(OutboundFrame::ack(through.get())).await,
        None => Ok(()),
    }
}

/// Begin a key rotation and send its ROTATE_INIT; `done`, if any, hears
/// how it ends. Nothing is sent when none starts
/// (`KeyRotation::initiate`).
async fn rotate(
    state: &mut ControlState,
    frame_loop: &mut FrameLoop,
    done: Option<crate::v4::handlers::channel::rotate::RotationDone>,
) -> Result<(), LaneShutdown> {
    match state.rotation.initiate(crate::v4::clock::now(), done) {
        Some(init) => frame_loop.emit(init).await.inspect_err(|shutdown| {
            tracing::debug!(?shutdown, "control lane: ROTATE_INIT not sent — exiting");
        }),
        None => Ok(()),
    }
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
                peer_goodbye_received: state.peer_said_goodbye,
                active_streams: 0,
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
        Some(error) => SessionOutcome::ChannelError { code: error.code, cause: error.cause, message: error.message },
        None => SessionOutcome::Closed { peer_initiated: state.peer_said_goodbye },
    })
}

/// How the session ends when one of its tasks ends with `outcome`: a
/// session that was closing when its connection was lost has closed.
/// Once an end has said GOODBYE the peer's end of the socket going is the
/// close's last step, and whichever task meets it first, reading or
/// writing, has met the same thing. Any other outcome stands.
fn closing(session_state: SessionState, outcome: SessionOutcome) -> SessionOutcome {
    match (outcome, session_state) {
        (SessionOutcome::ConnectionLost, SessionState::Draining) => SessionOutcome::Closed { peer_initiated: true },
        (outcome, _) => outcome,
    }
}

/// [`closing`] for the session as it stands, said in the log at the level
/// of what happened: a close and a peer gone are how sessions end; the
/// rest are failures. `found` is the task that ended.
fn gone(frame_loop: &FrameLoop, found: &'static str, outcome: SessionOutcome) -> SessionOutcome {
    let session_state = frame_loop.shared().read().session_state;
    let outcome = closing(session_state, outcome);
    match &outcome {
        SessionOutcome::Closed { .. } => tracing::debug!(found, ?session_state, ?outcome, "control lane: the session closed"),
        SessionOutcome::ConnectionLost => tracing::info!(found, ?session_state, "control lane: the peer is gone"),
        failed => tracing::error!(found, ?session_state, outcome = ?failed, "control lane: a task of the session failed"),
    }
    outcome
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

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    /// The lane's timer is set to whichever deadline comes first, and one
    /// that is not running does not hold it.
    #[test]
    fn the_lane_waits_for_the_earliest_of_what_is_due() {
        let start = Instant::from_nanos(1_000);
        let ping = start + 15 * SECOND;
        assert_eq!(earliest(ping, [None, None, None]), ping, "only the next look at the peer's silence");
        // A drain that ends long before the next heartbeat is acted on
        // when it ends.
        let drain = start + 5 * SECOND;
        assert_eq!(earliest(ping, [None, Some(drain), None]), drain);
        let answer = start + SECOND;
        assert_eq!(earliest(ping, [Some(answer), Some(drain), Some(start + 30 * SECOND)]), answer);
        assert_eq!(earliest(ping, [None, None, Some(start + 30 * SECOND)]), ping, "a later deadline does not delay it");
    }

    /// The connection lost while the session closes is the close, whether
    /// the read task or the write task met it; lost at any other time, or
    /// ended any other way, it is what it was.
    #[test]
    fn a_connection_lost_while_closing_is_the_close_and_nothing_else_is() {
        let lost_writing = SessionOutcome::write_failed(&std::io::Error::from_raw_os_error(libc::EPIPE));
        assert!(matches!(closing(SessionState::Draining, lost_writing.clone()), SessionOutcome::Closed { peer_initiated: true }));
        assert!(matches!(closing(SessionState::Draining, SessionOutcome::ConnectionLost), SessionOutcome::Closed { peer_initiated: true }));
        assert!(matches!(closing(SessionState::Established, lost_writing), SessionOutcome::ConnectionLost));
        let failed = SessionOutcome::write_failed(&std::io::Error::from_raw_os_error(libc::EIO));
        assert!(matches!(closing(SessionState::Draining, failed), SessionOutcome::SubstrateWriteFailed { .. }));
        assert!(matches!(closing(SessionState::Draining, SessionOutcome::RotationTimeout), SessionOutcome::RotationTimeout));
    }

    /// An answer not sent, whose body was: the peer is told to let go of
    /// that body. An answer that carries its payload leaves nothing.
    #[test]
    fn an_answer_not_sent_resets_the_body_that_went_ahead_of_it() {
        use crate::v4::codec::datagram::Body;
        use crate::v4::codec::stream::reset;
        use crate::v4::wire::frame_kind::StreamKind;

        let asked = std::num::NonZeroU64::new(3).expect("three is not zero");
        let sent_ahead = uuid::Uuid::from_u128(0xB0D7);
        let Some(OutboundFrame::Data { kind: StreamKind::Reset, payload, .. }) = unnamed_body(&OutboundFrame::reply(asked, 0, Body::Transfer(sent_ahead)))
        else {
            panic!("a body named by an answer not sent is reset")
        };
        assert_eq!(reset::decode(&payload).expect("a STREAM_RESET").transfer_id, sent_ahead);
        assert!(unnamed_body(&OutboundFrame::reply(asked, 0, b"within the frame")).is_none());
        assert!(unnamed_body(&OutboundFrame::ack(1)).is_none());
    }
}
