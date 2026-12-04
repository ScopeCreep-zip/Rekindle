// Plan item 14 (c), 15c: the row targets' context menus. For each of the
// six row targets the window shows (a buddy-group header, a group chat row,
// a community row, a chat message, our own member row, the uncategorized
// Channels header), a right press opens a menu whose item ids are the ones
// the app's own builders list for that row (`row_menus.ts`,
// `message_menu.ts`: derived, never a literal list here) and that the
// Host's outcome table says a context menu shows (`contextMenu` →
// `menuOpened`); a refused item stays listed with its words; the arrow keys
// never land on a refused item; Escape closes the menu and focus returns
// to the row.

import type { Browser } from "webdriverio";
import {
  buddyGroupMenu,
  communityRowMenu,
  groupChatMenu,
} from "../../src/components/buddy-list/row_menus.ts";
import { messageMenu } from "../../src/components/chat/message_menu.ts";
import { selfMemberMenu, uncategorizedMenu } from "../../src/components/community/row_menus.ts";
import type { Message } from "../../src/stores/chat.store.ts";
import { Key } from "../walk/helpers.ts";
import type { Scope, Tally } from "./clickables.ts";
import { TARGET } from "./clickables_page.ts";

type Nodes = ReturnType<typeof groupChatMenu>;

/** One row target: where it is, and what its builder lists. */
interface RowTarget {
  name: string;
  /** Rows of this target, in document order. */
  selector: string;
  /** Ids every such row lists (refused or not). */
  required: string[];
  /** Ids such a row may list besides them (handlers its window passed). */
  allowed: (id: string) => boolean;
  /** Our own row among rows of the same kind: the one whose menu lists `required`. */
  findOwn?: boolean;
}

const noop = (): void => undefined;
const actionIds = (nodes: Nodes): string[] =>
  nodes.filter((n) => n.kind !== "separator").map((n) => n.id);
/** The namespace of a builder's ids (`group.fold` → `group.`): extras stay in it. */
const sameSpace =
  (ids: string[]) =>
  (id: string): boolean =>
    ids.some((r) => id.startsWith(r.slice(0, r.indexOf(".") + 1)));

/** A message as a builder reads it: sent, ours or not. */
const sampleMessage = (isOwn: boolean, serverMessageId: string | null): Message =>
  ({ serverMessageId, body: "", isOwn, pinned: false }) as unknown as Message;

/** Every id a message may list: the toolbar's handlers all passed, ours and not. */
function messageIds(): Set<string> {
  const all = new Set<string>();
  for (const own of [true, false]) {
    const nodes = messageMenu({
      message: sampleMessage(own, "m"),
      onReply: noop,
      onPin: noop,
      onCreateThread: noop,
      onForward: noop,
      onEdit: noop,
      onDelete: noop,
      onAdminDelete: noop,
    });
    for (const id of actionIds(nodes)) all.add(id);
  }
  return all;
}

/** The six targets, each read from its builder. */
function targets(): RowTarget[] {
  const group = actionIds(
    buddyGroupMenu({ groupId: 0, name: "", collapsed: false, onToggle: noop, onRename: noop })
  );
  const groupChat = actionIds(groupChatMenu("", noop, noop));
  const community = actionIds(communityRowMenu("", noop, noop));
  const message = actionIds(messageMenu({ message: sampleMessage(false, null) }));
  const messageAll = messageIds();
  const self = actionIds(
    selfMemberMenu({ kind: "member", communityId: "", pseudonymKey: "" }, noop, undefined)
  );
  const channels = actionIds(uncategorizedMenu(undefined, null));
  return [
    {
      name: "buddy group",
      selector: ".buddy-group-header",
      required: group,
      allowed: sameSpace(group),
    },
    {
      name: "group chat",
      selector: ".group-dm-row",
      required: groupChat,
      allowed: sameSpace(groupChat),
    },
    {
      name: "community",
      selector: ".community-item",
      required: community,
      allowed: sameSpace(community),
    },
    {
      name: "message",
      selector: "article.chat-message",
      required: message,
      allowed: (id) => messageAll.has(id),
    },
    {
      name: "own member",
      selector: ".member-item[data-pseudonym]",
      required: self,
      allowed: sameSpace(self),
      findOwn: true,
    },
    {
      name: "channels header",
      selector: ".channel-section-header",
      required: channels,
      allowed: sameSpace(channels),
    },
  ];
}

