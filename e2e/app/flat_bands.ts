// A thin band of one flat colour the shell paints between two regions the
// pack draws (Linux critique H09: grey bars at y66-70 in a pack's windows,
// between its menubar and its chat area). Found by pixels, attributed by
// pixels: every run of 2 to 8 CSS rows whose longest flat run of one colour
// spans half the window or more is a candidate; the shell's own content (what
// the window mounts into the pack's slots and views, never a pack node) is
// hidden for one screenshot, and a candidate whose pixels change then is the
// shell's colour. It is a fault when the rows just above and just below it
// do not change: the pack draws both sides and the shell drew a bar between.

import type { Browser } from "webdriverio";
import { decodePng, type Rgba } from "./png.ts";

/** Two pixels are one colour when no channel differs by more than this. */
const FLAT = 2;
/** A band's height in CSS px: a 1 px line is a rule, past 8 px it is a region. */
const MIN_ROWS = 2;
const MAX_ROWS = 8;

interface Run {
  x0: number;
  x1: number;
  colour: number[];
}

function same(a: Uint8Array, i: number, c: number[]): boolean {
  return (
    Math.abs(a[i] - c[0]) <= FLAT &&
    Math.abs(a[i + 1] - c[1]) <= FLAT &&
    Math.abs(a[i + 2] - c[2]) <= FLAT
  );
}

/** Row `y`'s longest run of one colour, in device px. */
function longestRun(img: Rgba, y: number): Run {
  let best: Run = { x0: 0, x1: 0, colour: [0, 0, 0] };
  let x0 = 0;
  for (let x = 1; x <= img.width; x++) {
    const start = (y * img.width + x0) * 4;
    const c = [img.data[start], img.data[start + 1], img.data[start + 2]];
    if (x < img.width && same(img.data, (y * img.width + x) * 4, c)) continue;
    if (x - x0 > best.x1 - best.x0) best = { x0, x1: x, colour: c };
    x0 = x;
  }
  return best;
}

/** Bands of rows whose long runs share one colour and overlap, in device px. */
function candidates(
  img: Rgba,
  scale: number
): { y0: number; y1: number; x0: number; x1: number; colour: number[] }[] {
  const out: { y0: number; y1: number; x0: number; x1: number; colour: number[] }[] = [];
  const runs = Array.from({ length: img.height }, (_, y) => longestRun(img, y));
  const long = (r: Run) => r.x1 - r.x0 >= img.width / 2;
  for (let y = 0; y < img.height; ) {
    const r = runs[y];
    if (!long(r)) {
      y++;
      continue;
    }
    let end = y + 1;
    let [x0, x1] = [r.x0, r.x1];
    while (end < img.height) {
      const n = runs[end];
      const c = new Uint8Array(n.colour);
      if (
        !long(n) ||
        !same(c, 0, r.colour) ||
        Math.min(x1, n.x1) - Math.max(x0, n.x0) < img.width / 2
      )
        break;
      [x0, x1] = [Math.max(x0, n.x0), Math.min(x1, n.x1)];
      end++;
    }
    const rows = (end - y) / scale;
    if (rows >= MIN_ROWS && rows <= MAX_ROWS && y > 0 && end < img.height)
      out.push({ y0: y, y1: end, x0, x1, colour: r.colour });
    y = end;
  }
  return out;
}

/** Share of row `y`'s pixels in [x0, x1) that differ between `a` and `b`. */
function changedShare(a: Rgba, b: Rgba, y: number, x0: number, x1: number): number {
  let n = 0;
  for (let x = x0; x < x1; x++) {
    const i = (y * a.width + x) * 4;
    if (
      a.data[i] !== b.data[i] ||
      a.data[i + 1] !== b.data[i + 1] ||
      a.data[i + 2] !== b.data[i + 2]
    )
      n++;
  }
  return n / Math.max(1, x1 - x0);
}

/**
 * The flat bands of shell colour between pack-drawn rows in the current
 * window, each as `y<top>-<bottom> rgb(...)` in CSS px.
 */
export async function shellBands(b: Browser): Promise<string[]> {
  const width = (await b.execute(() => innerWidth)) as number;
  const shown = decodePng(Buffer.from(await b.takeScreenshot(), "base64"));
  const scale = shown.width / width;
  const bands = candidates(shown, scale);
  if (bands.length === 0) return [];
  // The shell's content: each non-node child of a pack slot or view, which
  // the window mounts there (the chat's parts, the buddy list's views).
  await b.execute(() => {
    for (const el of Array.from(
      document.querySelectorAll<HTMLElement>(
        '.skin-tree :is([data-skin-role^="slot:"], [data-skin-role="views"], [data-skin-role^="view:"]) > :not([data-skin-node])'
      )
    )) {
      el.setAttribute("data-band-shell", "1");
      el.style.setProperty("visibility", "hidden", "important");
    }
  });
  let bare: Rgba;
  try {
    bare = decodePng(Buffer.from(await b.takeScreenshot(), "base64"));
  } finally {
    await b.execute(() => {
      for (const el of Array.from(document.querySelectorAll<HTMLElement>("[data-band-shell]"))) {
        el.style.removeProperty("visibility");
        el.removeAttribute("data-band-shell");
      }
    });
  }
  const faults: string[] = [];
  for (const band of bands) {
    const mid = Math.floor((band.y0 + band.y1) / 2);
    const shell = changedShare(shown, bare, mid, band.x0, band.x1) > 0.5;
    const above = changedShare(shown, bare, band.y0 - 1, band.x0, band.x1) <= 0.5;
    const below = changedShare(shown, bare, band.y1, band.x0, band.x1) <= 0.5;
    if (shell && above && below)
      faults.push(
        `y${Math.round(band.y0 / scale)}-${Math.round(band.y1 / scale)} x${Math.round(band.x0 / scale)}-${Math.round(band.x1 / scale)} rgb(${band.colour.join(",")}) is the shell's, between pack-drawn rows`
      );
  }
  return faults;
}
