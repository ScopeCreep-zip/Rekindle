import { browser, expect } from "@wdio/globals";
import { shown } from "../../../walk/helpers.ts";
import { type Peer, startFleet, stopFleet } from "../../fleet.ts";
import { createIdentity, newUser } from "../../journeys.ts";
import { budgetDrift, budgetFaults } from "../../reflow_budget.ts";
import { compactFindings } from "../../reflow_faults.ts";
import { shot } from "../../shots.ts";
import { openSkinWindows, type SkinWindow } from "../../skin_windows.ts";
import { befriendFleet } from "../../social.ts";
import {
  nativeWayland,
  servedMode,
  sizeWindow,
  skinLayoutShown,
  treeLimits,
} from "../../windows.ts";

describe("compact skin layout", function () {
  this.timeout(600_000);
  let peers: Peer[] = [];
  let windows: SkinWindow[] = [];

  before(async () => {
    const user = { ...newUser("reflow-fit"), displayName: "Ari" };
    await createIdentity(browser, user);
    peers = await startFleet(["Cara", "Dan"]);
    await befriendFleet(browser, user, peers);
    windows = await openSkinWindows(browser, user, {
      group: "Reflow group",
      community: "Reflow community",
    });
  });

  after(async () => {
    await stopFleet(peers);
  });

  // Linux skc37: the reflowed community window stacked its sidebar, channel
  // and members in one column at 777 x 689. Wide enough for the three, a
  // reflowed community keeps them side by side, down to the window's own
  // floor (`pack_floor`, served as the tree's `floor`).
  it("keeps the community's three panes side by side in a wide reflowed window", async () => {
    if (nativeWayland(browser)) {
      console.log("[reflow-fit] native Wayland: the spec cannot size the window; checked on X11");
      return;
    }
    const community = windows.find((w) => w.label === "community");
    if (!community) throw new Error("no community window");
    await browser.switchToWindow(community.handle);
    await shown(browser, ".community-list .community-item-selected");
    const limits = await treeLimits(browser);
    if (!limits) throw new Error("the community window has no skin tree");
    // Wide, but below the pack's minimum height and at least the window's
    // own floor: reflowed, unless the pack's floor is its authored minimum
    // (its reflow is not usable smaller, `pack_floor`): then it lays
    // authored there, asserted so.
    await sizeWindow(browser, {
      width: Math.max(777, limits.floor.width),
      height: Math.max(limits.floor.height, limits.min.height - 40),
    });
    if (limits.floor.height >= limits.min.height) {
      await skinLayoutShown(browser, "authored", "community at its floor, its authored minimum");
      console.log(
        `[reflow-fit] community: floor ${limits.floor.width}x${limits.floor.height} is the pack's minimum; no reflowed panes to check`
      );
      return;
    }
    await skinLayoutShown(browser, "reflowed", "community at 777 px, below its minimum height");
    const panes = (await browser.execute(() => {
      // The first match that shows: a pane can also be laid, hidden, by
      // another part of the window.
      const box = (sel: string) => {
        const el = Array.from(document.querySelectorAll(`.skin-reflow ${sel}`)).find((e) =>
          e.checkVisibility()
        );
        if (!el) return null;
        const r = el.getBoundingClientRect();
        return { left: Math.round(r.left), right: Math.round(r.right), top: Math.round(r.top) };
      };
      return {
        sidebar: box(".community-sidebar"),
        main: box(".community-main"),
        members: box(".right-panel"),
      };
    })) as Record<string, { left: number; right: number; top: number } | null>;
    await shot("community-wide-reflowed");
    const { sidebar, main, members } = panes;
    const missing = Object.entries(panes)
      .filter(([, box]) => !box)
      .map(([name]) => name);
    expect(missing).toEqual([]);
    if (!sidebar || !main || !members) return;
    // Side by side: one row, left to right.
    expect(sidebar.right).toBeLessThanOrEqual(main.left + 1);
    expect(main.right).toBeLessThanOrEqual(members.left + 1);
    expect(Math.abs(sidebar.top - main.top)).toBeLessThanOrEqual(1);
    expect(Math.abs(members.top - main.top)).toBeLessThanOrEqual(1);
  });

  it("lays each window as its size asks, and a reflowed window's controls fit", async () => {
    let laid = 0;
    let reflowed = 0;
    let expectReflowed = 0;
    for (const window of windows) {
      await browser.switchToWindow(window.handle);
      if (window.label === "community") {
        await shown(browser, ".community-list .community-item-selected");
      }
      const limits = await treeLimits(browser);
      if (!limits) throw new Error(`${window.label} has no skin tree`);
      // Squeezed to the window's own floor (T38: it holds that against any
      // smaller size), where the spec can size the window; native Wayland
      // keeps the size the window holds (xdg-shell). The floor is below the
      // pack's minimum only where its reflow is usable smaller (`pack_floor`);
      // else the window lays authored there.
      const below =
        limits.floor.width < limits.min.width || limits.floor.height < limits.min.height;
      if (below) expectReflowed++;
      if (!nativeWayland(browser)) await sizeWindow(browser, limits.floor);
      // The layout the window's size asks for (ADR 0024), on every display.
      const size = (await browser.execute(() => ({
        width: globalThis.innerWidth,
        height: globalThis.innerHeight,
      }))) as { width: number; height: number };
      const mode = await servedMode(browser, size);
      if (!mode) throw new Error(`${window.label} serves no skin tree`);
      await skinLayoutShown(browser, mode.want, `${window.label}: ${mode.why}`);
      laid++;
      if (mode.want !== "reflowed") {
        console.log(
          `[reflow-fit] ${window.label}: ${size.width}x${size.height} lays authored (${mode.why}); the reflow checks need a size below the minimum`
        );
        continue;
      }
      reflowed++;
      const faults = await compactFindings(browser);
      await shot(`${window.label}-compact`);
      expect(faults).toEqual([]);
      // The Host decides the floor from its budget of the flow's rows
      // (`reflow_rows`); the laid body matches it at the floor width.
      const drift = await budgetDrift(browser);
      if (!nativeWayland(browser)) {
        if (!drift) throw new Error(`${window.label}: no Host budget at ${size.width}`);
        console.log(`[reflow-fit] ${window.label} budget ${JSON.stringify(drift)}`);
        expect(budgetFaults(drift, window.label === "group-chat")).toEqual([]);
      }
    }
    // Every window laid as its size asks; where the spec sizes windows, each
    // whose floor is below its pack's minimum was checked reflowed, and at
    // least one was. Nothing passes unchecked.
    expect(laid).toBe(windows.length);
    if (!nativeWayland(browser)) {
      expect(reflowed).toBe(expectReflowed);
      expect(reflowed).toBeGreaterThan(0);
    }
  });
});
