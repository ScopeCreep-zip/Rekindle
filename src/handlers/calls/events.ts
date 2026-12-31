import { startRing, stopActiveRing } from "../../actions/calls_ring";
import { subscribeChatEvents, type UnlistenFn } from "../../ipc/channels";
import { commands } from "../../ipc/commands";
import { nodeNowMs } from "../../ipc/node_time";
import { type CallEntry, callsState, setCallsState } from "../../stores/calls.store";
import { setNotificationState } from "../../stores/notification.store";
import { settingsState } from "../../stores/settings.store";
import { addToast } from "../../stores/toast.store";
import { setVoiceState } from "../../stores/voice.store";
import { playBusyTone, playIncomingRing, playOutgoingRingback } from "../../utils/ringtone";

/// Wave 12 W12.8 — push a `missed_call` row into the notification inbox
/// so the user sees a Call-back / Send Message action even after the
/// call has terminated. The call entry carries the Host's shown name.
function pushMissedCallNotification(
  { callId, peerKey, displayName, kind }: CallEntry,
  outgoing: boolean
): void {
  setNotificationState("notifications", (prev) => [
    ...prev,
    {
      id: crypto.randomUUID(),
      type: "missed_call",
      title: outgoing ? "Call not answered" : "Missed call",
      body: `${displayName} (${kind})`,
      timestamp: nodeNowMs(),
      read: false,
      callId,
      peerKey,
      callKind: kind,
    },
  ]);
}

