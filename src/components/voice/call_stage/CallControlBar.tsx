import { type Component, Show } from "solid-js";
import {
  handleLeaveVoice,
  handleToggleDeafen,
  handleToggleMute,
} from "../../../actions/voice.actions";
import { q8ToPercent } from "../../../ipc/channels/voice_events";
import { setVoiceState, voiceState } from "../../../stores/voice.store";
import SkinGlyph from "../../common/SkinGlyph";
import ReactionsTray from "../ReactionsTray";
import SoundboardPanel from "../SoundboardPanel";

/// Bottom-centred call controls for the main-pane call stage. Every voice
/// control has room here (the old sidebar strip clipped at ~180px): mute,
/// deafen, camera, screen-share, soundboard, reactions, picture-in-picture,
/// text-chat toggle, and leave — plus a live connection-quality indicator.
const CallControlBar: Component<{
  chatOpen: boolean;
  onToggleChat: () => void;
  onPip?: () => void;
}> = (props) => {
  // Community calls gate video EGRESS on the backend's media-ready
  // state (handshake + roster + MEK + caps + config). The buttons stay
  // enabled — camera/screen start locally (preview) right away and the
  // sender attaches the moment the gate opens; the tooltip says so.
  const previewOnly = (): boolean =>
    voiceState.activeCallType === "community" && !(voiceState.mediaReady?.ready ?? false);

  const qualityLabel = (): string => {
    switch (voiceState.connectionQuality) {
      case "lost":
        return "Connection lost";
      case "recovering":
        return "Recovering";
      default:
        return voiceState.link?.qualityCategory ?? "Measuring connection";
    }
  };

  // Two halves, and the tooltip says which is which: the receive side
  // is what OUR buffer dropped, the link side is what the far end
  // measured about the stream we sent it.
  const qualityTooltip = (): string => {
    const rx =
      `rx drops 5s: ${voiceState.rxOverflowDrops + voiceState.rxLateDrops}, ` +
      `key drops 5s: ${voiceState.rxKeyDrops}, ` +
      `inbound drops total: ${voiceState.ingressDrops}`;
    const link = voiceState.link;
    if (link === null) {
      return `Connection: ${qualityLabel()} — ${rx} (no peer report yet)`;
    }
    const rtt = link.rttMs === null ? "—" : `${link.rttMs} ms`;
    const route =
      link.oneWayP50Ms === null || link.oneWayP95Ms === null
        ? "route —"
        : `route one-way ${link.oneWayP50Ms}/${link.oneWayP95Ms} ms (p50/p95)`;
    const m2e = link.mouthToEarMs === null ? "" : `, mouth-to-ear ~${link.mouthToEarMs} ms`;
    const conversation =
      link.mosCq === null || link.rFactor === null
        ? ""
        : `MOS ${link.mosCq.toFixed(1)} (R ${link.rFactor}), `;
    return (
      `Connection: ${qualityLabel()} — ` +
      `peer loss ${q8ToPercent(link.lossQ8)}%, ` +
      `discard ${q8ToPercent(link.discardQ8)}%, ` +
      `jitter ${link.jitterMs} ms, rtt ${rtt}, ${route}${m2e}, ` +
      conversation +
      `${Math.round(link.bitrateBps / 1000)} kbps — ${rx}`
    );
  };
  return (
    <div class="call-control-bar">
      <div class="call-control-quality" title={qualityTooltip()}>
        <span
          class="call-control-quality-dot"
          classList={{
            "call-control-quality-good": voiceState.connectionQuality === "good",
            "call-control-quality-fair":
              voiceState.connectionQuality === "fair" ||
              voiceState.connectionQuality === "recovering",
            "call-control-quality-poor":
              voiceState.connectionQuality === "poor" || voiceState.connectionQuality === "lost",
          }}
          aria-hidden="true"
        />
        <span class="call-control-quality-label">{qualityLabel()}</span>
        <Show when={voiceState.link?.explainAnonymityDelay}>
          <span class="call-control-anonymity-delay">Anonymity routing adds delay</span>
        </Show>
      </div>

      <div class="call-control-group">
        <button
          type="button"
          class={`voice-btn ${voiceState.isMuted ? "voice-btn-active" : ""}`}
          onClick={handleToggleMute}
          title={voiceState.isMuted ? "Unmute" : "Mute"}
          aria-label={voiceState.isMuted ? "Unmute microphone" : "Mute microphone"}
          aria-pressed={voiceState.isMuted}
        >
          <SkinGlyph name={voiceState.isMuted ? "mic.off" : "mic.on"} />
        </button>
        <button
          type="button"
          class={`voice-btn ${voiceState.isDeafened ? "voice-btn-active" : ""}`}
          onClick={handleToggleDeafen}
          title={voiceState.isDeafened ? "Undeafen" : "Deafen"}
          aria-label={voiceState.isDeafened ? "Undeafen output" : "Deafen output"}
          aria-pressed={voiceState.isDeafened}
        >
          <SkinGlyph name={voiceState.isDeafened ? "speaker.off" : "speaker.on"} />
        </button>
        <button
          type="button"
          class={`voice-btn ${voiceState.cameraOn ? "voice-btn-active" : ""}`}
          onClick={() => setVoiceState("cameraOn", !voiceState.cameraOn)}
          title={
            voiceState.cameraOn
              ? "Stop camera"
              : previewOnly()
                ? "Start camera (preview only until someone else connects)"
                : "Start camera"
          }
          aria-label={voiceState.cameraOn ? "Stop camera" : "Start camera"}
          aria-pressed={voiceState.cameraOn}
        >
          <SkinGlyph name={voiceState.cameraOn ? "video" : "video-off"} />
        </button>
        <button
          type="button"
          class={`voice-btn ${voiceState.screenShareOn ? "voice-btn-active" : ""}`}
          onClick={() => setVoiceState("screenShareOn", !voiceState.screenShareOn)}
          title={
            voiceState.screenShareOn
              ? "Stop screen share"
              : previewOnly()
                ? "Share screen (preview only until someone else connects)"
                : "Share screen"
          }
          aria-label={voiceState.screenShareOn ? "Stop screen share" : "Share screen"}
          aria-pressed={voiceState.screenShareOn}
        >
          <SkinGlyph name="screen-share" />
        </button>
      </div>

      <div class="call-control-group">
        <SoundboardPanel />
        <ReactionsTray />
        <Show when={props.onPip}>
          <button
            type="button"
            class="voice-btn"
            onClick={() => props.onPip?.()}
            title="Picture-in-picture"
            aria-label="Pop out video"
          >
            <SkinGlyph name="pip" />
          </button>
        </Show>
        <button
          type="button"
          class={`voice-btn ${props.chatOpen ? "voice-btn-active" : ""}`}
          onClick={() => props.onToggleChat()}
          title={props.chatOpen ? "Hide chat" : "Show chat"}
          aria-label={props.chatOpen ? "Hide channel chat" : "Show channel chat"}
          aria-pressed={props.chatOpen}
        >
          <SkinGlyph name="chat" />
        </button>
      </div>

      <div class="call-control-group">
        <button
          type="button"
          class="voice-btn voice-btn-disconnect"
          onClick={handleLeaveVoice}
          title="Disconnect"
          aria-label="Leave voice channel"
        >
          <SkinGlyph name="hangup" />
        </button>
      </div>
    </div>
  );
};

export default CallControlBar;
