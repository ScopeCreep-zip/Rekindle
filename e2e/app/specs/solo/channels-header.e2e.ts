// Linux #83 (states, finding 4): "CHANNELS" showed twice in the community
// view, the sidebar's section title and a second header over the channels
// outside any category. A new community (its channels uncategorised) draws
// the word once, and its channel rows are still listed under it.

import { browser, expect } from "@wdio/globals";
import { NET_WAIT_MS, shown } from "../../../walk/helpers.ts";
import {
  createCommunity,
  createIdentity,
  newUser,
  openCommunity,
  type User,
} from "../../journeys.ts";
import { shot } from "../../shots.ts";

const COMMUNITY = "One Header";

describe("the community view names its channel list once (Linux #83)", function () {
  this.timeout(600_000);
  const me: User = { ...newUser("chhead"), displayName: "Ari" };

  it("one visible Channels header, channel rows under it", async () => {
    await createIdentity(browser, me);
    await createCommunity(browser, me, COMMUNITY);
    await openCommunity(browser, COMMUNITY);
    await shown(browser, ".channel-list .channel-item", NET_WAIT_MS);
    const got = (await browser.execute(() => {
      const visible = (e: HTMLElement) => {
        const r = e.getBoundingClientRect();
        return r.width > 0 && r.height > 0 && getComputedStyle(e).visibility !== "hidden";
      };
      const headers = Array.from(document.querySelectorAll<HTMLElement>("body *")).filter(
        (e) =>
          visible(e) &&
          Array.from(e.childNodes).some(
            (n) =>
              n.nodeType === Node.TEXT_NODE && n.textContent?.trim().toLowerCase() === "channels"
          )
      );
      return {
        headers: headers.map((e) => `${e.tagName.toLowerCase()}.${e.className}`),
        rows: document.querySelectorAll(".channel-list .channel-item").length,
      };
    })) as { headers: string[]; rows: number };
    await shot("channels-header");
    console.log(`[chhead] ${JSON.stringify(got)}`);
    expect(got.headers.length).toBe(1);
    expect(got.rows).toBeGreaterThan(0);
  });
});
