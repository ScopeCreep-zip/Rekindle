// The art faults a skin's served window can show: a frame tile under the
// Rekindle mark, a frame tile repeating the tree's art, and two painted nodes
// drawing the same art in the same place (plan SKC4c,
// `specs/solo/skin-resize-tiles.e2e.ts`).

import { browser } from "@wdio/globals";
import type { Rgba } from "./png.ts";

/**
 * The boxes the Host serves the Rekindle mark in (the brand pass replaces each
 * Xfire logo node's art with the mark, `skin_tree/brand.rs`), and every
 * displayed frame tile drawn inside one: no Xfire brand anywhere the user can
 * see it, so nothing of the pack's own may sit under the mark where its glyph
 * is transparent. A tile inside a mark's box exists only to paint that box (a
 * full-window ground merely passes under it and is not inside), so any is a
 * fault.
 */
export async function frameUnderBrand(): Promise<{
  marks: { node: string; box: number[] }[];
  under: string[];
}> {
  return (await browser.execute(() => {
    const shown = (el: Element) => {
      const st = getComputedStyle(el);
      const r = el.getBoundingClientRect();
      return st.display !== "none" && st.visibility !== "hidden" && r.width > 0 && r.height > 0;
    };
    // Each mark names only its own node (the nearest skin node holding the
    // SVG), never the layout ancestors that contain it.
    // The mark's own cover (the glyph wrapper the brand pass lays over the
    // pack's logo art, skin-tree.css's .skin-node-glyph[data-cover]), named
    // by its nearest skin node; opaque brand labels elsewhere cannot leak.
    const marks = Array.from(
      document.querySelectorAll<HTMLElement>(".skin-tree .skin-node-glyph[data-cover]")
    )
      .filter(
        (cover) =>
          cover.querySelector(":scope > svg.skin-node-glyph-brand") !== null && shown(cover)
      )
      .map((cover) => ({ el: cover, owner: cover.closest<HTMLElement>("[data-skin-node]") }))
      .filter((m): m is { el: HTMLElement; owner: HTMLElement } => m.owner !== null)
      .map((m) => ({
        node: m.owner.getAttribute("data-skin-node") ?? "",
        r: m.el.getBoundingClientRect(),
      }));
    const under: string[] = [];
    Array.from(document.querySelectorAll<HTMLElement>(".skin-frame > i")).forEach((tile, slot) => {
      if (!shown(tile) || getComputedStyle(tile).backgroundImage === "none") return;
      const t = tile.getBoundingClientRect();
      for (const m of marks) {
        const inside =
          t.left >= m.r.left - 1 &&
          t.right <= m.r.right + 1 &&
          t.top >= m.r.top - 1 &&
          t.bottom <= m.r.bottom + 1;
        if (inside) {
          under.push(
            `frame slot ${slot + 1} (${Math.round(t.width)}x${Math.round(t.height)}) under the mark of ${m.node}`
          );
          return;
        }
      }
    });
    return {
      marks: marks.map((m) => ({
        node: m.node,
        box: [
          Math.round(m.r.left),
          Math.round(m.r.top),
          Math.round(m.r.width),
          Math.round(m.r.height),
        ],
      })),
      under,
    };
  })) as { marks: { node: string; box: number[] }[]; under: string[] };
}

/**
 * `img` cut to the CSS box `[x, y, w, h]` at device `scale`, each edge rounded
 * and clamped to the image, for a reviewed shot; null when the box lies
 * wholly outside the image.
 */
export function cropBox(img: Rgba, box: number[], scale: number): Rgba | null {
  const clamp = (v: number, hi: number) => Math.min(Math.max(Math.round(v), 0), hi);
  const [x, y, w, h] = box;
  const x0 = clamp(x * scale, img.width);
  const y0 = clamp(y * scale, img.height);
  const x1 = clamp((x + w) * scale, img.width);
  const y1 = clamp((y + h) * scale, img.height);
  if (x1 <= x0 || y1 <= y0) return null;
  const cw = x1 - x0;
  const ch = y1 - y0;
  const data = new Uint8Array(cw * ch * 4);
  for (let row = 0; row < ch; row++) {
    const from = ((y0 + row) * img.width + x0) * 4;
    data.set(img.data.subarray(from, from + cw * 4), row * cw * 4);
  }
  return { width: cw, height: ch, data };
}

/**
 * Frame tiles of a row the tree also paints. The Host serves each image at its
 * content hash (`regions::css::href`, `{base}/{blake3}.{ext}`) and frame slots
 * carry no source name, so the same art is the same URL: a displayed frame
 * tile whose background is an image a painted tree node (or its `::before` /
 * `::after` layer) draws, over an overlapping box, repeats that row. A row's
 * tiles share one band (top and height), and a row's pieces need not all be
 * byte-identical to the tree's (Total Chaos's left cap is the uncropped
 * 75x52 where the tree draws a 74x52 crop), so every displayed tile in a band
 * holding such a tile is reported: the whole row is painted twice.
 */
