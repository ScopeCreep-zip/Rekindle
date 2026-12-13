import { browser, expect } from "@wdio/globals";
import { press, shown } from "../../../walk/helpers.ts";
import { openSettings } from "../../../walk/nav.ts";
import { type Peer, startFleet, stopFleet } from "../../fleet.ts";
import { authoredHoldFaults } from "../../geometry.ts";
import { createIdentity, newUser, type User } from "../../journeys.ts";
import { applySkin, skinShown } from "../../journeys_skins.ts";
import { floorBelowMin, wearFirstBuiltin } from "../../pack-roles.ts";
import { budgetDrift, budgetFaults, floorClipFaults, showBudgetPage } from "../../reflow_budget.ts";
import { compactFindings } from "../../reflow_faults.ts";
import { shot } from "../../shots.ts";
import { openSkinWindows, type SkinWindow } from "../../skin_windows.ts";
import { builtinPacks } from "../../skin-pack.ts";
import { befriendFleet } from "../../social.ts";
import {
  nativeWayland,
  servedMode,
  sizeWindow,
  skinLayoutShown,
  type TreeLimits,
  treeLimits,
} from "../../windows.ts";

describe("compact skin layout", function () {
  this.timeout(600_000);
  let peers: Peer[] = [];
  let windows: SkinWindow[] = [];
  const user: User = { ...newUser("reflow-fit"), displayName: "Ari" };

  before(async () => {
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
    const worn = await treeLimits(browser);
    if (!worn) throw new Error("the community window has no skin tree");
    // Where the worn pack's floor height is its authored minimum (its reflow
    // is not usable shorter, `pack_floor`), the window lays authored at that
    // floor, asserted so; the panes are then checked under the first
    // built-in whose served floor height is below its served minimum.
    if (worn.floor.height >= worn.min.height) {
      await sizeWindow(browser, worn.floor);
      await skinLayoutShown(browser, "authored", "community at its floor, its authored minimum");
    }
    const { limits } = await wearFirstBuiltin(
      browser,
      user,
      community.handle,
      "community",
      (l) => l.floor.height < l.min.height,
      "a served floor height below its served minimum height"
    );
    await shown(browser, ".community-list .community-item-selected");
    // Wide, but below the pack's minimum height and at least the window's
    // own floor: reflowed.
    await sizeWindow(browser, {
      width: Math.max(777, limits.floor.width),
      height: Math.max(limits.floor.height, limits.min.height - 40),
    });
    await skinLayoutShown(browser, "reflowed", "community at 777 px, below its minimum height");
    const drawsFrame = await browser.execute(() =>
      Array.from(document.querySelectorAll(".skin-reflow > .skin-frame > i")).some(
        (tile) =>
          tile.checkVisibility() &&
          [getComputedStyle(tile), getComputedStyle(tile, "::after")].some(
            (style) => style.backgroundImage !== "none"
          )
      )
    );
    expect(drawsFrame).toBe(true);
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

  /** The reflowed checks in the window `browser` is in, laid reflowed at viewport `size`. */
  async function reflowedChecks(
    window: SkinWindow,
    size: { width: number; height: number },
    name = window.label
  ) {
    expect(await reflowedFaults(window, size, name)).toEqual([]);
  }

  /** What the reflowed checks find in the window `browser` is in, each named. */
  async function reflowedFaults(
    window: SkinWindow,
    size: { width: number; height: number },
    name = window.label
  ): Promise<string[]> {
    // A page that cannot be shown is a misfit of its own; the window's other
    // checks would read the wrong page.
    try {
      await showBudgetPage(browser);
    } catch (e) {
      return [e instanceof Error ? e.message : String(e)];
    }
    const faults = await compactFindings(browser);
    await shot(`${name}-compact`);
    // The Host decides the floor from its budget of the flow's rows
    // (`reflow_rows`); the laid body matches it at the floor width. Read
    // and logged before the compact faults are asserted, so a window whose
    // flow overflows its body says which row outgrew the budget (Linux #83:
    // Symbiosis's buddy list failed on its faults and logged no budget).
    const drift = await budgetDrift(browser);
    if (drift) console.log(`[reflow-fit] ${name} budget ${JSON.stringify(drift)}`);
    const found = [...faults];
    if (!nativeWayland(browser)) {
      if (!drift) throw new Error(`${window.label}: no Host budget at ${size.width}`);
      const exactContent = window.label === "group-chat" || window.label === "buddy-list";
      found.push(...budgetFaults(drift, exactContent), ...(await floorClipFaults(browser)));
    }
    return found;
  }

  /**
   * The authored layout at the window's size, on each page its tabs show:
   * every finding of `authoredHoldFaults`, named by page.
   */
  async function authoredPageFaults(name: string): Promise<string[]> {
    const found: string[] = [];
    const tabs = (await browser.execute(() =>
      Array.from(document.querySelectorAll('.app-frame [data-skin-role^="tab:"]'))
        .filter((e) => e.checkVisibility())
        .map((e) => e.getAttribute("data-skin-role") ?? "")
    )) as string[];
    for (const role of tabs.length > 0 ? tabs : [""]) {
      const view = role.slice("tab:".length);
      if (role) {
        await press(browser, await browser.$(`.app-frame [data-skin-role="${role}"]`));
        await shown(browser, `.app-frame [data-skin-role="view:${view}"]`);
      }
      await shot(`${name}-authored${view ? `-${view}` : ""}`);
      for (const f of await authoredHoldFaults(browser, ".app-frame"))
        found.push(`${view || "its page"}: ${f}`);
    }
    return found;
  }

  /**
   * What the buddy list `buddy` (the window `browser` is in) shows wrong at
   * its served floor, each named: laid reflowed and fitting its budget where
   * the floor is below its minimum, laid authored and holding every page
   * where the Host serves the minimum itself (ADR 0024).
   */
  async function floorFaults(
    buddy: SkinWindow,
    limits: TreeLimits,
    name: string,
    packName: string
  ): Promise<string[]> {
    await sizeWindow(browser, limits.floor);
    const reflows = floorBelowMin(limits);
    try {
      await skinLayoutShown(
        browser,
        reflows ? "reflowed" : "authored",
        `${packName} at its buddy-list floor`
      );
    } catch (e) {
      return [e instanceof Error ? e.message : String(e)];
    }
    if (!reflows) return authoredPageFaults(name);
    const size = await viewport();
    const found: string[] = [];
    if (size.width !== limits.floor.width || size.height !== limits.floor.height)
      found.push(
        `laid ${size.width}x${size.height}, floor ${limits.floor.width}x${limits.floor.height}`
      );
    found.push(...(await reflowedFaults(buddy, size, name)));
    return found;
  }

  /** The window's viewport now. */
  async function viewport(): Promise<{ width: number; height: number }> {
    return (await browser.execute(() => ({
      width: globalThis.innerWidth,
      height: globalThis.innerHeight,
    }))) as { width: number; height: number };
  }

  it("lays each window as its size asks, and a reflowed window's controls fit", async () => {
    let laid = 0;
    const reflowed = new Set<string>();
    const authoredAtFloor: SkinWindow[] = [];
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
      // else the window lays authored there, asserted so.
      if (!nativeWayland(browser)) await sizeWindow(browser, limits.floor);
      // The layout the window's size asks for (ADR 0024), on every display.
      const size = await viewport();
      const mode = await servedMode(browser, size);
      if (!mode) throw new Error(`${window.label} serves no skin tree`);
      await skinLayoutShown(browser, mode.want, `${window.label}: ${mode.why}`);
      laid++;
      if (mode.want !== "reflowed") {
        console.log(
          `[reflow-fit] ${window.label}: ${size.width}x${size.height} lays authored (${mode.why})`
        );
        if (!floorBelowMin(limits)) authoredAtFloor.push(window);
        continue;
      }
      reflowed.add(window.label);
      await reflowedChecks(window, size);
    }
    expect(laid).toBe(windows.length);
    if (nativeWayland(browser)) return;
    // Each window whose worn pack holds it authored at its floor is checked
    // reflowed under the first built-in whose served floor for it is below
    // its served minimum; none is a named failure.
    for (const window of authoredAtFloor) {
      const { limits } = await wearFirstBuiltin(browser, user, window.handle, window.label);
      if (window.label === "community") {
        await shown(browser, ".community-list .community-item-selected");
      }
      await sizeWindow(browser, limits.floor);
      await skinLayoutShown(browser, "reflowed", `${window.label} at its floor, below its minimum`);
      reflowed.add(window.label);
      await reflowedChecks(window, await viewport());
    }
    // Where the spec sizes windows, every window was checked reflowed.
    // Nothing passes unchecked.
    expect([...reflowed].sort()).toEqual(windows.map((w) => w.label).sort());
  });

  it("fits every built-in buddy list at its served floor", async () => {
    if (nativeWayland(browser)) {
      console.log("[reflow-fit] native Wayland: buddy-list floors are checked on X11");
      return;
    }
    const buddy = windows.find((w) => w.label === "buddy-list");
    if (!buddy) throw new Error("no buddy list");
    await openSettings(browser, "Appearance");
    // Every pack is checked and every misfit named before the case fails,
    // so one run reports each pack whose floor does not fit.
    const misfits: string[] = [];
    for (const pack of builtinPacks()) {
      const href = await applySkin(browser, user, pack.name);
      await browser.switchToWindow(buddy.handle);
      await skinShown(browser, href);
      const limits = await treeLimits(browser);
      if (!limits) throw new Error(`${pack.name}: no buddy-list tree`);
      for (const f of await floorFaults(buddy, limits, `${pack.file}-buddy-list`, pack.name))
        misfits.push(`${pack.file}: ${f}`);
    }
    expect(misfits).toEqual([]);
  });
});