/// Wires the call-signalling family into `calls.store`. Components read
/// from the store; nothing else owns call state.
///
/// Every window that shows a call (buddy list, chat, DM, call) keeps its
/// store current. Only the `owner` — the buddy list — acts on the user's
/// behalf: ringing, toasts, missed-call rows, opening the conversation.
/// Each webview is a separate JS context, so without this split every
/// open window rang and toasted.
///
/// The backend collapsed four 1:1/group variant pairs into one each, so
/// `incoming`, `connected` and `ended` now branch on their payload
/// rather than on which of two events arrived. `ended` covers both,
/// which is why it clears the group slot too — the old `callEnded` arm
/// did not, and a 1:1 `CallEnd` for a group call left the panel up.
export function subscribeCallEvents({
  owner,
  groupScope,
  callScope,
}: {
  owner: boolean;
  groupScope?: string;
  callScope?: string;
}): Promise<UnlistenFn> {
  /// Run a user-facing side effect only in the owning window.
  const asOwner = (effect: () => void): void => {
    if (owner) effect();
  };
  const toast = (message: string): void => asOwner(() => addToast(message, "info"));
  return subscribeChatEvents((event) => {
    if ("channelMessage" in event) {
      const msg = event.channelMessage;
      if ("conversationFocusRequested" in msg) {
        // Carry the Host's reason through to native window presentation.
        const { peerKey, reason } = msg.conversationFocusRequested;
        if (owner) void commands.openChatWindow(peerKey, reason);
      }
      return;
    }

    if (!("call" in event)) return;
    const call = event.call;

    if ("started" in call) {
      // W15.6 — backend-emitted on start_dm_call. Seed outgoingCall
      // store from authoritative backend payload (no local clock
      // arithmetic) and start the synthesized ringback. CLI/TUI
      // would react identically (print "Calling X…" + terminal
      // bell). Per feedback_backend_owns_policy.md.
      const { callId, kind, peerKey, peerDisplayName, expiresAtMs } = call.started;
      const seed: CallEntry = {
        callId,
        peerKey,
        displayName: peerDisplayName,
        kind: kind as "audio" | "video",
        expiresAtMs,
        startedAtMs: nodeNowMs(),
        status: "calling",
      };
      setCallsState("outgoingCall", seed);
      if (settingsState.ringtoneEnabled) {
        asOwner(() => startRing(playOutgoingRingback({ volume: settingsState.ringtoneVolume })));
      }
      return;
    }

    if ("groupStarted" in call) {
      // GV3 — our own group call, ringing its invitees, from the Host's
      // payload (as `started` seeds a 1:1's outgoing call): its group's
      // window shows Cancel until it connects or ends.
      const { callId, kind, participants, groupId, expiresAtMs } = call.groupStarted;
      if (groupScope && groupId !== groupScope) return;
      const self = participants.find((participant) => participant.isSelf);
      if (!self) return;
      if (groupId && (groupId === groupScope || callId === callScope)) {
        void loadGroupRingStatus();
        setCallsState("groupRings", callId, {
          callId,
          groupId,
          kind: kind as "audio" | "video",
          expiresAtMs,
          legs: participants
            .filter((p) => !p.isSelf)
            .map(({ displayName }, ordinal) => ({
              ordinal,
              displayName,
              state: "pending" as const,
            })),
        });
      }
      setCallsState("outgoingGroupCall", {
        callId,
        initiatorKey: self.publicKey,
        displayName: self.displayName,
        kind: kind as "audio" | "video",
        participants,
        groupId,
        accepted: [],
        startedAtMs: nodeNowMs(),
        expiresAtMs,
      });
      if (settingsState.ringtoneEnabled) {
        asOwner(() => startRing(playOutgoingRingback({ volume: settingsState.ringtoneVolume })));
      }
      return;
    }

    if ("incoming" in call) {
      const { callId, from, displayName, kind, participants, isGroup, groupId, expiresAtMs } =
        call.incoming;
      if (groupScope && groupId !== groupScope) return;

      if (isGroup) {
        if (groupId && (groupScope || callScope)) void loadGroupRingStatus();
        // Wave 12 W12.9 — incoming group call. Push into the queue;
        // GroupCallPanel reads incomingGroupCalls[0].
        setCallsState("incomingGroupCalls", (prev) => [
          ...prev,
          {
            callId,
            initiatorKey: from,
            displayName,
            kind: kind as "audio" | "video",
            participants,
            groupId,
            accepted: [],
            startedAtMs: nodeNowMs(),
            expiresAtMs,
          },
        ]);
        // W12-fix.B — always ring (background or foreground). The
        // window-focus path is handled by the backend bringing the
        // window forward (W12-fix.C); the ring is the audio cue.
        if (!settingsState.ringtoneEnabled) return;
        asOwner(() => startRing(playIncomingRing({ volume: settingsState.ringtoneVolume })));
        return;
      }

      const entry: CallEntry = {
        callId,
        peerKey: from,
        displayName,
        kind: kind as "audio" | "video",
        expiresAtMs,
        startedAtMs: nodeNowMs(),
      };
      // Queue if multiple offers race in — IncomingCallModal shows
      // the head of the list.
      setCallsState("incomingCalls", (prev) => [...prev, entry]);
      // W12-fix.B — ring even when the window is hidden / unfocused;
      // hearing the call is the WHOLE point. Web Audio plays from
      // background webviews fine; only the buddy list (the owner) rings.
      // - Already-in-call gets the call-waiting beep instead of a full
      //   ring (Discord/Telegram convention).
      // - User can disable ringtone entirely via settingsState.
      if (!settingsState.ringtoneEnabled) return;
      if (callsState.activeCall != null) {
        asOwner(() => startRing(playBusyTone({ volume: settingsState.ringtoneVolume * 0.6 })));
      } else {
        asOwner(() => startRing(playIncomingRing({ volume: settingsState.ringtoneVolume })));
      }
      return;
    }

    if ("connected" in call) {
      const { callId, direct, groupId } = call.connected;
      asOwner(stopActiveRing);

      if (direct == null) {
        if (groupId && (groupId === groupScope || callId === callScope)) void loadGroupRingStatus();
        // Wave 12 W12.9 — promote a group call to active. A group call
        // has no single peer, which is exactly what `direct: null` says.
        // Our own ring answered (GV3): it becomes the active call.
        const ours = callsState.outgoingGroupCall;
        if (ours && ours.callId === callId) {
          setCallsState("activeGroupCall", { ...ours, groupId });
          setCallsState("outgoingGroupCall", null);
          return;
        }
        const head = callsState.incomingGroupCalls.find((c) => c.callId === callId);
        if (head) {
          // The connect's group as the Host sends it, never the ring's in its place.
          setCallsState("activeGroupCall", { ...head, groupId, accepted: [head.initiatorKey] });
          setCallsState("incomingGroupCalls", (p) => p.filter((c) => c.callId !== callId));
        }
        return;
      }

      // W13.11 — fire-and-forget signaling guarantees the backend's
      // start_dm_call returns synchronously BEFORE any connected
      // event can fire. Match by exact callId.
      const out = callsState.outgoingCall;
      if (out && out.callId === callId) {
        setCallsState("activeCall", out);
        setCallsState("outgoingCall", null);
      } else {
        const idx = callsState.incomingCalls.findIndex((c) => c.callId === callId);
        if (idx >= 0) {
          const entry = callsState.incomingCalls[idx];
          setCallsState("activeCall", entry);
          setCallsState("incomingCalls", (prev) => prev.filter((_, i) => i !== idx));
        }
      }
      // W14.2 — backend told us the camera policy. Tauri reacts by
      // starting capture; the policy itself lives in the backend's
      // event emit (not here).
      if (direct.expectedLocalCamera) {
        setVoiceState("cameraOn", true);
      }
      return;
    }

    if ("ringing" in call) {
      // W13 — receiver acknowledged our invite and is ringing the
      // user. Flip the OutgoingCallPanel label from "Calling…" to
      // "Ringing…" via a status field on the entry.
      const out = callsState.outgoingCall;
      if (out && out.callId === call.ringing.callId) {
        setCallsState("outgoingCall", "status", "ringing");
      }
      return;
    }

    if ("timedOut" in call) {
      const { callId } = call.timedOut;
      asOwner(stopActiveRing);
      const out = callsState.outgoingCall;
      if (out?.callId === callId) {
        if (owner) pushMissedCallNotification(out, true);
        setCallsState("outgoingCall", null);
        toast("Call timed out — no answer");
      }
      // Refresh missed list — the backend wrote a row for the
      // local user so the badge ticks up.
      if (owner) void refreshMissedCalls();
      return;
    }

    if ("missed" in call) {
      const { callId } = call.missed;
      asOwner(stopActiveRing);
      const idx = callsState.incomingCalls.findIndex((c) => c.callId === callId);
      if (idx >= 0) {
        const entry = callsState.incomingCalls[idx];
        if (owner) pushMissedCallNotification(entry, false);
        setCallsState("incomingCalls", (prev) => prev.filter((_, i) => i !== idx));
      }
      if (owner) void refreshMissedCalls();
      return;
    }

    if ("declined" in call) {
      const { callId, reason } = call.declined;
      asOwner(stopActiveRing);
      if (callsState.outgoingCall?.callId === callId) {
        setCallsState("outgoingCall", null);
      }
      toast(reason ? `Call declined: ${reason}` : "Call declined");
      return;
    }

    if ("participantJoined" in call) {
      const { callId, participantPubkey } = call.participantJoined;
      const cur = callsState.activeGroupCall;
      if (cur && cur.callId === callId && !cur.accepted.includes(participantPubkey)) {
        setCallsState("activeGroupCall", "accepted", (a) => [...a, participantPubkey]);
      }
      return;
    }

    const outcome =
      "groupRingConfirmed" in call
        ? { ...call.groupRingConfirmed, state: "confirmed" as const }
        : "groupRingWithdrawn" in call
          ? { ...call.groupRingWithdrawn, state: "withdrawn" as const }
          : "groupRingNotReached" in call
            ? { ...call.groupRingNotReached, state: "notReached" as const }
            : null;
    if (outcome) {
      const { callId, groupId, legOrdinal, state } = outcome;
      if (groupId !== groupScope && callId !== callScope) return;
      if (!callsState.groupRings[callId]) {
        void loadGroupRingStatus();
        return;
      }
      setCallsState("groupRings", callId, "legs", (legs) =>
        legs.map((leg) => (leg.ordinal === legOrdinal ? { ...leg, state } : leg))
      );
      return;
    }

    if ("participantLeft" in call) {
      const { callId, participantPubkey } = call.participantLeft;
      const cur = callsState.activeGroupCall;
      if (cur && cur.callId === callId) {
        setCallsState("activeGroupCall", "accepted", (a) =>
          a.filter((p) => p !== participantPubkey)
        );
      }
      return;
    }

    if ("reactionReceived" in call) {
      // Wave 12 W12.11 — peer fired an emoji reaction. Push to the
      // recent-reactions list with a fresh id; ReactionFloater
      // animates and clears after the float window.
      const { callId, sender, emoji, timestampMs } = call.reactionReceived;
      if (callsState.activeCall?.callId !== callId) return;
      setCallsState("recentReactions", (prev) => [
        ...prev,
        { id: crypto.randomUUID(), emoji, sender, timestampMs },
      ]);
      return;
    }

    if ("mediaStateChanged" in call) {
      // Wave 12 W12.6 — peer flipped audio/video/screen. Drop if our
      // local last-update is newer (last-write-wins per timestamp).
      const { callId, audio, video, screen, timestampMs } = call.mediaStateChanged;
      const updateSlot = (slot: "activeCall" | "outgoingCall", entry: CallEntry | null): void => {
        if (entry == null || entry.callId !== callId) return;
        const cur = entry.peerMediaState;
        if (cur && cur.timestampMs >= timestampMs) return;
        setCallsState(slot, "peerMediaState", { audio, video, screen, timestampMs });
      };
      updateSlot("activeCall", callsState.activeCall);
      updateSlot("outgoingCall", callsState.outgoingCall);
      const idx = callsState.incomingCalls.findIndex((c) => c.callId === callId);
      if (idx >= 0) {
        const cur = callsState.incomingCalls[idx].peerMediaState;
        if (!cur || cur.timestampMs < timestampMs) {
          setCallsState("incomingCalls", idx, "peerMediaState", {
            audio,
            video,
            screen,
            timestampMs,
          });
        }
      }
      return;
    }

    if ("ended" in call) {
      // Hangup / cancel / remote-end — fires from end_dm_call (local
      // emit) and from process_envelope::CallEnd (peer's CallEnd
      // payload). W15.1 — clear ALL call slots that might reference
      // this callId, not just activeCall + outgoingCall.
      // Cancel-while-ringing path: peer's CallEnd arrives while we're
      // still in IncomingCall state — without filtering incomingCalls,
      // the IncomingCallModal stays zombie because head() still
      // returns the entry.
      const { callId, reason } = call.ended;
      const wasScoped = callsState.groupRings[callId] || callId === callScope;
      setCallsState("groupRings", callId, undefined);
      if (wasScoped || callsState.groupCall?.callId === callId) {
        setCallsState("groupCall", null);
        void loadGroupRingStatus();
      }
      asOwner(stopActiveRing);
      if (callsState.activeCall?.callId === callId) {
        setCallsState("activeCall", null);
      }
      if (callsState.outgoingCall?.callId === callId) {
        setCallsState("outgoingCall", null);
      }
      // Group slots too: one `ended` now covers both call shapes.
      if (callsState.activeGroupCall?.callId === callId) {
        setCallsState("activeGroupCall", null);
      }
      if (callsState.outgoingGroupCall?.callId === callId) {
        setCallsState("outgoingGroupCall", null);
      }
      setCallsState("incomingGroupCalls", (p) => p.filter((c) => c.callId !== callId));
      setCallsState("incomingCalls", (prev) => prev.filter((c) => c.callId !== callId));
      if (reason) {
        toast(`Call ended: ${reason}`);
      }
    }
  });
}

let groupSnapshotRequest = 0;

export async function loadGroupRingStatus(): Promise<void> {
  const request = ++groupSnapshotRequest;
  const snapshot = await commands.groupRingStatus();
  if (request !== groupSnapshotRequest) return;
  setCallsState("groupCall", snapshot);
  if (snapshot?.ring) setCallsState("groupRings", snapshot.callId, snapshot.ring);
}

export async function refreshMissedCalls(): Promise<void> {
  try {
    const rows = await commands.getMissedCalls();
    setCallsState(
      "missed",
      rows.map((r) => ({
        callId: r.callId,
        peerKey: r.peerKey,
        kind: r.kind,
        expiredAt: r.expiredAt,
      }))
    );
  } catch (e) {
    console.error("Failed to refresh missed calls:", e);
  }
}
