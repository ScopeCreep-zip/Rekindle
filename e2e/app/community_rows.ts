// The buddy list's community rows, for a failure's text: whether a row is
// listed, and why a listed one is not seen (journeys.ts createCommunity).

import type { Browser } from "webdriverio";
import { byText, NET_WAIT_MS } from "../walk/helpers.ts";

/**
 * Run `create` (the step that adds a community), then wait until the buddy
 * list shows a community row with `want` in it; if it never does, fail
 * saying which case: the row never listed (the Host's list), listed under a
 * hidden view page, or listed but clipped out of its list's box, and how the
 * views moved meanwhile (disabled-reasons on Alloy, skc23: the row listed
 * under a hidden Communities view with Friends shown, after the
 * Communities view had been shown for the create).
 */
export async function communityListed(
  b: Browser,
  want: string,
  create: () => Promise<void>
): Promise<void> {
  await armViewWatch(b);
  await create();
  await byText(b, ".community-item", want, NET_WAIT_MS).catch(async (e: unknown) => {
    throw new Error(
      `${e instanceof Error ? e.message : String(e)}; ${await communityRows(b, want)}; ${await viewWatch(b)}`
    );
  });
}

type Watched = Window & {
  __viewLog?: string[];
  __viewObserver?: MutationObserver;
  __viewInfo?: (...args: unknown[]) => void;
  __viewStart?: number;
};
type Tagged = HTMLElement & { __viewWatch?: true };

/**
 * Record, from now, every view page's `hidden` change (with ms since armed)
 * and tag the skin tree's root, so a failure can tell a view switched back
 * from a tree remounted (a new root, untagged) or a view never shown.
 */
async function armViewWatch(b: Browser): Promise<void> {
  await b.execute(() => {
    const w = window as Watched;
    w.__viewObserver?.disconnect();
    const log: string[] = [];
    w.__viewLog = log;
    const start = performance.now();
    w.__viewStart = start;
    const root = document.querySelector<Tagged>(":is(.skin-tree, .skin-reflow)");
    if (root) root.__viewWatch = true;
    const views = () =>
      Array.from(document.querySelectorAll<HTMLElement>('[data-skin-role^="view:"]:not([hidden])'))
        .map((v) => v.dataset.skinRole)
        .join("+");
    const layout = () =>
      document.querySelector(".app-frame[data-skin-frame]")?.getAttribute("data-skin-layout") ??
      "none";
    log.push(`0ms ${layout()}, shown ${views() || "none"}`);
    // The tree's kept place, as tree_memory logs it (each change and each
    // new root's restore, with its key), in the same timeline.
    if (!w.__viewInfo) {
      w.__viewInfo = console.info.bind(console);
      console.info = (...args: unknown[]) => {
        const text = args.map(String).join(" ");
        if (text.startsWith("[tree-memory]"))
          w.__viewLog?.push(`${Math.round(performance.now() - (w.__viewStart ?? 0))}ms ${text}`);
        w.__viewInfo?.(...args);
      };
    }
    const observer = new MutationObserver(() => {
      const now = `shown ${views() || "none"}`;
      if (!log[log.length - 1]?.endsWith(now))
        log.push(`${Math.round(performance.now() - start)}ms ${now}`);
    });
    observer.observe(document.body, {
      subtree: true,
      childList: true,
      attributes: true,
      attributeFilter: ["hidden"],
    });
    w.__viewObserver = observer;
  });
}

/** What the view watch saw: the views shown over time, and whether the tree root is still the one armed. */
async function viewWatch(b: Browser): Promise<string> {
  return (await b.execute(() => {
    const w = window as Watched;
    w.__viewObserver?.disconnect();
    const root = document.querySelector<Tagged>(":is(.skin-tree, .skin-reflow)");
    const same =
      root?.__viewWatch === true
        ? "the same tree root"
        : root
          ? // A remount, or a layout flip (authored and reflowed draw different roots).
            `a new tree root (now ${document.querySelector(".app-frame[data-skin-frame]")?.getAttribute("data-skin-layout") ?? "none"})`
          : "no tree";
    return `views over time: ${(w.__viewLog ?? []).join(" | ") || "unwatched"}; ${same}`;
  })) as string;
}

/** For a failure's text: every community row with its words and why it is not seen, and the views shown. */
async function communityRows(b: Browser, want: string): Promise<string> {
  return (await b.execute((w: string) => {
    const rows = Array.from(document.querySelectorAll<HTMLElement>(".community-item")).map((r) => {
      const text = (r.textContent ?? "").trim().slice(0, 40);
      const hid = r.closest<HTMLElement>("[hidden]");
      const box = r.getBoundingClientRect();
      let clip = "";
      for (let a = r.parentElement; a; a = a.parentElement) {
        const s = getComputedStyle(a);
        if (s.overflowY === "visible" && s.overflowX === "visible") continue;
        const c = a.getBoundingClientRect();
        if (
          box.bottom <= c.top ||
          box.top >= c.bottom ||
          box.right <= c.left ||
          box.left >= c.right
        ) {
          clip = ` clipped by ${a.className || a.tagName.toLowerCase()} (overflow ${s.overflowY})`;
          break;
        }
      }
      const why = hid
        ? ` under hidden ${hid.dataset.skinNode ?? hid.dataset.skinRole ?? hid.className}`
        : clip;
      return `"${text}" ${Math.round(box.width)}x${Math.round(box.height)}${why}`;
    });
    const views = Array.from(
      document.querySelectorAll<HTMLElement>('[data-skin-role^="view:"]:not([hidden])')
    )
      .map((v) => v.dataset.skinRole)
      .join(", ");
    const listed = rows.some((r) => r.includes(w));
    return `the row is ${listed ? "listed" : "not listed"}; rows: ${rows.join("; ") || "none"}; views shown: ${views || "none (the app's own layout)"}`;
  }, want)) as string;
}
