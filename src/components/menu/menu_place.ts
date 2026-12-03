/**
 * Where a menu opens (plan item 14, menu sweep D3 and D7). Every menu is a
 * Kobalte popper (floating-ui): these are the options all of them share,
 * and the anchor a context menu opens at.
 *
 * Kept inside the window: `flip` turns a menu to the other side of its
 * opener when it fits better there, `slide` moves it along its opener to
 * stay in, `overlap` lets a cascade or a context menu cover its opener in a
 * window too narrow for both, and the panel takes at most the height the
 * popper leaves it (`--kb-popper-content-available-height`, set on every
 * placement) and scrolls inside it (theme `01-form-primitives.css`). The
 * panel must stay in flow inside its positioner: an absolutely positioned
 * panel leaves the positioner 0 × 0, and a 0 × 0 menu never flips, slides
 * or scrolls (the Rekindle menu ran off a 407 × 301 window).
 */

/** A menu bar title's or a dropdown's menu. */
export const MENU_FIT = {
  flip: true,
  slide: true,
  overlap: false,
  overflowPadding: 4,
} as const;

/** A context menu: it may cover its row to stay inside. */
export const CONTEXT_FIT = { ...MENU_FIT, overlap: true } as const;

/** A cascade (Kobalte always lets a cascade flip): it may cover its parent. */
export const CASCADE_FIT = { slide: true, overlap: true, overflowPadding: 4 } as const;

interface Point {
  x: number;
  y: number;
}

interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}

/** The rect a popper anchors to (Kobalte `getAnchorRect`). */
export interface AnchorRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** How far a context-menu press may sit outside its row and still be its own point. */
const SLOP = 1;

/**
 * Where a context menu opens: at the pointer when the press was on its row,
 * else (a press reported elsewhere, a synthetic or keyboard request with no
 * real point) under the row's start, never across the window from it.
 */
export function contextAnchor(pointer: Point | null, row: Box | undefined): AnchorRect {
  if (!row) return { x: pointer?.x ?? 0, y: pointer?.y ?? 0, width: 0, height: 0 };
  const inside =
    pointer !== null &&
    pointer.x >= row.left - SLOP &&
    pointer.x <= row.left + row.width + SLOP &&
    pointer.y >= row.top - SLOP &&
    pointer.y <= row.top + row.height + SLOP;
  if (inside) return { x: pointer.x, y: pointer.y, width: 0, height: 0 };
  return {
    x: row.left + Math.min(16, row.width / 2),
    y: row.top + row.height,
    width: 0,
    height: 0,
  };
}

/**
 * A context menu's anchor for one trigger: `track` goes on the trigger's
 * `ref` and remembers where each request was made (before Kobalte's own
 * handler, which reads only the pointer); `getAnchorRect` goes on the
 * `ContextMenu` root.
 */
export function contextAnchorFor(): {
  track: (el: HTMLElement) => void;
  /** Spread on the `ContextMenu` root: Kobalte's typings omit `getAnchorRect`
   *  there, but the root passes it on to its popper over its own. */
  root: Record<string, unknown>;
} {
  let pointer: Point | null = null;
  const getAnchorRect = (anchor?: HTMLElement): AnchorRect =>
    contextAnchor(pointer, anchor?.getBoundingClientRect());
  return {
    track: (el) =>
      el.addEventListener(
        "contextmenu",
        (e) => {
          pointer = { x: e.clientX, y: e.clientY };
        },
        { capture: true }
      ),
    root: { getAnchorRect },
  };
}
