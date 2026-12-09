import { type Component, Show } from "solid-js";
import {
  handleAddGameServer,
  handleCreateForumPost,
  handleRemoveGameServer,
  handleSetChannelTopic,
} from "../../actions/community.actions";
import {
  handleJoinVoice,
  handleLeaveVoice,
  handleRequestToSpeak,
  handleRespondToSpeakRequest,
} from "../../actions/voice.actions";
import SkinGlyph from "../../components/common/SkinGlyph";
import CommunityDeviceStatus from "../../components/community/CommunityDeviceStatus";
import EventsPanel from "../../components/community/EventsPanel";
import ForumChannelView from "../../components/community/ForumChannelView";
import GameServerList from "../../components/community/GameServerList";
import GovernancePublicationStatus from "../../components/community/GovernancePublicationStatus";
import StagePanel from "../../components/community/StagePanel";
import WelcomeScreen from "../../components/community/WelcomeScreen";
import { communityState } from "../../stores/community.store";
import { communityControl } from "../../utils/denied";
import { focusAs, keyboardLast } from "../../utils/focus_visible";
import CallStage from "./CallStage";
import ChannelChat from "./ChannelChat";
import type { CommunityVm } from "./useCommunityWindow";

/// Center column: game-server list, events panel, welcome screen, or the
/// active channel (header + topic editing + message list / stage / forum +
/// composer). Reactive driven entirely off the `vm` view model.
const CommunityMainPane: Component<{ vm: CommunityVm }> = (props) => {
  const vm = props.vm;
  const unavailable = vm.joinWithdrawn;
  // The inline topic editor. Opening it replaces the focused topic button, so
  // focus moves into its input rather than falling to the body (WCAG 2.4.3;
  // WAI-ARIA APG "Developing a Keyboard Interface", focus is never lost when
  // the focused element goes). Enter saves and Escape cancels, each returning
  // focus to the topic button that opened it (the APG's Escape-closes,
  // focus-returns rule); leaving by pointer saves and leaves focus where the
  // user put it. One close per open: removing the focused input may blur it.
  let topicButton: HTMLButtonElement | undefined;
  let topicClosed = false;
  const closeTopic = (save: boolean, refocus: boolean): void => {
    if (topicClosed) return;
    topicClosed = true;
    if (save && vm.denied("setTopic") === null)
      handleSetChannelTopic(vm.selectedCommunityId(), vm.selectedChannelId(), vm.topicDraft());
    vm.setEditingTopic(false);
    if (refocus) queueMicrotask(() => topicButton && focusAs(topicButton, keyboardLast()));
  };
  return (
    <div class="community-main" id="main-content" tabindex="-1">
      <Show when={vm.activeCommunity()}>
        {(community) => <GovernancePublicationStatus communityId={community().id} />}
      </Show>
      <Show when={vm.activeCommunity()?.deviceReEnrol?.notice}>
        {(notice) => (
          <CommunityDeviceStatus communityId={vm.selectedCommunityId()} notice={notice()} />
        )}
      </Show>
      <Show when={vm.showServers() && vm.activeCommunity()}>
        <GameServerList
          servers={vm.gameServers()}
          communityId={vm.selectedCommunityId()}
          manageDenied={vm.denied("manageServers")}
          onRemove={handleRemoveGameServer}
          onAdd={handleAddGameServer}
        />
      </Show>
      <Show when={!vm.showServers()}>
        <Show
          when={vm.showEvents() && vm.activeCommunity()}
          fallback={
            <Show
              when={vm.shouldShowWelcome() && vm.activeCommunity()?.welcomeScreen}
              fallback={
                <Show
                  when={vm.activeChannel()}
                  fallback={
                    <div class="empty-placeholder">
                      <div class="empty-placeholder-title">Select a channel</div>
                      <div class="empty-placeholder-subtitle">
                        Choose a community and channel to start chatting
                      </div>
                    </div>
                  }
                >
                  <div class="community-channel-header">
                    <SkinGlyph
                      name={vm.channelHeaderIcon()}
                      class="community-channel-header-icon"
                    />
                    <span class="community-channel-header-name">{vm.activeChannel()!.name}</span>
                    {/* Never-hide: the topic (or "Set topic…") is always drawn; one we
                  may not edit says why, in the Host's words. */}
                    <Show when={true}>
                      <Show
                        when={vm.editingTopic() && vm.denied("setTopic") === null}
                        fallback={
                          <button
                            ref={(el) => {
                              topicButton = el;
                            }}
                            type="button"
                            class={`channel-topic ${vm.denied("setTopic") === null ? "channel-topic-editable" : "channel-topic-denied"}`}
                            {...communityControl(vm.denied("setTopic"), undefined, unavailable())}
                            onClick={() => {
                              if (vm.denied("setTopic") === null) {
                                vm.setTopicDraft(vm.activeChannel()?.topic ?? "");
                                topicClosed = false;
                                vm.setEditingTopic(true);
                              }
                            }}
                          >
                            {vm.activeChannel()?.topic || "Set topic..."}
                          </button>
                        }
                      >
                        <input
                          ref={(el) => queueMicrotask(() => el.focus())}
                          class="form-input channel-topic-header-input"
                          type="text"
                          aria-label="Channel topic"
                          value={vm.topicDraft()}
                          onInput={(e) => vm.setTopicDraft(e.currentTarget.value)}
                          onKeyDown={(e) => {
                            if (e.key === "Enter") {
                              e.preventDefault();
                              closeTopic(true, true);
                            }
                            if (e.key === "Escape") {
                              e.preventDefault();
                              e.stopPropagation();
                              closeTopic(false, true);
                            }
                          }}
                          onBlur={() => closeTopic(true, false)}
                          placeholder="Channel topic..."
                        />
                      </Show>
                    </Show>
                    <Show
                      when={
                        vm.activeCommunity()?.description &&
                        !vm.activeChannel()?.topic &&
                        !vm.editingTopic()
                      }
                    >
                      <span class="community-description-hint">
                        {vm.activeCommunity()!.description}
                      </span>
                    </Show>
                    <span class="header-btn-group">
                      <button
                        type="button"
                        class={`action-bar-btn header-add-btn ${vm.rightPanel() === "pins" ? "header-btn-active" : ""}`}
                        onClick={vm.handleTogglePins}
                        aria-label="Pinned Messages"
                        {...communityControl(
                          vm.withdrawalDenied("viewPins"),
                          "Pinned Messages",
                          unavailable()
                        )}
                      >
                        <SkinGlyph name="pin" />
                        <Show when={vm.pins().length > 0}>
                          <span class="channel-header-badge">{vm.pins().length}</span>
                        </Show>
                      </button>
                      <button
                        type="button"
                        class={`action-bar-btn header-add-btn ${vm.rightPanel() === "threadList" || vm.rightPanel() === "thread" ? "header-btn-active" : ""}`}
                        onClick={vm.handleToggleThreadList}
                        aria-label="Threads"
                        {...communityControl(
                          vm.withdrawalDenied("viewThreads"),
                          "Threads",
                          unavailable()
                        )}
                      >
                        <SkinGlyph name="thread" />
                        <Show when={!unavailable() && vm.activeThreadCount() > 0}>
                          <span class="channel-header-badge">{vm.activeThreadCount()}</span>
                        </Show>
                      </button>
                      <button
                        type="button"
                        class={`action-bar-btn header-add-btn ${vm.rightPanel() === "members" ? "header-btn-active" : ""}`}
                        onClick={vm.handleToggleMembers}
                        title="Members"
                        aria-label={
                          vm.rightPanel() === "members"
                            ? "Hide members panel"
                            : "Show members panel"
                        }
                        aria-pressed={vm.rightPanel() === "members"}
                      >
                        <SkinGlyph name="room" />
                      </button>
                    </span>
                  </div>
                  <Show
                    when={vm.isForumChannel()}
                    fallback={
                      <Show
                        when={vm.isStageChannel()}
                        fallback={
                          <Show when={vm.isVoiceChannel()} fallback={<ChannelChat vm={vm} />}>
                            <CallStage vm={vm} />
                          </Show>
                        }
                      >
                        <StagePanel
                          channel={vm.activeChannel()!}
                          voiceChannel={vm.activeVoiceChannelState()}
                          members={vm.activeCommunity()!.members}
                          myPseudonymKey={vm.activeCommunity()?.myPseudonymKey ?? null}
                          isConnectedToChannel={vm.isConnectedToActiveStage()}
                          canModerate={vm.canManageMessages()}
                          joinDenied={vm.withdrawalDenied("joinVoice")}
                          withdrawal={unavailable()}
                          requestToSpeakDenied={vm.requestToSpeakDenied()}
                          onJoinStage={() =>
                            void handleJoinVoice(vm.selectedChannelId(), vm.selectedCommunityId())
                          }
                          onLeaveStage={() => void handleLeaveVoice()}
                          onRequestToSpeak={() =>
                            void handleRequestToSpeak(
                              vm.selectedCommunityId(),
                              vm.selectedChannelId()
                            )
                          }
                          onApproveRequest={(requesterPseudonym) =>
                            void handleRespondToSpeakRequest(
                              vm.selectedCommunityId(),
                              vm.selectedChannelId(),
                              requesterPseudonym,
                              true
                            )
                          }
                          onDenyRequest={(requesterPseudonym) =>
                            void handleRespondToSpeakRequest(
                              vm.selectedCommunityId(),
                              vm.selectedChannelId(),
                              requesterPseudonym,
                              false
                            )
                          }
                        />
                      </Show>
                    }
                  >
                    <ForumChannelView
                      channel={vm.activeChannel()!}
                      denied={
                        vm.activeCommunity()?.withdrawn?.controls.channel ??
                        vm.activeChannel()?.denied
                      }
                      threads={
                        unavailable()
                          ? []
                          : (communityState.channelThreads[vm.selectedChannelId()] ?? [])
                      }
                      onOpenThread={vm.handleOpenThread}
                      nameOf={vm.memberName}
                      onCreatePost={async (name, body, forumTag) => {
                        const threadId = await handleCreateForumPost(
                          vm.selectedCommunityId(),
                          vm.selectedChannelId(),
                          name,
                          body,
                          forumTag
                        );
                        if (!threadId) return false;
                        const thread = (
                          communityState.channelThreads[vm.selectedChannelId()] ?? []
                        ).find((item) => item.id === threadId);
                        if (thread) vm.handleOpenThread(thread);
                        return true;
                      }}
                    />
                  </Show>
                </Show>
              }
            >
              <WelcomeScreen
                screen={vm.activeCommunity()!.welcomeScreen!}
                communityName={vm.activeCommunity()!.name}
                onChannelClick={(channelId) => {
                  vm.handleSelectChannel(channelId);
                  vm.setShowWelcomeForCommunity(null);
                }}
              />
            </Show>
          }
        >
          <EventsPanel
            communityId={vm.selectedCommunityId()}
            myPseudonymKey={vm.activeCommunity()?.myPseudonymKey ?? null}
            onCreateEvent={() => vm.setShowCreateEvent(true)}
            onEditEvent={(event) => {
              vm.setEditingEvent(event);
              vm.setShowCreateEvent(true);
            }}
          />
        </Show>
      </Show>
    </div>
  );
};

export default CommunityMainPane;
