// Whether a skinned window's titles are seen, by pixels, not by the DOM: a
// chat window's `chatTitle` node draws the conversation's name, and every
// title of a `menuBar` draws its words inside the bar's band. Linux critique
// (skin follow-up): a chat title node drew no name (T18), a buddy list's
// menubar was never drawn (T20), and a chat menubar was an empty black band
// with its titles laid but unseen (T21). Each ink count is `painted`'s
// hide-and-compare inside the title's own box, so words the same colour as
// the band, words clipped away, or words drawn under another node count 0.

import type { Browser } from "webdriverio";
import { painted } from "./painted.ts";

/** Mark the element `sel` finds at index `at`, so `painted` measures exactly it. */
async function probe(b: Browser, sel: string, at: number): Promise<boolean> {
  return (await b.execute(
    (s: string, i: number) => {
      const el = document.querySelectorAll<HTMLElement>(s)[i];
      if (!el) return false;
      el.setAttribute("data-ink-probe", "1");
      return true;
    },
    sel,
    at
  )) as boolean;
}

async function unprobe(b: Browser): Promise<void> {
  await b.execute(() => {
    for (const el of Array.from(document.querySelectorAll("[data-ink-probe]")))
      el.removeAttribute("data-ink-probe");
  });
}

/** Pixels the marked element changes when hidden. */
async function ink(b: Browser): Promise<number> {
  try {
    return (await painted(b, '[data-ink-probe="1"]')).changed;
  } finally {
    await unprobe(b);
  }
}

/**
 * What the chat window's `chatTitle` node gets wrong: no node drawn, words
 * other than the conversation's `name`, words outside the node's box, or
 * words with no ink on screen.
 */
export async function chatTitleFaults(b: Browser, name: string): Promise<string[]> {
  const sel = '.skin-tree [data-skin-role="chatTitle"]';
  const got = (await b.execute((s: string) => {
    const nodes = Array.from(document.querySelectorAll<HTMLElement>(s));
    const at = nodes.findIndex(
      (n) => !n.closest("[hidden]") && n.getBoundingClientRect().width > 0
    );
    const node = nodes[at];
    if (!node) return null;
    const text = node.querySelector<HTMLElement>(":scope > .skin-chat-title");
    const n = node.getBoundingClientRect();
    const t = text?.getBoundingClientRect();
    return {
      at: text
        ? Array.from(document.querySelectorAll(`${s} > .skin-chat-title`)).indexOf(text)
        : -1,
      node: node.dataset.skinNode ?? "?",
      words: (text?.textContent ?? "").trim(),
      inside:
        t !== undefined &&
        t.width > 0 &&
        t.left >= n.left - 1 &&
        t.right <= n.right + 1 &&
        t.top + t.height / 2 >= n.top &&
        t.top + t.height / 2 <= n.bottom,
      box: [n.left, n.top, n.width, n.height].map(Math.round),
    };
  }, sel)) as { at: number; node: string; words: string; inside: boolean; box: number[] } | null;
  if (!got) return ["the pack lays a chatTitle node, but none is drawn"];
  const where = `${got.node} ${JSON.stringify(got.box)}`;
  const faults: string[] = [];
  if (got.words !== name) faults.push(`chat title ${where} says "${got.words}", want "${name}"`);
  if (!got.inside) faults.push(`chat title ${where}: its words lie outside the node's box`);
  if (!(await probe(b, `${sel} > .skin-chat-title`, got.at)))
    return [...faults, `chat title ${where}: no words element`];
  const px = await ink(b);
  if (px === 0) faults.push(`chat title ${where}: its words draw no ink`);
  return faults;
}

/** One served menu title: where it is, what it says, and whether it sits in its bar's band. */
interface MenuTitle {
  node: string;
  words: string;
  /** Its words element's (or, for a bitmap title, its own) index under the probe selector. */
  probe: { sel: string; at: number };
  inBand: boolean;
}

/**
 * What the window's menu bars get wrong: a bar the pack lays (`ids`) that
 * is not drawn (no box), a title the pack lays in a bar (`titleIds`) that no
 * drawn bar serves, and each served title whose words are blank, sit
 * outside the bar's band, or draw no ink. A bitmap title (pack art, no words) is
 * measured by its own art.
 */
export async function menuBandFaults(
  b: Browser,
  ids: string[],
  titleIds: string[]
): Promise<string[]> {
  const LABEL = ".skin-tree .skin-node-label-text";
  const NODE = ".skin-tree [data-skin-node]";
  const got = (await b.execute(
    (barIds: string[], label: string, node: string) => {
      const drawn = (e: Element): boolean =>
        !e.closest("[hidden]") &&
        e.getBoundingClientRect().width > 0 &&
        e.getBoundingClientRect().height > 0;
      const labels = Array.from(document.querySelectorAll<HTMLElement>(label));
      const nodes = Array.from(document.querySelectorAll<HTMLElement>(node));
      const missing: string[] = [];
      const titles: MenuTitle[] = [];
      for (const id of barIds) {
        const bar = Array.from(
          document.querySelectorAll<HTMLElement>(`.skin-tree [data-skin-node="${id}"]`)
        ).find(drawn);
        if (!bar) {
          missing.push(id);
          continue;
        }
        const band = bar.getBoundingClientRect();
        for (const t of Array.from(
          bar.querySelectorAll<HTMLElement>('[data-skin-role="menuTitle"]')
        ).filter((e) => !e.closest("[hidden]"))) {
          const text = t.querySelector<HTMLElement>(
            ":scope > .skin-node-label .skin-node-label-text"
          );
          const bitmap = !text && getComputedStyle(t).backgroundImage.includes("url(");
          const inked = text ?? t;
          const r = inked.getBoundingClientRect();
          const mid = r.top + r.height / 2;
          titles.push({
            node: t.dataset.skinNode ?? "?",
            words: bitmap ? "(bitmap)" : (text?.textContent ?? "").trim(),
            probe: text
              ? { sel: label, at: labels.indexOf(text) }
              : { sel: node, at: nodes.indexOf(t) },
            inBand: r.width > 0 && r.height > 0 && mid >= band.top && mid <= band.bottom,
          });
        }
      }
      return { missing, titles };
    },
    ids,
    LABEL,
    NODE
  )) as { missing: string[]; titles: MenuTitle[] };
  const faults = got.missing.map((id) => `menu bar ${id} is laid by the pack but not drawn`);
  const served = new Set(got.titles.map((t) => t.node));
  for (const id of titleIds)
    if (!served.has(id))
      faults.push(`menu title ${id} is laid by the pack but not served in a drawn bar`);
  for (const t of got.titles) {
    if (t.words === "") faults.push(`menu title ${t.node}: no words`);
    if (!t.inBand) faults.push(`menu title ${t.node}: its words lie outside its bar's band`);
    if (!(await probe(b, t.probe.sel, t.probe.at))) {
      faults.push(`menu title ${t.node}: its words element is gone`);
      continue;
    }
    if ((await ink(b)) === 0)
      faults.push(`menu title ${t.node} ("${t.words}"): no ink in the band`);
  }
  return faults;
}
