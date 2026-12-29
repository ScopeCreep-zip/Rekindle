import { type Component, createMemo, onCleanup, onMount, Show } from "solid-js";
import { initVoiceEventListener } from "../actions/voice.actions";
import Titlebar from "../components/titlebar/Titlebar";
import ActiveCallPanel from "../components/voice/ActiveCallPanel";
import GroupRingLegs from "../components/voice/GroupRingLegs";
import { loadGroupRingStatus } from "../handlers/calls/events";
import { subscribeCallEvents } from "../handlers/calls.handlers";
import { startEventStream, type UnlistenFn } from "../ipc/channels";
import { commands } from "../ipc/commands";
import { nodeNowMs } from "../ipc/node_time";
import { type CallEntry, callsState, setCallsState } from "../stores/calls.store";
import { setVoiceState } from "../stores/voice.store";
import { setWindowKind } from "../utils/window_kind";

/// The call window: the one place a connected 1:1 call's controls and
/// media pipeline run. The backend opens it on connect
/// (`present_active_call`); it reads the call's current state with
/// `get_active_call`, then follows the call's events. When the call ends
/// the backend destroys this window (`retire_call_window`, plan CL2), so
/// its webview and media resources go with it; the "Call ended" fallback
/// shows only when the window opens after its call already ended.
function getCallIdFromUrl(): string {
  const params = new URLSearchParams(window.location.search);
  return params.get("id") ?? "";
}

const CallWindow: Component = () => {
  const callId = getCallIdFromUrl();
  const unlisteners: Promise<UnlistenFn>[] = [];

  /// Load this call's state from the backend: at mount, and again when the
  /// event stream says this window's state may be stale.
  async function load(): Promise<void> {
    const snapshot = await commands.getActiveCall(callId);
    if (!snapshot) return;
    const entry: CallEntry = {
      callId: snapshot.callId,
      peerKey: snapshot.peerKey,
      displayName: snapshot.displayName,
      kind: snapshot.kind,
      expiresAtMs: snapshot.expiresAtMs,
      startedAtMs: nodeNowMs(),
    };
    setCallsState(snapshot.connected ? "activeCall" : "outgoingCall", entry);
    // The window opens right after `connected`, which carries the camera
    // policy, so it applies the same policy from the snapshot: a video
    // call starts with the camera on.
    if (snapshot.connected && snapshot.kind === "video") {
      setVoiceState("cameraOn", true);
    }
  }

  onMount(async () => {
    unlisteners.push(subscribeCallEvents({ owner: false, callScope: callId }));
    // The backend sends a DM call's voice events (mute, speaking,
    // connection quality) to its call window too; without this the
    // panel's peer state never moved (plan C7.28).
    unlisteners.push(initVoiceEventListener());
    await startEventStream(() => {
      setCallsState("groupCall", null);
      setCallsState("groupRings", {});
      void load();
      void loadGroupRingStatus();
    });
    await Promise.all([load(), loadGroupRingStatus()]);
  });

  onCleanup(() => {
    for (const p of unlisteners) p.then((u) => u());
  });

  const call = createMemo(() => {
    const a = callsState.activeCall;
    if (a && a.callId === callId) return a;
    const o = callsState.outgoingCall;
    if (o && o.callId === callId) return o;
    return null;
  });

  setWindowKind("call");
  return (
    <div class="app-frame call-window-frame">
      <Titlebar title="Call" />
      <GroupRingLegs status={callsState.groupRings[callId]} />
      <Show
        when={call()}
        fallback={
          <Show when={!callsState.groupRings[callId]}>
            <div class="empty-placeholder">
              <div class="empty-placeholder-title">Call ended</div>
              <div class="empty-placeholder-subtitle">You can close this window.</div>
            </div>
          </Show>
        }
      >
        {(c) => <ActiveCallPanel call={c()} mode="popout" />}
      </Show>
    </div>
  );
};

export default CallWindow;