export async function frameRepeatsTreeArt(): Promise<string[]> {
  return (await browser.execute(() => {
    const urls = (bg: string) => Array.from(bg.matchAll(/url\("?([^")]+)"?\)/g), (m) => m[1]);
    const shown = (el: HTMLElement) => {
      const st = getComputedStyle(el);
      const r = el.getBoundingClientRect();
      return st.display !== "none" && st.visibility !== "hidden" && r.width > 0 && r.height > 0;
    };
    // A node's painted layers: its own background over its box, and each
    // generated ::before/::after that is laid (content and display set) over
    // the box its insets give it inside the node.
    type Box = { left: number; top: number; right: number; bottom: number };
    const px = (v: string) => (v.endsWith("px") ? Number.parseFloat(v) : Number.NaN);
    // One axis of an absolutely placed layer inside [lo, hi]: its start and
    // end insets and its size, each applied when set.
    const axis = (
      lo: number,
      hi: number,
      start: number,
      end: number,
      size: number
    ): [number, number] => {
      let a = Number.isNaN(start) ? lo : lo + start;
      let b = Number.isNaN(end) ? hi : hi - end;
      if (!Number.isNaN(size)) {
        if (!Number.isNaN(start)) b = a + size;
        else if (!Number.isNaN(end)) a = b - size;
      }
      return [a, b];
    };
    const pseudoLayer = (
      el: HTMLElement,
      r: DOMRect,
      pseudo: string
    ): { urls: string[]; rect: Box } | null => {
      const ps = getComputedStyle(el, pseudo);
      if (ps.content === "none" || ps.content === "normal" || ps.display === "none") return null;
      if (ps.position !== "absolute" && ps.position !== "fixed")
        return { urls: urls(ps.backgroundImage), rect: r as Box };
      const [left, right] = axis(r.left, r.right, px(ps.left), px(ps.right), px(ps.width));
      const [top, bottom] = axis(r.top, r.bottom, px(ps.top), px(ps.bottom), px(ps.height));
      return { urls: urls(ps.backgroundImage), rect: { left, top, right, bottom } };
    };
    const layers = (el: HTMLElement): { urls: string[]; rect: Box }[] => {
      const r = el.getBoundingClientRect();
      const out = [
        { urls: urls(getComputedStyle(el).backgroundImage), rect: r as Box },
        pseudoLayer(el, r, "::before"),
        pseudoLayer(el, r, "::after"),
      ];
      return out.filter(
        (x): x is { urls: string[]; rect: Box } =>
          x !== null &&
          x.urls.length > 0 &&
          x.rect.right > x.rect.left &&
          x.rect.bottom > x.rect.top
      );
    };
    const overlap = (a: Box, b: Box) =>
      Math.min(a.right, b.right) > Math.max(a.left, b.left) &&
      Math.min(a.bottom, b.bottom) > Math.max(a.top, b.top);
    const nodes = Array.from(document.querySelectorAll<HTMLElement>(".skin-tree [data-skin-node]"))
      .filter(shown)
      .map((el) => ({
        node: el.getAttribute("data-skin-node") ?? "",
        layers: layers(el),
      }))
      .filter((n) => n.layers.length > 0);
    const tiles = Array.from(document.querySelectorAll<HTMLElement>(".skin-frame > i"))
      .map((el, i) => ({ slot: i + 1, el }))
      .filter((t) => shown(t.el))
      .map((t) => ({
        slot: t.slot,
        art: urls(getComputedStyle(t.el).backgroundImage),
        rect: t.el.getBoundingClientRect(),
      }))
      .filter((t) => t.art.length > 0);
    const hash = (u: string) =>
      (/([0-9a-f]{8})[0-9a-f]*\.(?:png|gif)$/.exec(u) ?? [])[1] ?? u.slice(-12);
    const band = (r: DOMRect) => `${Math.round(r.top)}:${Math.round(r.height)}`;
    const repeated = new Map<string, string>();
    for (const t of tiles) {
      for (const n of nodes) {
        const same = n.layers.some(
          (layer) => t.art.some((u) => layer.urls.includes(u)) && overlap(t.rect, layer.rect)
        );
        if (same) {
          repeated.set(band(t.rect), n.node);
          break;
        }
      }
    }
    return tiles
      .filter((t) => repeated.has(band(t.rect)))
      .map(
        (t) =>
          `frame slot ${t.slot} (${hash(t.art[0])}, band ${band(t.rect)}) repeats ${repeated.get(band(t.rect))}`
      );
  })) as string[];
}

/** Pairs of painted skin nodes drawing the same art in the same place. */
export async function doubledArt(): Promise<string[]> {
  return (await browser.execute(() => {
    const painted = Array.from(
      document.querySelectorAll<HTMLElement>(".skin-tree [data-skin-node]")
    )
      .map((el) => {
        const st = getComputedStyle(el);
        const r = el.getBoundingClientRect();
        return {
          node: el.getAttribute("data-skin-node") ?? "",
          art: st.backgroundImage,
          shown:
            st.display !== "none" && st.visibility !== "hidden" && el.closest("[hidden]") === null,
          box: [r.left, r.top, r.width, r.height].map((v) => Math.round(v)).join(","),
          r,
        };
      })
      .filter((p) => p.shown && p.art !== "none" && p.r.width > 0 && p.r.height > 0);
    const out: string[] = [];
    for (let i = 0; i < painted.length; i++) {
      for (let j = i + 1; j < painted.length; j++) {
        const a = painted[i];
        const b = painted[j];
        // The same image over the same absolute box: relative positions are
        // not compared (one CSS position over two boxes paints two phases).
        if (a.art === b.art && a.box === b.box)
          out.push(
            `${a.node} over ${b.node} (${Math.round(a.r.width)}x${Math.round(a.r.height)} px)`
          );
      }
    }
    return out;
  })) as string[];
}
