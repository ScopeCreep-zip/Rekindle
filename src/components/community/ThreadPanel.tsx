import { type Component, createSignal, Show } from "solid-js";
import type { Message } from "../../stores/chat.store";
import type { Thread } from "../../stores/community.store";
import { messageCount } from "../../utils/formatting";
import MessageList from "../chat/MessageList";
import SkinGlyph from "../common/SkinGlyph";

interface ThreadPanelProps {
  thread: Thread | null;
  communityId: string;
  messages: Message[];
  onClose: () => void;
  /** The Host's reason we may not reply in this thread's channel (SEND_IN_THREADS), or null. */
  replyDenied: string | null;
  /** Why we may not post in this thread's channel, or null; `undefined` where
   *  a reply cannot be shown in the channel (a forum has no messages of its own). */
  channelDenied: string | null | undefined;
  /** Whether the Host took the reply. */
  onSend: (
    communityId: string,
    threadId: string,
    body: string,
    alsoToChannel: boolean
  ) => Promise<boolean>;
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
  /** Members' display names by pseudonym, as the channel's list takes them. */
  memberNames: Record<string, string>;
  /** A pseudonym's display name (the window's member resolver). */
  nameOf: (pseudonymKey: string) => string;
}

const ThreadPanel: Component<ThreadPanelProps> = (props) => {
  const [body, setBody] = createSignal("");
  const [alsoToChannel, setAlsoToChannel] = createSignal(false);
  const [sending, setSending] = createSignal(false);

  /** The text leaves the composer only when the Host took it. What was typed
   *  while it was asked stays. */
  async function handleSend(): Promise<void> {
    const typed = body();
    if (!typed.trim() || !props.thread || sending()) return;
    setSending(true);
    const copy = alsoToChannel() && props.channelDenied === null;
    const taken = await props.onSend(props.communityId, props.thread.id, typed.trim(), copy);
    setSending(false);
    if (!taken) return;
    setAlsoToChannel(false);
    setBody((now) => (now.startsWith(typed) ? now.slice(typed.length) : now));
  }

  function handleKeyDown(e: KeyboardEvent): void {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      void handleSend();
    }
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
          <MessageList
            class="thread-panel-messages"
            label={`Thread: ${thread().name}`}
            conversation={{ thread: { community: props.communityId, thread: thread().id } }}
            communityId={props.communityId}
            messages={props.messages}
            ownName="You"
            peerName="Member"
            memberNames={props.memberNames}
            myPseudonymKey={props.myPseudonymKey}
            onReply={props.onReply}
            onReaction={props.onReaction}
            onRemoveReaction={props.onRemoveReaction}
            onPin={props.onPin}
            onCreatePoll={props.onCreatePoll}
            onEdit={props.onEdit}
            onDelete={props.onDelete}
            onVotePoll={props.onVotePoll}
            onClosePoll={props.onClosePoll}
          />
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
          <Show when={props.channelDenied !== undefined}>
            <label class="thread-panel-also" title={props.channelDenied ?? undefined}>
              <input
                type="checkbox"
                checked={alsoToChannel() && props.channelDenied === null}
                disabled={props.replyDenied !== null || props.channelDenied !== null}
                aria-description={props.channelDenied ?? undefined}
                onChange={(e) => setAlsoToChannel(e.currentTarget.checked)}
              />
              Also send to channel
            </label>
          </Show>
        </div>
      )}
    </Show>
  );
};

export default ThreadPanel;