/** One item of an open menu, as `menuItems` reads it. */
interface MenuItem {
  id: string;
  disabled: boolean;
  reason: string;
}

// ---- Page side (`browser.execute`): self-contained, no closures. ----

/** Mark the `n`-th shown row matching `selector` with the press marker; answer how many there are. */
function markRow(selector: string, n: number): number {
  for (const el of Array.from(document.querySelectorAll("[data-clk-target]")))
    el.removeAttribute("data-clk-target");
  const rows = Array.from(document.querySelectorAll<HTMLElement>(selector)).filter((el) => {
    const r = el.getBoundingClientRect();
    return r.width > 1 && r.height > 1 && !el.closest('[role="menu"]');
  });
  rows[n]?.setAttribute("data-clk-target", "");
  return rows.length;
}

/** How many menus are shown. */
function openMenus(): number {
  return Array.from(document.querySelectorAll('[role="menu"]')).filter(
    (m) => (m as HTMLElement).getBoundingClientRect().width > 0
  ).length;
}

/** The newest menu's items: id, whether refused, and the words shown with it. */
function menuItems(): MenuItem[] {
  const menus = Array.from(document.querySelectorAll<HTMLElement>('[role="menu"]')).filter(
    (m) => m.getBoundingClientRect().width > 0
  );
  const menu = menus[menus.length - 1];
  if (!menu) return [];
  return Array.from(menu.querySelectorAll<HTMLElement>("[data-menu-id]"))
    .filter((i) => i.closest('[role="menu"]') === menu && i.getAttribute("role") !== "group")
    .map((i) => ({
      id: i.getAttribute("data-menu-id") ?? "",
      disabled: i.hasAttribute("data-disabled") || i.getAttribute("aria-disabled") === "true",
      reason: (i.querySelector(".menu-row-reason")?.textContent ?? "").trim(),
    }));
}

/** The menu item focus is on now (null: focus is on no item). */
function focusedItem(): { id: string; disabled: boolean } | null {
  const item = document.activeElement?.closest<HTMLElement>("[data-menu-id]");
  if (!item?.closest('[role="menu"]')) return null;
  return {
    id: item.getAttribute("data-menu-id") ?? "",
    disabled: item.hasAttribute("data-disabled") || item.getAttribute("aria-disabled") === "true",
  };
}

/** Focus is back on the marked row: on it, inside it, or on the trigger around it. */
function focusOnRow(): boolean {
  const row = document.querySelector("[data-clk-target]");
  const active = document.activeElement;
  if (!row || !active || active === document.body) return false;
  return row === active || row.contains(active) || active.contains(row);
}

// ---- Driver side. ----

const settle = (b: Browser): Promise<void> => b.pause(300);

/** Close every open menu by Escape. */
async function closeMenus(b: Browser): Promise<void> {
  for (let i = 0; i < 3 && ((await b.execute(openMenus)) as number) > 0; i++) {
    await b.keys(Key.Escape);
    await settle(b);
  }
}

/** Right-press the marked row: the driver's right button, else the
 *  contextmenu event inside it (WebKit drivers that fire none for a
 *  pointer press, as `pressKey` sends). Answers whether a menu opened. */
async function rightPress(b: Browser, where: string): Promise<boolean> {
  const before = (await b.execute(openMenus)) as number;
  await (await b.$(`[${TARGET}]`))
    .click({ button: "right" })
    .catch((e: Error) =>
      console.log(`[context] ${where}: right press failed: ${e.message.split("\n")[0]}`)
    );
  await settle(b);
  if (((await b.execute(openMenus)) as number) > before) return true;
  console.log(`[context] ${where}: the right button fired no menu; sending contextmenu`);
  await b.execute(() => {
    const el = document.querySelector<HTMLElement>("[data-clk-target]");
    const r = el?.getBoundingClientRect();
    if (!el || !r) return;
    el.dispatchEvent(
      new MouseEvent("contextmenu", {
        bubbles: true,
        cancelable: true,
        button: 2,
        clientX: r.x + Math.min(8, r.width / 2),
        clientY: r.y + Math.min(8, r.height / 2),
      })
    );
  });
  await settle(b);
  return ((await b.execute(openMenus)) as number) > before;
}

