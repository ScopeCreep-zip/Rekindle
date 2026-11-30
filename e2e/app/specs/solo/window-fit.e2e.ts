// ADR 0024: the preferred size is requested on a skin switch. The actual
// allocation determines the layout, including after a user resize.

import { browser, expect } from "@wdio/globals";
import { switchTo } from "../../../walk/helpers.ts";
import { BUDDY, openSettings } from "../../../walk/nav.ts";
import { applySkin, createIdentity, newUser, skinShown, type User } from "../../journeys.ts";
import { builtinPacks } from "../../skin-pack.ts";
import {
  nativeWayland,
  servedMode,
  sizeWindow,
  skinLayoutShown,
  treeLimits,
} from "../../windows.ts";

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
  const view = (await browser.execute(() => ({ width: innerWidth, height: innerHeight }))) as {
    width: number;
    height: number;
  };
  const served = await servedMode(browser, view);
  if (!served) throw new Error(`${why}: the buddy list lays no skin tree`);
  const numbers = `viewport ${view.width}x${view.height}, ${served.why}`;
  console.log(`[fit] ${why}: ${numbers}`);
  await skinLayoutShown(browser, served.want, `${why} (${numbers})`);
  return served.want;
}

describe("a skin's window size (SK2-N4 fit)", function () {
  this.timeout(600_000);
  const me: User = newUser("winfit");

  before(async () => {
    await createIdentity(browser, me, { keepAutoAway: true });
    await openSettings(browser, "Appearance");
  });

  it("requests the new pack’s size and reflows when the same window is squeezed", async () => {
    await applySkin(browser, me, packName("symbiosis"));
    await laysPerLimits("Symbiosis before the switch");
    const wayland = nativeWayland(browser);
    if (!wayland) await sizeWindow(browser, { width: 200, height: 300 });
    const before = await buddySize();

    const href = await applySkin(browser, me, packName("total-chaos"));
    await switchTo(browser, BUDDY);
    await skinShown(browser, href);
    if (wayland) {
      await laysPerLimits("Total Chaos at the Wayland allocation");
      return;
    }

    await skinLayoutShown(browser, "authored", "Total Chaos at its preferred size");
    expect(await laysPerLimits("Total Chaos at its preferred size")).toBe("authored");
    expect(await buddySize()).not.toEqual(before);
    const limits = await treeLimits(browser);
    if (!limits) throw new Error("Total Chaos lays no tree in the buddy list");
    await sizeWindow(browser, { width: limits.min.width - 80, height: limits.min.height });
    expect(await laysPerLimits("Total Chaos below its minimum")).toBe("reflowed");
    await sizeWindow(browser, limits.min);
    expect(await laysPerLimits("Total Chaos at its minimum")).toBe("authored");
  });
});
