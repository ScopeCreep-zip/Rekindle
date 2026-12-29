import { createEffect, on, onCleanup, onMount } from "solid-js";
import { reportShown, reportUnread } from "../actions/reading.actions";
import type { ConversationRef } from "../ipc/channels/chat_events";
import type { MessageRef } from "../ipc/commands/reading";
import type { Message } from "../stores/chat.store";
import { addToast } from "../stores/toast.store";
import { errorMessage } from "../utils/error";

/** How far from its end a list still counts as at the bottom, in pixels: the
 *  scroll position is fractional on a scaled screen. */
const BOTTOM_SLACK_PX = 2;

interface ShownMessages {
  /** The scrolling element. Each message in it carries its author and id as
   *  `data-message-author` and `data-message-id`. */
  container: () => HTMLElement | undefined;
  /** What the list shows; none where nothing is read (a list of pins). */
  conversation: () => ConversationRef | undefined;
  messages: () => Message[];
  /** The Host has recorded messages this list showed. */
  onRead?: () => void;
}

const keyOf = ({ author, messageId }: MessageRef): string => `${author} ${messageId}`;

/** A message the reader can have seen: a member's, named by the Host, and not
 *  one whose text is held back. */
function readable(message: Message): MessageRef | null {
  if (message.isOwn || !message.serverMessageId || message.admission) return null;
  return { author: message.senderId, messageId: message.serverMessageId };
}

/**
 * Tells the Host which messages were on screen while the window had the focus,
 * each once. At the bottom of the list that is every message it holds; above
 * it, those whose end was in view. A message not loaded is never named: the
 * reader did not see it.
 */
export function useShownMessages(list: ShownMessages): {
  /** Mark the conversation unread from `message` on. Nothing is read again
   *  until another conversation is shown, or this view would undo it. */
  markUnreadFrom: (message: Message) => void;
} {
  let named = new Set<string>();
  let held = false;
  let frame: number | undefined;

  function inView(container: HTMLElement): (message: MessageRef) => boolean {
    const { scrollTop, clientHeight, scrollHeight } = container;
    if (scrollTop + clientHeight >= scrollHeight - BOTTOM_SLACK_PX) return () => true;
    const view = container.getBoundingClientRect();
    const shown = new Set<string>();
    for (const row of container.querySelectorAll<HTMLElement>("[data-message-id]")) {
      const { messageAuthor: author, messageId } = row.dataset;
      if (!author || !messageId) continue;
      const { bottom } = row.getBoundingClientRect();
      if (bottom > view.top && bottom <= view.bottom) shown.add(keyOf({ author, messageId }));
    }
    return (message) => shown.has(keyOf(message));
  }

  function look(): void {
    frame = undefined;
    const container = list.container();
    const conversation = list.conversation();
    if (held || !container || !conversation || !document.hasFocus()) return;
    const isShown = inView(container);
    const fresh = list
      .messages()
      .map(readable)
      .filter((m): m is MessageRef => m !== null && !named.has(keyOf(m)) && isShown(m));
    if (fresh.length === 0) return;
    const reported = named;
    for (const message of fresh) reported.add(keyOf(message));
    reportShown(conversation, fresh).then(
      () => list.onRead?.(),
      (e) => {
        // Named again when next looked at.
        for (const message of fresh) reported.delete(keyOf(message));
        console.error("Failed to mark read:", e);
      }
    );
  }

  /** Look once the frame with the current rows is painted. */
  function schedule(): void {
    if (frame === undefined) frame = requestAnimationFrame(look);
  }

  createEffect(
    on(
      () => JSON.stringify(list.conversation()),
      () => {
        named = new Set();
        held = false;
      }
    )
  );
  createEffect(on([list.conversation, list.messages], schedule));

  onMount(() => {
    const container = list.container();
    container?.addEventListener("scroll", schedule, { passive: true });
    window.addEventListener("focus", schedule);
    window.addEventListener("resize", schedule);
    onCleanup(() => {
      container?.removeEventListener("scroll", schedule);
      window.removeEventListener("focus", schedule);
      window.removeEventListener("resize", schedule);
      if (frame !== undefined) cancelAnimationFrame(frame);
    });
  });

  return {
    markUnreadFrom: (message) => {
      const conversation = list.conversation();
      const from = readable(message);
      if (!conversation || !from) return;
      held = true;
      reportUnread(conversation, from).catch((e) => {
        held = false;
        addToast(`Not marked unread: ${errorMessage(e)}`, "error");
      });
    },
  };
}
