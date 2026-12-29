import { commands } from "../ipc/commands";
import type { Message } from "../stores/chat.store";
import { addToast } from "../stores/toast.store";
import { errorMessage } from "../utils/error";

// What can be done with a message of ours that was not sent, in a channel, a
// thread, a DM or a group. The Host holds the row under its client id and
// publishes each state it reaches, so nothing is changed here.

function failedId(message: Message): string | undefined {
  return message.status === "failed" ? message.serverMessageId : undefined;
}

/** Queue our failed message again. It keeps its id, so nobody gets it twice. */
export async function retrySend(message: Message): Promise<void> {
  const id = failedId(message);
  if (!id) return;
  await commands
    .outboxRetry(id)
    .catch((e) => addToast(`Message not sent: ${errorMessage(e)}`, "error"));
}

/** Give up on our failed message, so that the ones behind it go on. */
export async function discardSend(message: Message): Promise<void> {
  const id = failedId(message);
  if (!id) return;
  await commands
    .outboxDiscard(id)
    .catch((e) => addToast(`Message not discarded: ${errorMessage(e)}`, "error"));
}
