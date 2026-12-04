/**
 * The toast stack's placement read from the window (`toast_place.ts` holds
 * the geometry). Everything is found by role, never by pack:
 *
 * - the body regions, in order: a reflowed window's content section
 *   (`.skin-reflow [data-reflow-section="content"]`); an authored tree's
 *   shown `views`, `slot:chatArea` and `infoView` nodes, which lie inside
 *   the frame, clear of its transparent outsets; the reflowed body; and,
 *   in a window no skin lays, its `.app-frame`;
 * - the controls: every pressable (buttons, links, tabs, menu titles,
 *   fields, served nodes that take input, `data-skin-on`), and the whole box
 *   of each served action bar (`buttonRow:*`, `buttonBar`), its gaps
 *   included. List rows are weak controls (`toast_place.ts`).
 *
 * Only where it sits is decided here: what is shown is the Host's.
 */
import { type Box, type ControlBox, placeToast } from "./toast_place";

const ROWS = ".buddy-item, .channel-item, .member-item, .community-item, .category-header";
const CONTROLS = [
  ROWS,
  "button",
  "a[href]",
  "input",
  "textarea",
  "select",
  '[role="button"]',
  '[role="tab"]',
  '[role="menuitem"]',
  "[aria-haspopup]",
  "[data-skin-on]",
  '[data-skin-role^="buttonRow:"]',
  '[data-skin-role="buttonBar"]',
].join(",");
const SKIN_REGIONS = [
  '.skin-reflow [data-reflow-section="content"]',
  '[data-skin-role="views"]',
  '[data-skin-role="slot:chatArea"]',
  '[data-skin-role="infoView"]',
  ".skin-reflow-body",
];
/** Overlays that come and go on their own: never a reason to move. */
const TRANSIENT = '[role="menu"], [data-popper-positioner], .intent-dialog, .toast-container';
/** The window's grips: they move or size it and are no control. */
const GRIPS =
  '[data-skin-role="drag"], [data-skin-action^="dragWindow"], [data-skin-action^="resize"]';
/** Kept clear inside a region's edges, px. */
const INSET = 4;

const boxOf = (r: DOMRect): Box => ({
  left: r.left,
  top: r.top,
  width: r.width,
  height: r.height,
});

/** `a` cut to `b`, zero-sized when they do not meet. */
function clip(a: Box, b: Box): Box {
  const left = Math.max(a.left, b.left);
  const top = Math.max(a.top, b.top);
  const right = Math.min(a.left + a.width, b.left + b.width);
  const bottom = Math.min(a.top + a.height, b.top + b.height);
  return { left, top, width: Math.max(0, right - left), height: Math.max(0, bottom - top) };
}

const shown = (el: Element): boolean => {
  if (el.closest("[hidden], [aria-hidden='true']")) return false;
  const cs = getComputedStyle(el);
  return cs.display !== "none" && cs.visibility !== "hidden";
};

/** The body regions in order (elements and boxes), each cut to the window
 *  and its scrolling body. */
function bodyRegions(): { els: Element[]; boxes: Box[] } {
  const viewport: Box = { left: 0, top: 0, width: innerWidth, height: innerHeight };
  const skinned = document.querySelector(".skin-tree, .skin-reflow") !== null;
  const selectors = skinned ? SKIN_REGIONS : [".app-frame"];
  const out: Box[] = [];
  const els: Element[] = [];
  for (const sel of selectors)
    for (const el of Array.from(document.querySelectorAll(sel))) {
      if (!shown(el)) continue;
      let box = clip(boxOf(el.getBoundingClientRect()), viewport);
      const body = el.closest(".skin-reflow-body");
      if (body && body !== el) box = clip(box, boxOf(body.getBoundingClientRect()));
      if (box.width < 2 || box.height < 2) continue;
      out.push(box);
      els.push(el);
    }
  if (out.length === 0) out.push(viewport);
  return { els, boxes: out };
}

/** Every control in the window, outside the toasts and transient overlays;
 *  never a grip, nor a node holding a body region (its own press is on the
 *  ground around its controls, as a frame's or a view's menu is). */
function controlBoxes(regions: Element[]): ControlBox[] {
  const out: ControlBox[] = [];
  for (const el of Array.from(document.querySelectorAll(CONTROLS))) {
    if (el.closest(TRANSIENT) || el.matches(GRIPS) || !shown(el)) continue;
    if (regions.some((r) => el.contains(r))) continue;
    const r = el.getBoundingClientRect();
    if (r.width < 2 || r.height < 2) continue;
    out.push({ ...boxOf(r), weak: el.matches(ROWS) });
  }
  return out;
}

/** Place the stack `el` once, from the window as it is now. */
function placeToastStack(el: HTMLElement): void {
  const { els, boxes: regions } = bodyRegions();
  const first = regions[0];
  if (!first) return;
  // The stack's height at the first band's width, uncapped.
  el.style.setProperty("--toast-width", `${Math.max(0, first.width - 2 * INSET)}px`);
  el.style.setProperty("--toast-max-height", "none");
  const height = el.scrollHeight;
  const one = el.querySelector<HTMLElement>(".toast-item")?.offsetHeight ?? height;
  const place = placeToast(regions, controlBoxes(els), {
    height,
    minHeight: Math.min(one, height),
    inset: INSET,
  });
  if (!place) return;
  el.style.setProperty("--toast-left", `${place.box.left}px`);
  el.style.setProperty("--toast-top", `${place.box.top}px`);
  el.style.setProperty("--toast-width", `${place.box.width}px`);
  el.style.setProperty("--toast-max-height", `${place.box.height}px`);
  el.setAttribute("data-toast-clear", place.clear);
}

/**
 * Keep the stack `el` placed while it shows: now, then on every resize and
 * every change to the window outside the stack, once a frame. Returns the
 * stop.
 */
export function followToastPlacement(el: HTMLElement): () => void {
  let frame = 0;
  const schedule = (): void => {
    if (frame !== 0) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      placeToastStack(el);
    });
  };
  placeToastStack(el);
  const observer = new MutationObserver((records) => {
    if (records.some((r) => !el.contains(r.target))) schedule();
  });
  observer.observe(document.body, {
    childList: true,
    subtree: true,
    attributes: true,
    attributeFilter: ["hidden", "class", "data-skin-layout", "data-reflow-show"],
  });
  addEventListener("resize", schedule);
  return () => {
    observer.disconnect();
    removeEventListener("resize", schedule);
    if (frame !== 0) cancelAnimationFrame(frame);
    frame = 0;
  };
}
