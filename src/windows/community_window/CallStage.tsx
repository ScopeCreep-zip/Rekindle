import { type Component, For, Show } from "solid-js";
import { handleJoinVoice } from "../../actions/voice.actions";
import SkinGlyph from "../../components/common/SkinGlyph";
import CallControlBar from "../../components/voice/call_stage/CallControlBar";
import ParticipantTile from "../../components/voice/call_stage/ParticipantTile";
import { activePipeline } from "../../components/voice/call_stage/pipeline_store";
import { useCallStage } from "../../components/voice/call_stage/useCallStage";
import { communityControl } from "../../utils/denied";
import ChannelChat from "./ChannelChat";
import type { CommunityVm } from "./useCommunityWindow";

/// Main-pane conferencing surface for a community voice channel. When the
/// local member isn't connected it shows a Join hero; once connected it
/// becomes a participant gallery (with screen-share / click-to-spotlight)
/// over a centred control bar, plus an optional §10.8 text-in-voice chat
/// column. Reuses the live WebCodecs pipeline published by CallPipelineHost.
const CallStage: Component<{ vm: CommunityVm }> = (props) => {
  const vm = props.vm;
  const stage = useCallStage();
  const connected = (): boolean => vm.isConnectedToActiveStage();

  return (
    <div class="call-stage">
      <Show
        when={connected()}
        fallback={
          <div class="call-stage-hero">
            <SkinGlyph name="phone" class="call-stage-hero-icon" />
            <div class="call-stage-hero-title">{vm.activeChannel()?.name}</div>
            <div class="call-stage-hero-subtitle">
              Voice channel — join to talk, turn on your camera, or share your screen.
            </div>
            <button
              type="button"
              class="call-stage-join-btn"
              {...communityControl(
                vm.withdrawalDenied("joinVoice"),
                "Join Voice",
                vm.joinWithdrawn()
              )}
              onClick={() => void handleJoinVoice(vm.selectedChannelId(), vm.selectedCommunityId())}
            >
              <SkinGlyph name="phone" /> Join Voice
            </button>
          </div>
        }
      >
        <div class="call-stage-body" classList={{ "call-stage-body-with-chat": vm.showCallChat() }}>
          <div class="call-stage-stage">
            <Show
              when={stage.spotlight()}
              fallback={
                <div class="call-stage-gallery">
                  <For each={stage.tiles()}>
                    {(tile) => (
                      <ParticipantTile
                        tile={tile}
                        onSpotlight={() => stage.toggleSpotlight(tile.key)}
                      />
                    )}
                  </For>
                </div>
              }
            >
              <div class="call-stage-spotlight-wrap">
                <ParticipantTile
                  tile={stage.spotlight()!}
                  spotlighted
                  onSpotlight={() => stage.toggleSpotlight(stage.spotlight()!.key)}
                />
                <Show when={stage.filmstrip().length > 0}>
                  <div class="call-stage-filmstrip">
                    <For each={stage.filmstrip()}>
                      {(tile) => (
                        <ParticipantTile
                          tile={tile}
                          onSpotlight={() => stage.toggleSpotlight(tile.key)}
                        />
                      )}
                    </For>
                  </div>
                </Show>
              </div>
            </Show>
            <CallControlBar
              chatOpen={vm.showCallChat()}
              onToggleChat={() => vm.setShowCallChat(!vm.showCallChat())}
              onPip={() => void activePipeline()?.togglePictureInPicture()}
            />
          </div>

          <Show when={vm.showCallChat()}>
            <div class="call-stage-chat">
              <ChannelChat vm={vm} />
            </div>
          </Show>
        </div>
      </Show>
    </div>
  );
};

export default CallStage;
