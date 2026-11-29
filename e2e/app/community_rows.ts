// The buddy list's community rows, for a failure's text: whether a row is
// listed, and why a listed one is not seen (journeys.ts createCommunity).

import type { Browser } from "webdriverio";
import { byText, NET_WAIT_MS } from "../walk/helpers.ts";

/**
 * Wait until the buddy list shows a community row with `want` in it; if it
 * never does, fail saying which case: the row never listed (the Host's
 * list), listed under a hidden view page, or listed but clipped out of its
 * list's box (disabled-reasons -wl on 724d6fe55, Alloy, once).
 */
export async function communityListed(b: Browser, want: string): Promise<void> {
  await byText(b, ".community-item", want, NET_WAIT_MS).catch(async (e: unknown) => {
    throw new Error(
      `${e instanceof Error ? e.message : String(e)}; ${await communityRows(b, want)}`
    );
  });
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
