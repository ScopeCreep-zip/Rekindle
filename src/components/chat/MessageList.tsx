import { type Component, createEffect, createMemo, For, onCleanup, onMount, Show } from "solid-js";
import type { Message } from "../../stores/chat.store";
import {
  bulkSelection,
  clearBulkSelection,
  startBulkSelection,
  toggleBulkSelected,
} from "../../stores/chat.store";
import type { Thread } from "../../stores/community.store";
import { timerNoticeText } from "../../utils/disappearing";
import LiveRegion from "../common/LiveRegion";
import ChatAnnouncer from "./ChatAnnouncer";
import MessageBubble from "./MessageBubble";

interface MessageListProps {
  communityId?: string;
  /** Channel id when this list is rendering a community channel — required for bulk-delete UI. */
  channelId?: string;
  messages: Message[];
  ownName: string;
  peerName: string;
  /** Map of pseudonym key → display name for community channels. Overrides peerName when present. */
  memberNames?: Record<string, string>;
  myPseudonymKey?: string | null;
  threads?: Thread[];
  onRetry?: (messageId: number) => void;
  onDiscard?: (messageId: number) => void;
  onReply?: (message: Message) => void;
  onReaction?: (messageId: string, emoji: string) => void;
  onRemoveReaction?: (messageId: string, emoji: string) => void;
  onPin?: (messageId: string) => void;
  onCreateThread?: (messageId: string) => void;
  onCreatePoll?: (messageId: string) => void;
  onOpenThread?: (thread: Thread) => void;
  onEdit?: (messageId: string, currentBody: string) => void;
  onDelete?: (messageId: string) => void;
  onAdminDelete?: (messageId: string) => void;
  onVotePoll?: (pollId: string, selectedAnswers: number[]) => void;
  onClosePoll?: (pollId: string) => void;
  onForward?: (messageId: string) => void;
  onLoadOlder?: () => void;
  isLoadingOlder?: boolean;
  /** The bulk-delete entry, in a community channel: null when we may moderate
   *  messages here, else the Host's reason (drawn disabled with it, never
   *  hidden). Absent where there is no such entry (a DM). */
  bulkDeleteDenied?: string | null;
  /** A moderator's remove on another member's post: null when we may, else the
   *  Host's reason (drawn disabled with it). Only with `onAdminDelete`. */
  adminDeleteDenied?: string | null;
  /** Invoked with the selected ids when the moderator confirms bulk delete. */
  onBulkDelete?: (messageIds: string[]) => void;
  /**
   * The chat window (1:1 and group) passes whether its stored history has
   * loaded: new messages are then announced by `ChatAnnouncer` and the
   * list itself stays silent, so history is never read out. Left out
   * (community channels), the list is its own polite log as before.
   */
  historyReady?: boolean;
}

