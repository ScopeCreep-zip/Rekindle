// A skin window's place, kept across a new tree root (ADR 0024 §2: the
// active tab, group page, semantic focus and scroll anchor survive a layout
// change). A root is replaced when the window flips between authored and
// reflowed, and when the tree mounts again for a re-served shell; the new
// one started on the default view (Alloy's buddy list: Communities shown,
// then Friends 0.5 s after a community create, as its layout flipped).
// The view and pages are restored where the new tree still has them; focus
// and every scroller's offset are recorded as they change and put back on
// each new root.

import type { ShellNode, ViewKey } from "../../ipc/commands/dto_skin_tree";
import { focusAs } from "../../utils/focus_visible";
import { type Fired, initialTreeState, type TreeState } from "./signalEffects";

/** Where a window's tree stood: its view and each control group's page. */
export interface KeptPlace {
  view: ViewKey;
  pages: Record<number, number>;
}

/** Whether some node of `root` is the view `key`. */
function hasView(root: ShellNode[], key: ViewKey): boolean {
  return root.some(
    (n) => (n.role.kind === "view" && n.role.key === key) || hasView(n.children ?? [], key)
  );
}

/** Every node of control group `group` in `root`. */
function groupContainers(root: ShellNode[], group: number): ShellNode[] {
  return root.flatMap((n) => [
    ...(n.controlGroup === group ? [n] : []),
    ...groupContainers(n.children ?? [], group),
  ]);
}

/** Whether every container of control group `group` has a child `page`. */
function hasPage(root: ShellNode[], group: number, page: number): boolean {
  const all = groupContainers(root, group);
  return all.length > 0 && all.every((n) => (n.children ?? []).length > page);
}

/** The control group and page that show view `key`: its container's group and its index there. */
function pageOfView(root: ShellNode[], key: ViewKey): [number, number] | undefined {
  for (const n of root) {
    const page = (n.children ?? []).findIndex((c) => c.role.kind === "view" && c.role.key === key);
    if (n.controlGroup !== undefined && page >= 0) return [n.controlGroup, page];
    const inner = pageOfView(n.children ?? [], key);
    if (inner) return inner;
  }
  return undefined;
}

/**
 * The state a new root starts from: the kept view where this tree lays it,
 * else Friends; each kept page that every container of its group still
 * has; and the shown view's own group on its page, so view and page always
 * agree (a page left from another view hid every view: Combat's buddy list
 * drew a blank content area). Node effects are not kept: the pack's
 * triggers derive them again from the view and signals. The kept place is
 * one skin's (keyed by the shown skin, SkinTreeWindow): another pack starts
 * fresh, its control groups and pages its own.
 */
export function restoredTreeState(kept: KeptPlace | undefined, root: ShellNode[]): TreeState {
  const state = initialTreeState();
  if (kept) {
    if (hasView(root, kept.view)) state.view = kept.view;
    for (const [group, page] of Object.entries(kept.pages)) {
      if (hasPage(root, Number(group), page)) state.pages[Number(group)] = page;
    }
  }
  const shown = pageOfView(root, state.view);
  if (shown) state.pages[shown[0]] = shown[1];
  return state;
}

/** Each window's kept place, by its shown skin and shell (`window`, a popup's name). */
const places = new Map<string, KeptPlace>();

export function keptPlace(key: string): KeptPlace | undefined {
  return places.get(key);
}

/**
 * A window's place key: its shell (window, a popup's name), then the shown
 * skin. One pack's place lasts while that pack shows in the window.
 */
export function placeKey(skin: string, window: string, popup: string | undefined): string {
  return `${window}:${popup ?? ""}|${skin}`;
}

export function keepPlace(key: string, state: TreeState): void {
  const next = { view: state.view, pages: { ...state.pages } };
  const before = places.get(key);
  // A pack switch starts the new pack from its own default: the window's
  // places under any other skin go (a return to a pack is a fresh start,
  // never a view kept from an earlier visit).
  const bar = key.indexOf("|");
  if (bar >= 0) {
    const shell = key.slice(0, bar + 1);
    for (const k of [...places.keys()]) if (k !== key && k.startsWith(shell)) places.delete(k);
  }
  places.set(key, next);
  // A changed place is logged with its key, so a new root that does not
  // start where the old one stood shows which key and place it read.
  if (JSON.stringify(before) !== JSON.stringify(next)) {
    console.info(`[tree-memory] kept ${key}: ${JSON.stringify(next)}`);
  }
}

