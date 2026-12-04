// A message's context menu (plan item 14 (c)): the bubble toolbar's own
// actions as menu items, each listed where the window passed its handler
// (the toolbar's rule), plus Copy Text. The moderator's remove carries the
// Host's refusal words.
import type { MenuNode } from "../../ipc/commands/dto_skin_menu";
import type { Message } from "../../stores/chat.store";
import type { Handler } from "../menu/RowMenu";

/** The handlers a bubble was given (`MessageBubbleProps`). */
export interface MessageMenuHandlers {
  message: Message;
  onReply?: (message: Message) => void;
  onPin?: (messageId: string) => void;
  onCreateThread?: (messageId: string) => void;
  onForward?: (messageId: string) => void;
  onEdit?: (messageId: string, currentBody: string) => void;
  onDelete?: (messageId: string) => void;
  onAdminDelete?: (messageId: string) => void;
  adminDeleteDenied?: string | null;
}

export function messageMenu(p: MessageMenuHandlers): MenuNode<Handler>[] {
  const m = p.message;
  const id = m.serverMessageId;
  const out: MenuNode<Handler>[] = [];
  const add = (key: string, label: string, run: Handler, danger = false, refusal?: string | null) =>
    out.push({ kind: "action", id: `message.${key}`, label, run, danger, refusal });
  const onReply = p.onReply;
  if (onReply) add("reply", "Reply", () => onReply(m));
  add("copy", "Copy Text", () => void navigator.clipboard.writeText(m.body));
  if (id) {
    const { onPin, onCreateThread, onForward, onEdit, onDelete, onAdminDelete } = p;
    if (onPin) add("pin", m.pinned ? "Unpin Message" : "Pin Message", () => onPin(id));
    if (onCreateThread) add("thread", "Create Thread", () => onCreateThread(id));
    if (onForward) add("forward", "Forward…", () => onForward(id));
    if (m.isOwn && onEdit) add("edit", "Edit Message", () => onEdit(id, m.body));
    if (onDelete || (!m.isOwn && onAdminDelete)) {
      out.push({ kind: "separator", id: "message.sep.delete" });
    }
    if (onDelete) add("delete", "Delete Message", () => onDelete(id), true);
    if (!m.isOwn && onAdminDelete) {
      add("remove", "Remove Message", () => onAdminDelete(id), true, p.adminDeleteDenied);
    }
  }
  return out;
}
