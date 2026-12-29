// What the user has read, in a conversation of any kind. The Host keeps the
// position, counts what is unread and publishes it (`unreadChanged`).
import type { ConversationRef, UnreadChanged } from "../channels/chat_events";
import { hostInvoke } from "../invoke";

/** A message by its author's own id for it (`read_position::MessageRef`):
 *  two authors can use the same id. */
export interface MessageRef {
  author: string;
  messageId: string;
}

/** What the reader saw (`read_position::Seen`). `everything` is the user's own
 *  choice to mark a whole conversation, never what a window infers. */
export type Seen = { messages: MessageRef[] } | "everything";

export const readingCommands = {
  markRead: (conversation: ConversationRef, seen: Seen) =>
    hostInvoke<unknown>("mark_read", { conversation, seen }),
  /** Unread from the message `from` on. */
  markUnread: (conversation: ConversationRef, from: MessageRef) =>
    hostInvoke<unknown>("mark_unread", { conversation, from }),
  /** What is unread in every conversation that has something unread. */
  getUnreadCounts: () => hostInvoke<UnreadChanged[]>("get_unread_counts"),
};
