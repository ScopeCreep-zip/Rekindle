/**
 * Where the toast stack sits (Linux critique: the join-withdrawn and
 * "Joined community!" toasts covered the buddy list's Enter/Delete bar and
 * Create Room, and ran to the frame edge). Pure geometry, so the unit suite
 * runs it (`scripts/tests/toast-place.mjs`); `toast_dom.ts` reads the boxes
 * from the window by role.
 *
 * The stack takes a full-width band of a body region (the skin's content
 * area, by its served role) that no control crosses: the lowest band that
 * holds the whole stack, else the tallest band that holds one toast, the
 * stack then scrolling inside it. A band is looked for in each region in
 * order, first clear of every control; then clear of the strong ones only
 * (buttons, action bars: list rows, which scroll, may pass under it); and
 * only when no region has any such band, over the first region's foot.
 */

/** A box in CSS px, viewport coordinates. */
export interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}

/** A control the stack keeps clear of. A weak one (a list row) is given up
 *  only when no band clear of it is left. */
export interface ControlBox extends Box {
  weak?: boolean;
}

/** The stack's size needs. */
export interface ToastNeed {
  /** The whole stack's height at the band's width. */
  height: number;
  /** One toast's height: the least band worth taking. */
  minHeight: number;
  /** Kept clear inside the region's edges. */
  inset: number;
}

/** Where the stack goes: its box (its height a cap; the stack scrolls past
 *  it), which region holds it, and what it is clear of. */
export interface ToastPlace {
  box: Box;
  region: number;
  clear: "all" | "strong" | "none";
}

/** Whether two boxes share any area (touching edges do not). */
function intersects(a: Box, b: Box): boolean {
  return (
    a.left < b.left + b.width &&
    b.left < a.left + a.width &&
    a.top < b.top + b.height &&
    b.top < a.top + a.height
  );
}

/** `b` shrunk by `by` on every side, never below zero size. */
function inset(b: Box, by: number): Box {
  return {
    left: b.left + by,
    top: b.top + by,
    width: Math.max(0, b.width - 2 * by),
    height: Math.max(0, b.height - 2 * by),
  };
}

/** The vertical spans of `area` no control crosses, top to bottom. */
function freeBands(area: Box, controls: Box[]): Array<[number, number]> {
  const blocked = controls
    .filter((c) => intersects(c, area))
    .map((c): [number, number] => [
      Math.max(area.top, c.top),
      Math.min(area.top + area.height, c.top + c.height),
    ])
    .sort((a, b) => a[0] - b[0]);
  const bands: Array<[number, number]> = [];
  let y = area.top;
  for (const [top, bottom] of blocked) {
    if (top > y) bands.push([y, top]);
    y = Math.max(y, bottom);
  }
  const end = area.top + area.height;
  if (end > y) bands.push([y, end]);
  return bands;
}

/** The band of `area` the stack takes among `controls`, else null. */
function bandIn(area: Box, controls: Box[], need: ToastNeed): Box | null {
  if (area.width <= 0 || area.height <= 0) return null;
  const bands = freeBands(area, controls);
  const whole = bands.filter(([t, b]) => b - t >= need.height);
  const at = (top: number, height: number): Box => ({
    left: area.left,
    top,
    width: area.width,
    height,
  });
  // The lowest band holding the whole stack, sat on its foot: nearest the
  // window's action bar, above it.
  const low = whole[whole.length - 1];
  if (low) return at(low[1] - need.height, need.height);
  // Else the tallest band holding one toast; the stack scrolls inside it.
  let best: [number, number] | undefined;
  for (const band of bands)
    if (band[1] - band[0] >= need.minHeight && (!best || band[1] - band[0] > best[1] - best[0]))
      best = band;
  return best ? at(best[0], best[1] - best[0]) : null;
}

/**
 * Where the stack goes in the first of `regions` (in order) with a band
 * clear of every control, else clear of the strong ones; else over the
 * first region's foot. Null only when there is no region to hold it.
 */
export function placeToast(
  regions: Box[],
  controls: ControlBox[],
  need: ToastNeed
): ToastPlace | null {
  const areas = regions.map((r) => inset(r, need.inset));
  const strong = controls.filter((c) => !c.weak);
  for (const [clear, set] of [
    ["all", controls],
    ["strong", strong],
  ] as const) {
    for (const [region, area] of areas.entries()) {
      const box = bandIn(area, set, need);
      if (box) return { box, region, clear };
    }
  }
  const first = areas[0];
  if (!first || first.width <= 0 || first.height <= 0) return null;
  const height = Math.min(first.height, need.height);
  return {
    box: { left: first.left, top: first.top + first.height - height, width: first.width, height },
    region: 0,
    clear: "none",
  };
}
