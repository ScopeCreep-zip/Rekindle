import { type Component, Match, Show, Switch } from "solid-js";
import {
  handleAddReaction,
  handleClosePoll,
  handleDeleteChannelMessage,
  handlePinMessage,
  handleRemoveReaction,
  handleSendThreadMessage,
  handleUnarchiveThread,
  handleUnpinMessage,
  handleVotePoll,
} from "../../actions/community.actions";
import MemberList from "../../components/community/MemberList";
import PinnedMessagesPanel from "../../components/community/PinnedMessagesPanel";
import ThreadListPanel from "../../components/community/ThreadListPanel";
import ThreadPanel from "../../components/community/ThreadPanel";
import { communityState } from "../../stores/community.store";
import { channelDeniedFor } from "../../utils/denied";
import { postingDisabledReason } from "./postingDisabledReason";
import type { CommunityVm } from "./useCommunityWindow";

/// Phase 3 unified right rail: members, pinned messages, thread list, or
/// the open thread, switched on `vm.rightPanel()`.
const CommunityRightPanel: Component<{ vm: CommunityVm }> = (props) => {
  const vm = props.vm;
  const threadChannelDenied = (): string | null | undefined => {
    const community = vm.activeCommunity();
    const channel = community?.channels.find((c) => c.id === vm.activeThread()?.channelId);
    if (!channel || channel.type === "forum") return undefined;
    return postingDisabledReason(community, channel) ?? null;
  };
  return (
    <Show when={vm.activeCommunity()}>
      <div class="right-panel">
        <Switch>
          <Match when={vm.rightPanel() === "members"}>
            <Show when={vm.activeCommunity()}>
              {(community) => (
                <MemberList
                  members={community().members}
                  state={community().membersState}
                  communityId={vm.selectedCommunityId()}
                  roles={community().roles}
                  onOpenRoles={vm.openMemberRoles}
                  myPseudonymKey={community().myPseudonymKey}
                />
              )}
            </Show>
          </Match>
          <Match when={vm.rightPanel() === "pins"}>
            <PinnedMessagesPanel
              pins={vm.pins()}
              messages={vm.channelMessages()}
              onClose={() => vm.setRightPanel("members")}
              onUnpin={(messageId) => {
                handleUnpinMessage(vm.selectedCommunityId(), vm.selectedChannelId(), messageId);
                vm.setPins((prev) => prev.filter((p) => p.messageId !== messageId));
              }}
              onJumpToMessage={vm.handleJumpToMessage}
            />
          </Match>
          <Match when={vm.rightPanel() === "threadList"}>
            <ThreadListPanel
              threads={communityState.channelThreads[vm.selectedChannelId()] ?? []}
              onSelectThread={(threadId) => {
                const threads = communityState.channelThreads[vm.selectedChannelId()] ?? [];
                const thread = threads.find((t) => t.id === threadId);
                if (thread) vm.handleOpenThread(thread);
              }}
              onClose={() => vm.setRightPanel("members")}
            />
          </Match>
          <Match when={vm.rightPanel() === "thread"}>
            <ThreadPanel
              thread={vm.activeThread()}
              communityId={vm.selectedCommunityId()}
              messages={vm.threadMessages()}
              onClose={vm.handleCloseThread}
              replyDenied={channelDeniedFor(
                vm.activeCommunity(),
                vm.activeThread()?.channelId,
                "sendInThreads"
              )}
              channelDenied={threadChannelDenied()}
              onSend={handleSendThreadMessage}
              onArchive={vm.handleArchiveActiveThread}
              onUnarchive={handleUnarchiveThread}
              onReply={vm.handleReply}
              onReaction={(messageId, emoji) =>
                handleAddReaction(
                  vm.selectedCommunityId(),
                  vm.selectedChannelId(),
                  messageId,
                  emoji
                )
              }
              onRemoveReaction={(messageId, emoji) =>
                handleRemoveReaction(
                  vm.selectedCommunityId(),
                  vm.selectedChannelId(),
                  messageId,
                  emoji
                )
              }
              onPin={(messageId) => {
                const msg = vm.channelMessages().find((m) => m.serverMessageId === messageId);
                if (msg?.pinned) {
                  handleUnpinMessage(vm.selectedCommunityId(), vm.selectedChannelId(), messageId);
                } else {
                  handlePinMessage(vm.selectedCommunityId(), vm.selectedChannelId(), messageId);
                }
              }}
              onCreatePoll={(messageId) => vm.setCreatePollTarget(messageId)}
              onEdit={(messageId, currentBody) => vm.setEditState({ messageId, body: currentBody })}
              onDelete={(messageId) =>
                void handleDeleteChannelMessage(vm.selectedChannelId(), messageId)
              }
              onVotePoll={(pollId, selectedAnswers) =>
                handleVotePoll(
                  vm.selectedCommunityId(),
                  vm.selectedChannelId(),
                  pollId,
                  selectedAnswers
                )
              }
              onClosePoll={(pollId) =>
                handleClosePoll(vm.selectedCommunityId(), vm.selectedChannelId(), pollId)
              }
              myPseudonymKey={vm.activeCommunity()?.myPseudonymKey}
              memberNames={vm.memberNames()}
              nameOf={vm.memberName}
            />
          </Match>
        </Switch>
      </div>
    </Show>
  );
};

export default CommunityRightPanel;
