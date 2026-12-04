// The buddy list's row menus (plan item 14 (c)), built from the row's own
// handlers so the tree is plain data: a buddy-group header folds and
// renames, a group chat and a community open or leave (the Host reviews the
// leave). Never-hide: an item we may not run stays listed with its words.
import type { MenuNode } from "../../ipc/commands/dto_skin_menu";
import type { Handler } from "../menu/RowMenu";

/** Why the default group and the request list cannot be renamed. */
const OWN_LIST_REFUSAL = "This list is Rekindle's own; only your groups can be renamed.";

/** A buddy-group header's menu. `groupId` null: a list that is not ours to rename. */
export function buddyGroupMenu(g: {
  groupId: number | null;
  name: string;
  collapsed: boolean;
  onToggle: Handler;
  onRename: Handler;
}): MenuNode<Handler>[] {
  const target = { kind: "group" as const, id: String(g.groupId ?? g.name) };
  return [
    {
      kind: "action",
      id: "group.fold",
      label: g.collapsed ? "Expand Group" : "Collapse Group",
      target,
      run: g.onToggle,
    },
    {
      kind: "action",
      id: "group.rename",
      label: "Rename Group…",
      refusal: g.groupId === null ? OWN_LIST_REFUSAL : null,
      target,
      run: g.onRename,
    },
  ];
}

/** Open, a separator, then the destructive Leave. */
function openLeave(
  prefix: string,
  target: { kind: "group" | "community"; id: string },
  labels: { open: string; leave: string },
  open: Handler,
  leave: Handler
): MenuNode<Handler>[] {
  return [
    { kind: "action", id: `${prefix}.open`, label: labels.open, target, run: open },
    { kind: "separator", id: `${prefix}.sep.leave` },
    {
      kind: "action",
      id: `${prefix}.leave`,
      label: labels.leave,
      danger: true,
      target,
      run: leave,
    },
  ];
}

/** A group chat row's menu: open its chat, or leave it. */
export function groupChatMenu(groupId: string, open: Handler, leave: Handler): MenuNode<Handler>[] {
  const labels = { open: "Open Chat", leave: "Leave Group" };
  return openLeave("groupChat", { kind: "group", id: groupId }, labels, open, leave);
}

/** A community row's menu: open its window, or leave it. */
export function communityRowMenu(
  communityId: string,
  open: Handler,
  leave: Handler
): MenuNode<Handler>[] {
  const labels = { open: "Open Community", leave: "Leave Community" };
  return openLeave("community", { kind: "community", id: communityId }, labels, open, leave);
}