/**
 * The state triggers a root runs on its first signal set: all of them on a
 * fresh root; on a root that resumed a kept place, all but those that move
 * its view or pages. A pack's trigger on a signal already true at mount
 * (Alloy's buddy list: a view page on an app signal) paged a resumed root
 * back to Friends right after its restore, with no layout flip (Linux on
 * 027ecfeaa -x11); its node effects are still derived, and later signal
 * changes run every trigger as before.
 */
export function initialFire(fired: Fired[], resumed: boolean): Fired[] {
  return resumed
    ? fired.filter((f) => f.run.kind !== "groupPage" && f.run.kind !== "showView")
    : fired;
}

/** A new root's starting state from the place kept under `key`, logged with the key. */
export function restorePlace(
  key: string,
  root: ShellNode[]
): { state: TreeState; resumed: boolean } {
  const kept = places.get(key);
  const state = restoredTreeState(kept, root);
  console.info(
    `[tree-memory] restore ${key}: kept ${kept ? JSON.stringify(kept) : "nothing"}; starts ${JSON.stringify({ view: state.view, pages: state.pages })}`
  );
  return { state, resumed: kept !== undefined };
}

/** The window's focused skin node and each scroller's offset, by its nearest node. */
interface KeptUi {
  focus?: string;
  /** Whether that focus showed its ring (a keyboard focus), so it comes back as it was. */
  focusVisible?: boolean;
  scroll: Map<string, number>;
}

const ROOT = ":is(.skin-tree, .skin-reflow)";
const ui = new Map<string, KeptUi>();

/** A scroller's key: its nearest skin node and its own classes. */
function scrollKey(el: Element): string | undefined {
  const node = el.closest<HTMLElement>("[data-skin-node]")?.dataset.skinNode;
  return node ? `${node}|${el.className}` : undefined;
}

/**
 * Record, from now, the tree's focused node and each scroller's offset as
 * they change (so a root about to be replaced has already been read);
 * returns the stop.
 */
export function recordUi(key: string): () => void {
  const kept: KeptUi = ui.get(key) ?? { scroll: new Map() };
  ui.set(key, kept);
  const focused = (e: FocusEvent): void => {
    const t = e.target instanceof Element ? e.target : null;
    if (!t?.closest(ROOT)) return;
    kept.focus = t.closest<HTMLElement>("[data-skin-node]")?.dataset.skinNode;
    kept.focusVisible = t.matches(":focus-visible");
  };
  const scrolled = (e: Event): void => {
    const t = e.target instanceof Element ? e.target : null;
    if (!t?.closest(ROOT)) return;
    const k = scrollKey(t);
    if (k) kept.scroll.set(k, t.scrollTop);
  };
  document.addEventListener("focusin", focused);
  document.addEventListener("scroll", scrolled, true);
  return () => {
    document.removeEventListener("focusin", focused);
    document.removeEventListener("scroll", scrolled, true);
  };
}

/**
 * On a new root: each recorded scroller back at its offset, and focus back
 * on the node that held it, where the new root has them. Focus moves only
 * when it was in the tree and has fallen out of it (to the body), so a
 * control the user has since chosen keeps it.
 */
export function restoreUi(key: string): void {
  const kept = ui.get(key);
  const root = document.querySelector(ROOT);
  if (!kept || !root) return;
  for (const [k, top] of kept.scroll) {
    const [node, cls] = [k.slice(0, k.indexOf("|")), k.slice(k.indexOf("|") + 1)];
    const owner = root.querySelector<HTMLElement>(`[data-skin-node="${CSS.escape(node)}"]`);
    if (!owner) continue;
    const el =
      owner.className === cls
        ? owner
        : Array.from(owner.querySelectorAll<HTMLElement>("*")).find((d) => d.className === cls);
    if (el) el.scrollTop = top;
  }
  const lost = document.activeElement === null || document.activeElement === document.body;
  if (kept.focus && lost) {
    const node = root.querySelector<HTMLElement>(`[data-skin-node="${CSS.escape(kept.focus)}"]`);
    // A fresh root's focus is the app's, not the user's: its ring shows only
    // if the focus it replaces showed one (critique T7, focus_visible.ts).
    if (node) focusAs(node, kept.focusVisible === true);
  }
}
