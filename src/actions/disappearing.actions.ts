import type { DisappearingTimerChanged } from "../ipc/channels/chat_events";
import { conversationId } from "../ipc/channels/chat_events";
import { commands } from "../ipc/commands";
import { isCancelled } from "../ipc/commands/dto";
import type { DisappearingTimerView } from "../ipc/commands/dto_dm";
import type { Message } from "../stores/chat.store";
import { disappearingState, setDisappearingState } from "../stores/disappearing.store";
import { getRecordEntry, setRecordEntry } from "../stores/record-entry";
import { errorMessage } from "../utils/error";

// Disappearing messages (plan E7.1). The Host holds the timer, its presets,
// each message's expiry and the deletion; the window reads the timer, asks
// the Host to change it (reviewed: `SetDisappearingTimer`), and renders the
// events.

/** Read the timer of `conversation` (a friend's key or a group's id). */
export async function handleLoadDisappearingTimer(conversation: string): Promise<void> {
  try {
    const view = await commands.disappearingGet(conversation);
    setDisappearingState((draft) => {
      setRecordEntry(draft.timers, conversation, view);
    });
  } catch (e) {
    console.error("disappearing_get failed", e);
  }
}

/** Ask the Host to set the timer; the control follows the
 *  `disappearingTimerChanged` the Host then publishes. `null` on success
 *  (or a cancelled review), else the Host's error. */
export async function handleSetDisappearingTimer(
  conversation: string,
  seconds: number
): Promise<string | null> {
  try {
    await commands.disappearingSet(conversation, seconds);
    return null;
  } catch (e) {
    return isCancelled(e) ? null : errorMessage(e);
  }
}

let noticeRows = 0;

/** Apply a timer change to the control and return its timeline notice:
 *  the live copy of the Host's stored notice row, named by its client id
 *  so `messagesExpired` drops it; a reload reads the row itself. */
export function applyTimerChanged(change: DisappearingTimerChanged, ownKey: string): Message {
  const id = conversationId(change.context);
  const held = disappearingState.timers[id];
  if (held)
    setDisappearingState((draft) => {
      getRecordEntry(draft.timers, id).seconds = change.seconds;
    });
  noticeRows += 1;
  return {
    // Local rows below any live-message or gap-marker id.
    id: -2_000_000_000 - noticeRows,
    senderId: change.setBy,
    body: "",
    timestamp: change.timestamp,
    isOwn: change.setBy === ownKey,
    serverMessageId: change.clientId,
    expireSeconds: change.seconds,
    timerNotice: { seconds: change.seconds, setBy: change.setBy },
  };
}

/** `messages` without the ones the Host deleted. */
export function withoutExpired(messages: Message[], clientIds: string[]): Message[] {
  const gone = new Set(clientIds);
  return messages.filter((m) => !m.serverMessageId || !gone.has(m.serverMessageId));
}

/**
 * A message whose expiry this window has not read, so the rows are re-read
 * once the Host starts timers at display: a received stored row whose timer
 * has not started, or a live copy (its row not loaded) in a conversation
 * whose timer is unknown or on. A live copy in a conversation whose timer is
 * off cannot expire, so it asks nothing: the live row carries no
 * `expireSeconds`, and counting that as unknown re-read the whole history on
 * every incoming message (Linux 2026-11-24: an own row re-rendered from a
 * stale stored state 49 ms after a reply landed).
 */
export function awaitsExpiry(
  messages: Message[],
  timer: DisappearingTimerView | undefined
): boolean {
  const liveMayExpire = timer === undefined || timer.seconds > 0;
  return messages.some(
    (m) =>
      m.serverMessageId !== undefined &&
      m.historyGapThrough === undefined &&
      ((m.expireSeconds === undefined && liveMayExpire) ||
        (m.expireSeconds !== undefined &&
          !m.isOwn &&
          m.expireSeconds > 0 &&
          m.expireAt === undefined))
  );
}
