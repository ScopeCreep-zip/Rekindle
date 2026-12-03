import { type Component, createSignal, createTrackedEffect, For, Show } from "solid-js";
import type { Message } from "../../stores/chat.store";
import type { Thread } from "../../stores/community.store";
import { messageCount } from "../../utils/formatting";
import MessageBubble from "../chat/MessageBubble";
import LiveRegion from "../common/LiveRegion";
import SkinGlyph from "../common/SkinGlyph";

interface ThreadPanelProps {
  thread: Thread | null;
  communityId: string;
  messages: Message[];
  onClose: () => void;
  /** The Host's reason we may not reply in this thread's channel (SEND_IN_THREADS), or null. */
  replyDenied: string | null;
  onSend: (communityId: string, threadId: string, body: string) => void;
  onArchive: (communityId: string, threadId: string) => void;
  onUnarchive: (communityId: string, threadId: string) => void;
  onReply?: (message: Message) => void;
  onReaction?: (messageId: string, emoji: string) => void;
  onRemoveReaction?: (messageId: string, emoji: string) => void;
  onPin?: (messageId: string) => void;
  onCreatePoll?: (messageId: string) => void;
  onEdit?: (messageId: string, currentBody: string) => void;
  onDelete?: (messageId: string) => void;
  onVotePoll?: (pollId: string, selectedAnswers: number[]) => void;
  onClosePoll?: (pollId: string) => void;
  myPseudonymKey?: string | null;
  /** A pseudonym's display name (the window's member resolver). */
  nameOf: (pseudonymKey: string) => string;
}

const ThreadPanel: Component<ThreadPanelProps> = (props) => {
  const [body, setBody] = createSignal("");
  let containerRef: HTMLDivElement | undefined;

  createTrackedEffect(() => {
    props.messages.length;
    requestAnimationFrame(() => {
      if (containerRef) containerRef.scrollTop = containerRef.scrollHeight;
    });
  });

  function handleSend(): void {
    const text = body().trim();
    if (!text || !props.thread) return;
    props.onSend(props.communityId, props.thread.id, text);
    setBody("");
  }

  function handleKeyDown(e: KeyboardEvent): void {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      handleSend();
    }
  }

  function senderName(msg: Message): string {
    return msg.isOwn ? "You" : props.nameOf(msg.senderId);
  }

  return (
    <Show when={props.thread}>
      {(thread) => (
        <div class="thread-panel">
          <div class="thread-panel-header">
            <SkinGlyph name="thread" />
            <div class="thread-panel-title-group">
              <span class="thread-panel-title">{thread().name}</span>
              <div class="thread-panel-meta">
                Started by {props.nameOf(thread().creatorPseudonym)} ·{" "}
                {messageCount(thread().messageCount)}
                <Show when={thread().lastMessageAt > 0}>
                  {` · last active ${new Date(thread().lastMessageAt * 1000).toLocaleString()}`}
                </Show>
              </div>
            </div>
            <Show when={!thread().archived}>
              <button
                type="button"
                class="thread-panel-archive-btn"
                onClick={() => props.onArchive(props.communityId, thread().id)}
                title="Archive thread"
                aria-label="Archive thread"
              >
                <SkinGlyph name="archive" />
              </button>
            </Show>
            <button
              type="button"
              class="modal-close-btn"
              onClick={props.onClose}
              aria-label="Close thread"
            >
              <SkinGlyph name="close" />
            </button>
          </div>
          <Show when={thread().archived}>
            <div class="thread-panel-archived" role="status">
              <span>This thread is archived. A reply reopens it.</span>
              <button
                type="button"
                class="thread-panel-archive-btn"
                onClick={() => props.onUnarchive(props.communityId, thread().id)}
              >
                Unarchive
              </button>
            </div>
          </Show>
          <LiveRegion
            class="thread-panel-messages"
            ref={(el) => (containerRef = el)}
            label={`Thread: ${thread().name}`}
          >
            <For each={props.messages}>
              {(msg) => (
                <MessageBubble
                  communityId={props.communityId}
                  message={msg}
                  senderName={senderName(msg)}
                  myPseudonymKey={props.myPseudonymKey}
                  onReply={props.onReply}
                  onReaction={
                    props.onReaction
                      ? (emoji) => props.onReaction!(msg.serverMessageId!, emoji)
                      : undefined
                  }
                  onRemoveReaction={
                    props.onRemoveReaction
                      ? (emoji) => props.onRemoveReaction!(msg.serverMessageId!, emoji)
                      : undefined
                  }
                  onPin={props.onPin}
                  onCreatePoll={props.onCreatePoll}
                  onEdit={props.onEdit}
                  onDelete={props.onDelete}
                  onVotePoll={props.onVotePoll}
                  onClosePoll={props.onClosePoll}
                />
              )}
            </For>
          </LiveRegion>
          <div class="message-input-wrapper">
            <textarea
              class="message-input message-input-field"
              placeholder={
                thread().archived ? "Reply to reactivate thread..." : "Reply to thread..."
              }
              disabled={props.replyDenied !== null}
              title={props.replyDenied ?? undefined}
              aria-description={props.replyDenied ?? undefined}
              value={body()}
              onInput={(e) => setBody(e.currentTarget.value)}
              onKeyDown={handleKeyDown}
              rows={2}
            />
          </div>
        </div>
      )}
    </Show>
  );
};

export default ThreadPanel;
