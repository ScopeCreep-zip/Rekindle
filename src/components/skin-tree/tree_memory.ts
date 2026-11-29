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
import { initialTreeState, type TreeState } from "./signalEffects";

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

/** Whether a container of control group `group` in `root` has a child `page`. */
function hasPage(root: ShellNode[], group: number, page: number): boolean {
  return root.some(
    (n) =>
      (n.controlGroup === group && (n.children ?? []).length > page) ||
      hasPage(n.children ?? [], group, page)
  );
}

/**
 * The state a new root starts from: the kept view and each kept page where
 * this tree still has them (a switch to another pack keeps only what it
 * also lays), else the defaults. Node effects are not kept: the pack's
 * triggers derive them again from the view and signals.
 */
export function restoredTreeState(kept: KeptPlace | undefined, root: ShellNode[]): TreeState {
  const state = initialTreeState();
  if (!kept) return state;
  if (hasView(root, kept.view)) state.view = kept.view;
  for (const [group, page] of Object.entries(kept.pages)) {
    if (hasPage(root, Number(group), page)) state.pages[Number(group)] = page;
  }
  return state;
}

/** Each window's kept place, by its shell (`window`, and a popup's name). */
const places = new Map<string, KeptPlace>();

export function keptPlace(key: string): KeptPlace | undefined {
  return places.get(key);
}

export function keepPlace(key: string, state: TreeState): void {
  places.set(key, { view: state.view, pages: { ...state.pages } });
}

/** The window's focused skin node and each scroller's offset, by its nearest node. */
interface KeptUi {
  focus?: string;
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
    root.querySelector<HTMLElement>(`[data-skin-node="${CSS.escape(kept.focus)}"]`)?.focus();
  }
}
