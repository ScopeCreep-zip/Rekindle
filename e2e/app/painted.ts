// Whether a part is seen, by the owner's rule: hiding it changes the pixels
// where it sits. A box in the DOM is not proof (a part can be laid out yet
// unpainted, covered, or fully transparent over a transparent window), and
// neither is elementFromPoint. Two screenshots of the window `b` is on, one
// with the part as drawn and one with it `visibility: hidden`, compared
// inside the part's box. The part is restored before this returns.

import type { Browser } from "webdriverio";
import { decodePng } from "./png.ts";

export interface Painted {
  /** Pixels inside the part's box that differ once it is hidden. */
  changed: number;
  /** Pixels inside the part's box, in screenshot pixels. */
  total: number;
  /** The part's box in CSS pixels: left, top, right, bottom. */
  box: number[];
}

function samePixel(a: Uint8Array, b: Uint8Array, i: number): boolean {
  return a[i] === b[i] && a[i + 1] === b[i + 1] && a[i + 2] === b[i + 2] && a[i + 3] === b[i + 3];
}

/** A difference attributable to visibility, with stable controls when supplied. */
export function pixelChanged(
  shown: Uint8Array,
  hidden: Uint8Array,
  i: number,
  repeat?: { shown: Uint8Array; hidden: Uint8Array }
): boolean {
  return (
    !samePixel(shown, hidden, i) &&
    (!repeat || (samePixel(shown, repeat.shown, i) && samePixel(hidden, repeat.hidden, i)))
  );
}

/** How much of the part shows within its box. Brand checks also control for changing paint. */
export async function painted(b: Browser, selector: string, stable = false): Promise<Painted> {
  const capture = async () => decodePng(Buffer.from(await b.takeScreenshot(), "base64"));
  const box = await b.execute(
    (sel: string, freeze: boolean) => {
      const el = document.querySelector<HTMLElement>(sel);
      if (!el) return null;
      if (freeze) {
        const style = document.createElement("style");
        style.id = "wdio-paint-freeze";
        style.textContent =
          "*, *::before, *::after { animation-play-state: paused !important; transition: none !important; }";
        document.head.append(style);
      }
      const r = el.getBoundingClientRect();
      return {
        bounds: [r.left, r.top, r.right, r.bottom, window.innerWidth],
        visibility: el.style.getPropertyValue("visibility"),
        priority: el.style.getPropertyPriority("visibility"),
      };
    },
    selector,
    stable
  );
  if (!box) throw new Error(`painted: no ${selector}`);
  const visibility = (value: string, priority: string) =>
    b.execute(
      (sel, state, weight) => {
        const part = document.querySelector<HTMLElement>(sel);
        if (!part) throw new Error("paint probe target disappeared");
        part.style.setProperty("visibility", state, weight);
      },
      selector,
      value,
      priority
    );
  let shown: Awaited<ReturnType<typeof capture>>;
  let hidden: Awaited<ReturnType<typeof capture>>;
  let repeat: { shown: Uint8Array; hidden: Uint8Array } | undefined;
  try {
    shown = await capture();
    await visibility("hidden", "important");
    hidden = await capture();
    if (stable) {
      const hiddenAgain = await capture();
      await visibility(box.visibility, box.priority);
      const shownAgain = await capture();
      if (
        [hidden, shownAgain, hiddenAgain].some(
          (image) => image.width !== shown.width || image.height !== shown.height
        )
      )
        throw new Error("paint probe window resized during capture");
      repeat = { shown: shownAgain.data, hidden: hiddenAgain.data };
    }
  } finally {
    await b.execute(
      (sel, state, weight) => {
        document.getElementById("wdio-paint-freeze")?.remove();
        document.querySelector<HTMLElement>(sel)?.style.setProperty("visibility", state, weight);
      },
      selector,
      box.visibility,
      box.priority
    );
  }
  const bounds = box.bounds;
  const scale = shown.width / bounds[4];
  const [x0, y0] = [
    Math.max(0, Math.floor(bounds[0] * scale)),
    Math.max(0, Math.floor(bounds[1] * scale)),
  ];
  const [x1, y1] = [
    Math.min(shown.width, Math.ceil(bounds[2] * scale)),
    Math.min(shown.height, Math.ceil(bounds[3] * scale)),
  ];
  let changed = 0;
  for (let y = y0; y < y1; y++) {
    for (let x = x0; x < x1; x++) {
      const i = (y * shown.width + x) * 4;
      if (pixelChanged(shown.data, hidden.data, i, repeat)) {
        changed += 1;
      }
    }
  }
  return {
    changed,
    total: Math.max(0, x1 - x0) * Math.max(0, y1 - y0),
    box: bounds.slice(0, 4).map(Math.round),
  };
}
