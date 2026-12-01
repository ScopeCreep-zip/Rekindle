import { browser, expect } from "@wdio/globals";
import { shown } from "../../../walk/helpers.ts";
import { type Peer, peerSendDm, startFleet, stopFleet } from "../../fleet.ts";
import { createIdentity, newUser } from "../../journeys.ts";
import { painted } from "../../painted.ts";
import { shot } from "../../shots.ts";
import { openSkinWindows, type SkinWindow } from "../../skin_windows.ts";
import { befriendFleet } from "../../social.ts";
import { nativeWayland, sizeWindow, skinLayoutShown, treeLimits } from "../../windows.ts";

describe("compact skin layout", function () {
  this.timeout(600_000);
  let peers: Peer[] = [];
  let windows: SkinWindow[] = [];
  let publicKey = "";

  before(async () => {
    const user = { ...newUser("reflow-fit"), displayName: "Ari" };
    await createIdentity(browser, user);
    peers = await startFleet(["Cara", "Dan"]);
    publicKey = await befriendFleet(browser, user, peers);
    windows = await openSkinWindows(browser, user, {
      group: "Reflow group",
      community: "Reflow community",
    });
  });

  after(async () => {
    await stopFleet(peers);
  });

  it("paints a full message line in Symbiosis at 407×301", async function () {
    if (nativeWayland(browser)) this.skip();
    const chat = windows.find((window) => window.label === "chat");
    if (!chat) throw new Error("No direct chat window");
    await browser.switchToWindow(chat.handle);
    await peerSendDm(peers[0], publicKey, "A message in the short chat window");
    const body = ".chat-message-body";
    await shown(browser, body);
    await sizeWindow(browser, { width: 407, height: 301 });
    await shot("symbiosis-chat-407x301");
    const lineFits = await browser.execute((selector) => {
      const message = document.querySelector(selector);
      const pane = message?.closest(".chat-message-area")?.getBoundingClientRect();
      if (!message || !pane) return false;
      const range = document.createRange();
      range.selectNodeContents(message);
      const line = range.getBoundingClientRect();
      return (
        line.height > 0 &&
        line.top >= Math.max(0, pane.top) &&
        line.bottom <= Math.min(pane.bottom, innerHeight)
      );
    }, body);
    expect(lineFits).toBe(true);
    expect((await painted(browser, body)).changed).toBeGreaterThan(20);
  });

  it("keeps the frame and native composer usable at small allocations", async () => {
    for (const window of windows) {
      await browser.switchToWindow(window.handle);
      if (window.label === "community") {
        await shown(browser, ".community-list .community-item-selected");
      }
      const limits = await treeLimits(browser);
      if (!limits) throw new Error(`${window.label} has no skin tree`);
      if (!nativeWayland(browser)) {
        await sizeWindow(browser, { width: Math.min(220, limits.min.width - 1), height: 320 });
        await skinLayoutShown(browser, "reflowed", window.label);
      }

      const tree = await shown(browser, ":is(.skin-tree, .skin-reflow)");
      if (!(await tree.getAttribute("class"))?.includes("skin-reflow")) continue;
      const faults = await browser.execute(() => {
        const root = document.querySelector<HTMLElement>(".skin-reflow");
        if (!root) return ["Missing compact layout"];
        const result: string[] = [];
        if (getComputedStyle(root).borderTopWidth !== "1px") result.push("Missing frame edge");
        if (root.querySelector("[data-reflow-show=none]")) result.push("Rendered decorative nodes");
        const rows = root.querySelectorAll(".group-chat-header, .chat-peer-status");
        const overflow = [root, ...rows].filter(
          (element) => element.scrollWidth > element.clientWidth + 1
        );
        result.push(...overflow.map((element) => `Horizontal overflow in ${element.className}`));
        const icons = Array.from(root.querySelectorAll("[data-reflow-art]"));
        if (
          icons.some((icon) => {
            const style = getComputedStyle(icon);
            const width = Number.parseFloat(style.getPropertyValue("--reflow-art-w"));
            const height = Number.parseFloat(style.getPropertyValue("--reflow-art-h"));
            return Math.max(width, height) > 48;
          })
        )
          result.push("Oversized icon");

        const send = root.querySelector(".message-input-send-label");
        if (!send) return result;
        const text = document.createRange();
        text.selectNodeContents(send);
        if (text.getClientRects().length !== 1 || getComputedStyle(send).clipPath !== "none") {
          result.push("Send label is clipped or wraps");
        }
        return result;
      });
      await shot(`${window.label}-compact`);
      expect(faults).toEqual([]);
    }
  });
});
