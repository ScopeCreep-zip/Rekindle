// What the user has read, in a conversation of any kind. The Host keeps the
// position, counts what is unread and publishes it (`unreadChanged`).
import type { ConversationRef, UnreadChanged } from "../channels/chat_events";
import { hostInvoke } from "../invoke";
import type { MessageRef, Seen } from "./types";

export const readingCommands = {
  markRead: (conversation: ConversationRef, seen: Seen) =>
    hostInvoke<unknown>("mark_read", { conversation, seen }),
  /** Unread from the message `from` on. */
  markUnread: (conversation: ConversationRef, from: MessageRef) =>
    hostInvoke<unknown>("mark_unread", { conversation, from }),
  /** What is unread in every conversation that has something unread. */
  getUnreadCounts: () => hostInvoke<UnreadChanged[]>("get_unread_counts"),
};
