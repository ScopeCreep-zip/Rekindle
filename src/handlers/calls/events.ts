import { startRing, stopActiveRing } from "../../actions/calls_ring";
import { subscribeChatEvents, type UnlistenFn } from "../../ipc/channels";
import { commands } from "../../ipc/commands";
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
  setNotificationState((draft) => {
    const prev = draft.notifications;
    draft.notifications = [
      ...prev,
      {
        id: crypto.randomUUID(),
        type: "missed_call",
        title: outgoing ? "Call not answered" : "Missed call",
        body: `${displayName} (${kind})`,
        timestamp: Date.now(),
        read: false,
        callId,
        peerKey,
        callKind: kind,
      },
    ];
  });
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
export function subscribeCallEvents({ owner }: { owner: boolean }): Promise<UnlistenFn> {
  /// Run a user-facing side effect only in the owning window.
  const asOwner = (effect: () => void): void => {
    if (owner) effect();
  };
  const toast = (message: string): void => asOwner(() => addToast(message, "info"));
  return subscribeChatEvents((event) => {
    if ("channelMessage" in event) {
      const msg = event.channelMessage;
      if ("conversationFocusRequested" in msg) {
        // W14.3 — backend asked us to surface the conversation. Tauri
        // opens/focuses the ChatWindow. The "when" decision (after
        // CallInvite send / after Accept resolution) lives in the
        // backend; we just navigate.
        if (owner) void commands.openChatWindow(msg.conversationFocusRequested.peerKey);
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
        startedAtMs: Date.now(),
        status: "calling",
      };
      setCallsState((draft) => {
        draft.outgoingCall = seed;
      });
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
      const self = participants.find((participant) => participant.isSelf);
      if (!self) return;
      setCallsState((draft) => {
        draft.outgoingGroupCall = {
          callId,
          initiatorKey: self.publicKey,
          displayName: self.displayName,
          kind: kind as "audio" | "video",
          participants,
          groupId,
          accepted: [],
          startedAtMs: Date.now(),
          expiresAtMs,
        };
      });
      if (settingsState.ringtoneEnabled) {
        asOwner(() => startRing(playOutgoingRingback({ volume: settingsState.ringtoneVolume })));
      }
      return;
    }

    if ("incoming" in call) {
      const { callId, from, displayName, kind, participants, isGroup, groupId, expiresAtMs } =
        call.incoming;

      if (isGroup) {
        // Wave 12 W12.9 — incoming group call. Push into the queue;
        // GroupCallPanel reads incomingGroupCalls[0].
        setCallsState((draft) => {
          const prev = draft.incomingGroupCalls;
          draft.incomingGroupCalls = [
            ...prev,
            {
              callId,
              initiatorKey: from,
              displayName,
              kind: kind as "audio" | "video",
              participants,
              groupId,
              accepted: [],
              startedAtMs: Date.now(),
              expiresAtMs,
            },
          ];
        });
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
        startedAtMs: Date.now(),
      };
      // Queue if multiple offers race in — IncomingCallModal shows
      // the head of the list.
      setCallsState((draft) => {
        const prev = draft.incomingCalls;
        draft.incomingCalls = [...prev, entry];
      });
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
        // Wave 12 W12.9 — promote a group call to active. A group call
        // has no single peer, which is exactly what `direct: null` says.
        // Our own ring answered (GV3): it becomes the active call.
        const ours = callsState.outgoingGroupCall;
        if (ours && ours.callId === callId) {
          setCallsState((draft) => {
            draft.activeGroupCall = { ...ours, groupId };
          });
          setCallsState((draft) => {
            draft.outgoingGroupCall = null;
          });
          return;
        }
        const head = callsState.incomingGroupCalls.find((c) => c.callId === callId);
        if (head) {
          // The connect's group as the Host sends it, never the ring's in its place.
          setCallsState((draft) => {
            draft.activeGroupCall = { ...head, groupId, accepted: [head.initiatorKey] };
          });
          setCallsState((draft) => {
            const p = draft.incomingGroupCalls;
            draft.incomingGroupCalls = p.filter((c) => c.callId !== callId);
          });
        }
        return;
      }

      // W13.11 — fire-and-forget signaling guarantees the backend's
      // start_dm_call returns synchronously BEFORE any connected
      // event can fire. Match by exact callId.
      const out = callsState.outgoingCall;
      if (out && out.callId === callId) {
        setCallsState((draft) => {
          draft.activeCall = out;
        });
        setCallsState((draft) => {
          draft.outgoingCall = null;
        });
      } else {
        const idx = callsState.incomingCalls.findIndex((c) => c.callId === callId);
        if (idx >= 0) {
          const entry = callsState.incomingCalls[idx];
          setCallsState((draft) => {
            draft.activeCall = entry;
          });
          setCallsState((draft) => {
            const prev = draft.incomingCalls;
            draft.incomingCalls = prev.filter((_, i) => i !== idx);
          });
        }
      }
      // W14.2 — backend told us the camera policy. Tauri reacts by
      // starting capture; the policy itself lives in the backend's
      // event emit (not here).
      if (direct.expectedLocalCamera) {
        setVoiceState((draft) => {
          draft.cameraOn = true;
        });
      }
      return;
    }

    if ("ringing" in call) {
      // W13 — receiver acknowledged our invite and is ringing the
      // user. Flip the OutgoingCallPanel label from "Calling…" to
      // "Ringing…" via a status field on the entry.
      const out = callsState.outgoingCall;
      if (out && out.callId === call.ringing.callId) {
        setCallsState((draft) => {
          if (draft.outgoingCall?.callId === out.callId) draft.outgoingCall.status = "ringing";
        });
      }
      return;
    }

    if ("timedOut" in call) {
      const { callId } = call.timedOut;
      asOwner(stopActiveRing);
      const out = callsState.outgoingCall;
      if (out?.callId === callId) {
        if (owner) pushMissedCallNotification(out, true);
        setCallsState((draft) => {
          draft.outgoingCall = null;
        });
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
        setCallsState((draft) => {
          const prev = draft.incomingCalls;
          draft.incomingCalls = prev.filter((_, i) => i !== idx);
        });
      }
      if (owner) void refreshMissedCalls();
      return;
    }

    if ("declined" in call) {
      const { callId, reason } = call.declined;
      asOwner(stopActiveRing);
      if (callsState.outgoingCall?.callId === callId) {
        setCallsState((draft) => {
          draft.outgoingCall = null;
        });
      }
      toast(reason ? `Call declined: ${reason}` : "Call declined");
      return;
    }

    if ("participantJoined" in call) {
      const { callId, participantPubkey } = call.participantJoined;
      const cur = callsState.activeGroupCall;
      if (cur && cur.callId === callId && !cur.accepted.includes(participantPubkey)) {
        setCallsState((draft) => {
          const group = draft.activeGroupCall;
          if (group?.callId === callId && !group.accepted.includes(participantPubkey))
            group.accepted.push(participantPubkey);
        });
      }
      return;
    }

    if ("participantLeft" in call) {
      const { callId, participantPubkey } = call.participantLeft;
      const cur = callsState.activeGroupCall;
      if (cur && cur.callId === callId) {
        setCallsState((draft) => {
          const group = draft.activeGroupCall;
          if (group?.callId === callId)
            group.accepted = group.accepted.filter((p) => p !== participantPubkey);
        });
      }
      return;
    }

    if ("reactionReceived" in call) {
      // Wave 12 W12.11 — peer fired an emoji reaction. Push to the
      // recent-reactions list with a fresh id; ReactionFloater
      // animates and clears after the float window.
      const { callId, sender, emoji, timestampMs } = call.reactionReceived;
      if (callsState.activeCall?.callId !== callId) return;
      setCallsState((draft) => {
        const prev = draft.recentReactions;
        draft.recentReactions = [...prev, { id: crypto.randomUUID(), emoji, sender, timestampMs }];
      });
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
        setCallsState((draft) => {
          const slotEntry = draft[slot];
          if (slotEntry?.callId === callId)
            slotEntry.peerMediaState = { audio, video, screen, timestampMs };
        });
      };
      updateSlot("activeCall", callsState.activeCall);
      updateSlot("outgoingCall", callsState.outgoingCall);
      const idx = callsState.incomingCalls.findIndex((c) => c.callId === callId);
      if (idx >= 0) {
        const cur = callsState.incomingCalls[idx].peerMediaState;
        if (!cur || cur.timestampMs < timestampMs) {
          setCallsState((draft) => {
            draft.incomingCalls[idx].peerMediaState = {
              audio,
              video,
              screen,
              timestampMs,
            };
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
      asOwner(stopActiveRing);
      if (callsState.activeCall?.callId === callId) {
        setCallsState((draft) => {
          draft.activeCall = null;
        });
      }
      if (callsState.outgoingCall?.callId === callId) {
        setCallsState((draft) => {
          draft.outgoingCall = null;
        });
      }
      // Group slots too: one `ended` now covers both call shapes.
      if (callsState.activeGroupCall?.callId === callId) {
        setCallsState((draft) => {
          draft.activeGroupCall = null;
        });
      }
      if (callsState.outgoingGroupCall?.callId === callId) {
        setCallsState((draft) => {
          draft.outgoingGroupCall = null;
        });
      }
      setCallsState((draft) => {
        const p = draft.incomingGroupCalls;
        draft.incomingGroupCalls = p.filter((c) => c.callId !== callId);
      });
      setCallsState((draft) => {
        const prev = draft.incomingCalls;
        draft.incomingCalls = prev.filter((c) => c.callId !== callId);
      });
      if (reason) {
        toast(`Call ended: ${reason}`);
      }
    }
  });
}

export async function refreshMissedCalls(): Promise<void> {
  try {
    const rows = await commands.getMissedCalls();
    setCallsState((draft) => {
      draft.missed = rows.map((r) => ({
        callId: r.callId,
        peerKey: r.peerKey,
        kind: r.kind,
        expiredAt: r.expiredAt,
      }));
    });
  } catch (e) {
    console.error("Failed to refresh missed calls:", e);
  }
}