const MessageList: Component<MessageListProps> = (props) => {
  let containerRef: HTMLDivElement | undefined;
  let sentinelRef: HTMLDivElement | undefined;
  let observer: IntersectionObserver | undefined;

  const selectionForChannel = createMemo(() => {
    const sel = bulkSelection();
    if (!sel) return null;
    if (props.channelId && sel.channelId === props.channelId) return sel;
    return null;
  });
  const selectionDenied = createMemo(
    () =>
      props.bulkDeleteDenied ??
      (props.messages.some((message) => message.serverMessageId) ? null : "No messages to select")
  );
  const selectionActive = createMemo(() => selectionForChannel() !== null);
  const selectedCount = createMemo(() => selectionForChannel()?.selectedIds.size ?? 0);

  function scrollToBottom(): void {
    requestAnimationFrame(() => {
      if (containerRef) {
        containerRef.scrollTop = containerRef.scrollHeight;
      }
    });
  }

  onMount(() => {
    scrollToBottom();

    // IntersectionObserver for infinite scroll (loads older messages when sentinel is visible)
    if (sentinelRef && containerRef) {
      observer = new IntersectionObserver(
        (entries) => {
          if (entries[0].isIntersecting && props.onLoadOlder && !props.isLoadingOlder) {
            props.onLoadOlder();
          }
        },
        { root: containerRef, threshold: 0.1 }
      );
      observer.observe(sentinelRef);
    }
  });

  onCleanup(() => {
    observer?.disconnect();
  });

  createEffect(() => {
    // Re-scroll when messages change
    props.messages.length;
    scrollToBottom();
  });

  // O(1) lookup map for reply-to resolution instead of O(n) per message
  const messageMap = createMemo(() => {
    const map = new Map<string, Message>();
    for (const m of props.messages) {
      if (m.serverMessageId) map.set(m.serverMessageId, m);
    }
    return map;
  });

  // O(1) lookup: starterMessageId → Thread
  const threadByStarterMessage = createMemo(() => {
    const map = new Map<string, Thread>();
    for (const t of props.threads ?? []) {
      map.set(t.starterMessageId, t);
    }
    return map;
  });

  function senderNameOf(msg: Message): string {
    return msg.isOwn ? props.ownName : (props.memberNames?.[msg.senderId] ?? props.peerName);
  }

  function handleEnterSelection(): void {
    if (!props.channelId || selectionDenied() !== null) return;
    startBulkSelection(props.channelId);
  }

  function handleConfirmBulkDelete(): void {
    const sel = selectionForChannel();
    if (!sel) return;
    props.onBulkDelete?.([...sel.selectedIds]);
  }

  return (
    <>
      <LiveRegion
        class="chat-message-area"
        announces={props.historyReady === undefined}
        ref={(el) => (containerRef = el)}
        label={props.channelId ? "Channel messages" : "Direct message conversation"}
      >
        {/* Sentinel for infinite scroll — triggers onLoadOlder when visible */}
        <div ref={sentinelRef} class="messages-scroll-sentinel">
          <Show when={props.isLoadingOlder}>
            <div class="messages-loading-spinner">Loading older messages...</div>
          </Show>
        </div>
        <Show when={selectionActive()}>
          <div class="message-list-selection-toolbar">
            <span class="message-list-selection-count">{selectedCount()} selected</span>
            <button
              type="button"
              class="message-list-selection-btn message-list-selection-btn-danger"
              disabled={selectedCount() === 0}
              onClick={handleConfirmBulkDelete}
            >
              Delete
            </button>
            <button
              type="button"
              class="message-list-selection-btn"
              onClick={() => clearBulkSelection()}
            >
              Cancel
            </button>
          </div>
        </Show>
        <Show when={!selectionActive() && props.bulkDeleteDenied !== undefined && props.channelId}>
          <div class="message-list-mod-toolbar">
            <button
              type="button"
              class="message-list-mod-btn"
              onClick={handleEnterSelection}
              disabled={selectionDenied() !== null}
              aria-disabled={selectionDenied() !== null}
              title={selectionDenied() ?? "Enter bulk-delete selection mode"}
              aria-description={selectionDenied() ?? undefined}
            >
              Select messages…
            </button>
          </div>
        </Show>
        <Show when={props.channelId && props.messages.length === 0 && !props.isLoadingOlder}>
          <p class="chat-message-body">No messages yet</p>
        </Show>
        <For each={props.messages}>
          {(msg) => {
            // A DM history-gap row (plan E2.5, D23) is a gap line, not a bubble.
            if (msg.historyGapThrough !== undefined) {
              return (
                <div class="dm-history-gap" role="note">
                  Some earlier messages could not be delivered
                </div>
              );
            }
            // A disappearing-timer change (plan E7.1) is a notice line.
            if (msg.timerNotice !== undefined) {
              return (
                <div class="dm-timer-notice" role="note">
                  {timerNoticeText(senderNameOf(msg), msg.isOwn, msg.timerNotice.seconds)}
                </div>
              );
            }
            const thread = () =>
              msg.serverMessageId ? threadByStarterMessage().get(msg.serverMessageId) : undefined;
            const isSelectable = () => selectionActive() && Boolean(msg.serverMessageId);
            const isSelected = () => {
              const sel = selectionForChannel();
              return Boolean(
                sel && msg.serverMessageId && sel.selectedIds.has(msg.serverMessageId)
              );
            };
            return (
              <MessageBubble
                communityId={props.communityId}
                channelId={props.channelId}
                message={msg}
                senderName={senderNameOf(msg)}
                myPseudonymKey={props.myPseudonymKey}
                replyToMessage={msg.replyToId ? (messageMap().get(msg.replyToId) ?? null) : null}
                replyToSender={
                  msg.replyToId && messageMap().get(msg.replyToId)
                    ? senderNameOf(messageMap().get(msg.replyToId)!)
                    : undefined
                }
                replyUnavailable={Boolean(msg.replyToId) && !messageMap().get(msg.replyToId!)}
                threadInfo={
                  thread()
                    ? {
                        name: thread()!.name,
                        messageCount: thread()!.messageCount,
                        threadId: thread()!.id,
                        archived: thread()!.archived,
                      }
                    : undefined
                }
                onRetry={props.onRetry}
                onDiscard={props.onDiscard}
                onReply={selectionActive() ? undefined : props.onReply}
                onReaction={
                  !selectionActive() && msg.serverMessageId
                    ? (emoji) => props.onReaction?.(msg.serverMessageId!, emoji)
                    : undefined
                }
                onRemoveReaction={
                  !selectionActive() && msg.serverMessageId
                    ? (emoji) => props.onRemoveReaction?.(msg.serverMessageId!, emoji)
                    : undefined
                }
                onPin={selectionActive() ? undefined : props.onPin}
                onCreateThread={!selectionActive() && !thread() ? props.onCreateThread : undefined}
                onCreatePoll={!selectionActive() && !thread() ? props.onCreatePoll : undefined}
                onOpenThread={
                  !selectionActive() && thread() ? () => props.onOpenThread?.(thread()!) : undefined
                }
                onEdit={selectionActive() ? undefined : props.onEdit}
                onDelete={selectionActive() ? undefined : props.onDelete}
                onAdminDelete={selectionActive() ? undefined : props.onAdminDelete}
                adminDeleteDenied={props.adminDeleteDenied ?? null}
                onVotePoll={selectionActive() ? undefined : props.onVotePoll}
                onClosePoll={selectionActive() ? undefined : props.onClosePoll}
                onForward={selectionActive() ? undefined : props.onForward}
                selectable={isSelectable()}
                selected={isSelected()}
                onToggleSelect={
                  isSelectable() && msg.serverMessageId
                    ? () => toggleBulkSelected(msg.serverMessageId!)
                    : undefined
                }
              />
            );
          }}
        </For>
      </LiveRegion>
      <Show when={props.historyReady !== undefined}>
        <ChatAnnouncer
          messages={props.messages}
          historyReady={props.historyReady === true}
          senderName={senderNameOf}
        />
      </Show>
    </>
  );
};

export default MessageList;
