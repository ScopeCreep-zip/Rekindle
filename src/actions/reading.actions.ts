import type { ConversationRef } from "../ipc/channels/chat_events";
import { commands } from "../ipc/commands";
import type { MessageRef } from "../ipc/commands/reading";
import { addToast } from "../stores/toast.store";
import { errorMessage } from "../utils/error";

/** At most one request a second, however fast the reader scrolls. */
const INTERVAL_MS = 1000;
/** The most messages the Host takes in one request (`validation/reading.rs`). */
const MAX_NAMED = 1000;

interface Settle {
  resolve: () => void;
  reject: (error: unknown) => void;
}

type Change =
  | { kind: "read"; key: string; conversation: ConversationRef; messages: MessageRef[] }
  | { kind: "everything"; conversation: ConversationRef }
  | { kind: "unread"; conversation: ConversationRef; from: MessageRef };

/** What the reader did and the Host has not answered yet, oldest first. A
 *  change waits for those before it: marking unread must not be overtaken by
 *  what was read just before. */
const queue: { change: Change; settle: Settle[] }[] = [];
let sending = false;
let sentAt = Number.NEGATIVE_INFINITY;

async function send(change: Change): Promise<void> {
  if (change.kind === "unread") {
    await commands.markUnread(change.conversation, change.from);
    return;
  }
  if (change.kind === "everything") {
    await commands.markRead(change.conversation, "everything");
    return;
  }
  for (let at = 0; at < change.messages.length; at += MAX_NAMED) {
    const messages = change.messages.slice(at, at + MAX_NAMED);
    await commands.markRead(change.conversation, { messages });
  }
}

async function drain(): Promise<void> {
  if (sending) return;
  sending = true;
  while (queue.length > 0) {
    const wait = sentAt + INTERVAL_MS - performance.now();
    if (wait > 0) await new Promise((resolve) => setTimeout(resolve, wait));
    // Taken only now, so what was shown meanwhile goes with it.
    const next = queue.shift();
    if (!next) break;
    sentAt = performance.now();
    try {
      await send(next.change);
      for (const { resolve } of next.settle) resolve();
    } catch (e) {
      for (const { reject } of next.settle) reject(e);
    }
  }
  sending = false;
}

/** These messages of `conversation` were shown. Resolves once the Host has
 *  recorded them. */
export function reportShown(conversation: ConversationRef, messages: MessageRef[]): Promise<void> {
  return new Promise((resolve, reject) => {
    const settle = { resolve, reject };
    const key = JSON.stringify(conversation);
    const last = queue[queue.length - 1];
    if (last?.change.kind === "read" && last.change.key === key) {
      last.change.messages.push(...messages);
      last.settle.push(settle);
    } else {
      const change: Change = { kind: "read", key, conversation, messages: [...messages] };
      queue.push({ change, settle: [settle] });
    }
    void drain();
  });
}

/** Mark all of these conversations read, shown or not: the user's own choice.
 *  One refusal is told once, however many were refused. */
export async function markAllRead(conversations: ConversationRef[]): Promise<void> {
  const marked = conversations.map(
    (conversation) =>
      new Promise<void>((resolve, reject) => {
        const change: Change = { kind: "everything", conversation };
        queue.push({ change, settle: [{ resolve, reject }] });
      })
  );
  void drain();
  const refused = (await Promise.allSettled(marked)).find((m) => m.status === "rejected");
  if (refused) addToast(`Not marked read: ${errorMessage(refused.reason)}`, "error");
}

/** Mark `conversation` unread from the message `from` on. */
export function reportUnread(conversation: ConversationRef, from: MessageRef): Promise<void> {
  return new Promise((resolve, reject) => {
    queue.push({ change: { kind: "unread", conversation, from }, settle: [{ resolve, reject }] });
    void drain();
  });
}