/** Check one open menu against its target; answers the faults. */
function checkItems(t: RowTarget, items: MenuItem[]): string[] {
  const faults: string[] = [];
  const shown = new Set(items.map((i) => i.id));
  for (const id of t.required) if (!shown.has(id)) faults.push(`lists no ${id}`);
  for (const i of items) {
    if (!t.required.includes(i.id) && !t.allowed(i.id))
      faults.push(`lists ${i.id}, which its builder never does`);
    if (i.disabled && i.reason === "") faults.push(`${i.id} is refused without words`);
  }
  return faults;
}

/** Arrow down through the menu: focus never lands on a refused item. */
async function checkArrows(b: Browser, count: number): Promise<string[]> {
  const faults: string[] = [];
  for (let i = 0; i < count + 1; i++) {
    await b.keys(Key.ArrowDown);
    const f = (await b.execute(focusedItem)) as { id: string; disabled: boolean } | null;
    if (f?.disabled) faults.push(`ArrowDown landed on the refused ${f.id}`);
  }
  return faults;
}

/** One row's menu: open it, check its items and keys, close it by Escape. */
async function checkOpenMenu(b: Browser, t: RowTarget, items: MenuItem[]): Promise<string[]> {
  const faults = [...checkItems(t, items), ...(await checkArrows(b, items.length))];
  await b.keys(Key.Escape);
  await settle(b);
  if (((await b.execute(openMenus)) as number) > 0) faults.push("Escape left the menu open");
  if (!((await b.execute(focusOnRow)) as boolean))
    faults.push("Escape did not return focus to the row");
  return faults;
}

/** Walk one target's rows (the first, or every member row until our own). */
async function walkTarget(
  b: Browser,
  where: string,
  t: RowTarget,
  count: number
): Promise<{ ids: string[]; faults: string[] }> {
  for (let n = 0; n < (t.findOwn ? count : 1); n++) {
    await closeMenus(b);
    await b.execute(markRow, t.selector, n);
    if (!(await rightPress(b, `${where} ${t.name}`))) {
      if (t.findOwn) continue;
      return { ids: [], faults: ["a right press opened no menu"] };
    }
    const items = (await b.execute(menuItems)) as MenuItem[];
    const ids = items.map((i) => i.id);
    // Our own row is the one whose menu lists its builder's ids; another
    // member's carries the moderation items.
    if (t.findOwn && !t.required.every((id) => ids.includes(id))) continue;
    return { ids, faults: await checkOpenMenu(b, t, items) };
  }
  return { ids: [], faults: [`no member row opens our own menu (${t.required.join(", ")})`] };
}

/**
 * Open every row target's context menu the window shows and check it (see
 * the file head). `menuOutcomes` is the Host's observed outcomes for a
 * context menu (`contextMenu`'s row), undefined when the table has none.
 */
export async function walkRowMenus(
  b: Browser,
  scope: Scope,
  tally: Tally,
  menuOutcomes: string[] | undefined
): Promise<void> {
  const where = `${scope.pack}/${scope.window}/${scope.layout}`;
  if (!menuOutcomes?.includes("menuOpened")) {
    tally.failed.push(`${where} row menus: the Host's table has no contextMenu → menuOpened row`);
    return;
  }
  for (const t of targets()) {
    await closeMenus(b);
    const count = (await b.execute(markRow, t.selector, 0)) as number;
    if (count === 0) continue;
    tally.found++;
    const { ids, faults } = await walkTarget(b, where, t, count);
    console.log(
      `[context] ${where} ${t.name} (${t.selector}): items=${JSON.stringify(ids)} ${faults.length > 0 ? `FAIL: ${faults.join("; ")}` : "ok"}`
    );
    if (faults.length > 0)
      tally.failed.push(`${where} ${t.name} context menu: ${faults.join("; ")}`);
    else tally.passed++;
  }
  await closeMenus(b);
}
