// ADR 0024 (dynamic skins) for the buddy list's size. The window's actual
// allocation is the truth: a skin switch never resizes it. Where the window
// meets the pack's served minimum the skin is laid authored; below it, the
// same skin reflowed; above its served maximum, reflowed too; a window
// keeps its size through any switch. A native Wayland window cannot resize
// itself (xdg-shell): there the switches run at the compositor's size and
// each layout is checked against the pack's served limits.
// (Before ADR 0024 a wider skin grew the window to its minimum; that fit is
// deleted with the native min-size gate.)

import { browser, expect } from "@wdio/globals";
import { switchTo } from "../../../walk/helpers.ts";
import { BUDDY, openSettings } from "../../../walk/nav.ts";
import { applySkin, createIdentity, newUser, type User } from "../../journeys.ts";
import { builtinPacks } from "../../skin-pack.ts";
import { nativeWayland, sizeWindow, skinLayoutShown, treeLimits } from "../../windows.ts";

const packName = (file: string): string => {
  const pack = builtinPacks().find((p) => p.file === file);
  if (!pack) throw new Error(`no built-in pack ${file}`);
  return pack.name;
};

async function buddySize(): Promise<{ width: number; height: number }> {
  await switchTo(browser, BUDDY);
  return browser.getWindowSize();
}

/**
 * The layout the buddy list must lay for its skin at its viewport (ADR
 * 0024): authored within the served extent, reflowed below the minimum or
 * above the maximum. Asserted, with the numbers in the reason.
 */
async function laysPerLimits(why: string): Promise<"authored" | "reflowed"> {
  await switchTo(browser, BUDDY);
  const limits = await treeLimits(browser);
  if (!limits) throw new Error(`${why}: the buddy list lays no skin tree`);
  const view = (await browser.execute(() => ({ width: innerWidth, height: innerHeight }))) as { width: number; height: number };
  const { min, max } = limits;
  const within =
    view.width >= min.width && view.height >= min.height &&
    view.width <= (max.width ?? Number.POSITIVE_INFINITY) && view.height <= (max.height ?? Number.POSITIVE_INFINITY);
  const mode = within ? "authored" : "reflowed";
  const numbers = `viewport ${view.width}x${view.height}, served min ${min.width}x${min.height}, max ${max.width ?? "-"}x${max.height ?? "-"}`;
  console.log(`[fit] ${why}: ${numbers}; must lay ${mode}`);
  await skinLayoutShown(browser, mode, `${why} (${numbers})`);
  return mode;
}

describe("a skin's window size (SK2-N4 fit)", function () {
  this.timeout(600_000);
  const me: User = newUser("winfit");

  before(async () => {
    await createIdentity(browser, me);
    await openSettings(browser, "Appearance");
  });

  it("keeps the window's size through a switch: authored within a pack's served extent, reflowed outside it", async () => {
    // Symbiosis first, at the buddy list's kind size.
    await applySkin(browser, me, packName("symbiosis"));
    expect(await laysPerLimits("Symbiosis at the kind size")).toBe("authored");
    const before = await buddySize();

    // Total Chaos lays a wider frame: the window keeps its size and lays it reflowed.
    await applySkin(browser, me, packName("total-chaos"));
    expect(await laysPerLimits("Total Chaos narrower than its minimum")).toBe("reflowed");
    expect(await buddySize()).toEqual(before);

    if (nativeWayland(browser)) {
      console.log("[fit] native Wayland: the window keeps the compositor's size; the resize steps are skipped");
      return;
    }

    // Given its served minimum (SK4), the same skin is laid authored, with no switch.
    const limits = await treeLimits(browser);
    if (!limits) throw new Error("Total Chaos lays no tree in the buddy list");
    await sizeWindow(browser, limits.min);
    expect(await laysPerLimits("Total Chaos at its minimum")).toBe("authored");

    // That window is wider than Symbiosis's served maximum (the buddy list's
    // 400 px ceiling, sizing.rs MAIN_CEILING): the switch keeps its size,
    // and Symbiosis lays reflowed there.
    const larger = await buddySize();
    await applySkin(browser, me, packName("symbiosis"));
    expect(await laysPerLimits("Symbiosis above its maximum")).toBe("reflowed");
    expect(await buddySize()).toEqual(larger);

    // Squeezed below every frame: the window stays squeezed, the skin reflowed.
    await browser.setWindowSize(200, 300);
    const squeezed = await buddySize();
    await applySkin(browser, me, packName("total-chaos"));
    expect(await laysPerLimits("Total Chaos in a squeezed window")).toBe("reflowed");
    expect(await buddySize()).toEqual(squeezed);
  });
});
