import { commands } from "../ipc/commands";
import { newestOf } from "../ipc/commands/dto_history";
import type { Message } from "../stores/chat.store";
import { chatState, setChatState } from "../stores/chat.store";
import { disappearingState } from "../stores/disappearing.store";
import { afterDraftReports, sendDraftReport } from "../utils/draft_reports";
import { insertByPlace, mergeRead } from "../utils/message_merge";
import { withOwnRow } from "../utils/own_rows";
import { transformDmMessage } from "../utils/transformers";
import { awaitsExpiry } from "./disappearing.actions";

/**
 * Send `body` to `to`. Nothing is drawn here: once the send commits, the
 * Host publishes our own row (`directMessageSent`, plan E6.11) to this
 * window and every other that shows the conversation, and a window opened
 * later replays it from the journal; the command's answer is that same row,
 * upserted alike. A failed send's row is the Host's stored one, read back so
 * its Retry names the stored message.
 */
export async function handleSendMessage(to: string, body: string): Promise<void> {
  const trimmed = body.trim();
  if (!trimmed) return;
  try {
    upsertOwnMessage(
      to,
      transformDmMessage(
        await afterDraftReports(`dm:${to}`, () => commands.sendMessage(to, trimmed))
      )
    );
  } catch {
    await handleLoadHistory(to, 50);
  }
}

/**
 * Our own committed 1:1 row into the conversation `to`, by its stored
 * message id (`serverMessageId`): the row holding it is replaced, else it
 * joins in time order. The Host's event and the send's answer both land
 * here, in either order, and leave one row.
 */
export function upsertOwnMessage(to: string, message: Message): void {
  const existing = chatState.conversations[to];
  if (!existing) {
    setChatState("conversations", to, {
      peerId: to,
      messages: [message],
      isTyping: false,
      lastRead: 0,
    });
    return;
  }
  setChatState("conversations", to, "messages", (msgs) => withOwnRow(msgs, message));
}

/// Whether a draft can be sent: it holds more than whitespace. The Send
/// button is disabled while this is false, and Enter sends nothing.
export function canSend(body: string): boolean {
  return body.trim().length > 0;
}

/// Report the 1:1 draft to `to` after each edit: whether it holds text.
/// The backend decides what the peer sees (the start, its refresh, the
/// idle stop; plan E2.3), so the window keeps no typing state. Typing is
/// best effort, so a failed report is dropped.
/** Our 1:1 composer changed: whether it holds text, in edit order and never
 *  swallowed (utils/draft_reports.ts). */
export function handleDraftChanged(to: string, body: string): void {
  void sendDraftReport(`dm:${to}`, () => commands.sendTyping(to, body.trim().length > 0));
}

export function handleIncomingMessage(peerId: string, message: Message): void {
  const existing = chatState.conversations[peerId];
  if (existing) {
    // The backend's message id names the row: a message already shown
    // (our own send, echoed back) is updated in place, not repeated.
    const idx = message.serverMessageId
      ? existing.messages.findIndex((m) => m.serverMessageId === message.serverMessageId)
      : -1;
    if (idx >= 0) {
      setChatState("conversations", peerId, "messages", idx, (m) => ({
        ...m,
        ...message,
        id: m.id,
      }));
      return;
    }
    setChatState("conversations", peerId, {
      ...existing,
      messages: insertByPlace(existing.messages, message),
    });
  } else {
    setChatState("conversations", peerId, {
      peerId,
      messages: [message],
      isTyping: false,
      lastRead: 0,
    });
  }
}

/// Render the peer's typing as the backend emitted it: the start, and the
/// stop on their stop, their message, or the backend's expiry (plan E2.3).
export function handleTypingIndicator(peerId: string, isTyping: boolean): void {
  const existing = chatState.conversations[peerId];
  if (existing) {
    setChatState("conversations", peerId, {
      ...existing,
      isTyping,
    });
  }
}

export async function handleLoadHistory(peerId: string, limit: number): Promise<void> {
  try {
    const page = newestOf(await commands.getMessageHistory(peerId, limit));
    const existing = chatState.conversations[peerId];
    // Rows that arrived live after the history was read stay (peer finding
    // F-echo): replacing the list lost our own sent row when the read began
    // before its commit and answered after the Host's event.
    setChatState("conversations", peerId, {
      peerId,
      messages: mergeRead(existing?.messages ?? [], page.messages.map(transformDmMessage)),
      isTyping: existing?.isTyping ?? false,
      lastRead: existing?.lastRead ?? 0,
    });
  } catch (e) {
    console.error("Failed to load history:", e);
  }
}

/// The Host has recorded what this window showed, and started the
/// disappearing timers of it (plan E7.1): their expiry is read from the
/// stored rows.
export function handleMessagesRead(peerId: string): void {
  const messages = chatState.conversations[peerId]?.messages ?? [];
  if (awaitsExpiry(messages, disappearingState.timers[peerId]))
    void handleLoadHistory(peerId, Math.max(50, messages.length));
}
