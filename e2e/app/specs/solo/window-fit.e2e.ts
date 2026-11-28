// ADR 0024 (dynamic skins) for the buddy list's size. The window's actual
// allocation is the truth: a skin switch never resizes it. Where the window
// meets the pack's served minimum the skin is laid authored; below it, the
// same skin reflowed; a larger window keeps its size through any switch.
// (Before ADR 0024 a wider skin grew the window to its minimum; that fit is
// deleted with the native min-size gate.)

import { browser, expect } from "@wdio/globals";
import { switchTo } from "../../../walk/helpers.ts";
import { BUDDY, openSettings } from "../../../walk/nav.ts";
import { applySkin, createIdentity, newUser, type User } from "../../journeys.ts";
import { builtinPacks } from "../../skin-pack.ts";
import { sizeWindow, skinLayoutShown, treeMinimum } from "../../windows.ts";

const packName = (file: string): string => {
  const pack = builtinPacks().find((p) => p.file === file);
  if (!pack) throw new Error(`no built-in pack ${file}`);
  return pack.name;
};

async function buddySize(): Promise<{ width: number; height: number }> {
  await switchTo(browser, BUDDY);
  return browser.getWindowSize();
}

describe("a skin's window size (SK2-N4 fit)", function () {
  this.timeout(600_000);
  const me: User = newUser("winfit");

  before(async () => {
    await createIdentity(browser, me);
    await openSettings(browser, "Appearance");
  });

  it("keeps the window's size through a switch: authored at a pack's minimum, reflowed below it", async () => {
    // Symbiosis first, at the buddy list's kind size: laid authored.
    await applySkin(browser, me, packName("symbiosis"));
    await switchTo(browser, BUDDY);
    await skinLayoutShown(browser, "authored", "Symbiosis at the kind size");
    const before = await buddySize();

    // Total Chaos lays a wider frame: the window keeps its size and lays it reflowed.
    await applySkin(browser, me, packName("total-chaos"));
    await switchTo(browser, BUDDY);
    await skinLayoutShown(browser, "reflowed", "Total Chaos narrower than its minimum");
    const after = await buddySize();
    expect(after).toEqual(before);

    // Given its served minimum (SK4), the same skin is laid authored, with no switch.
    const served = await treeMinimum(browser);
    if (!served) throw new Error("Total Chaos lays no tree in the buddy list");
    await sizeWindow(browser, served);
    await skinLayoutShown(browser, "authored", "Total Chaos at its minimum");

    // A larger window keeps its size through a switch to a smaller frame.
    const larger = await buddySize();
    await applySkin(browser, me, packName("symbiosis"));
    await switchTo(browser, BUDDY);
    await skinLayoutShown(browser, "authored", "Symbiosis in a larger window");
    expect(await buddySize()).toEqual(larger);

    // Squeezed below every frame: the window stays squeezed, the skin reflowed.
    await browser.setWindowSize(200, 300);
    const squeezed = await buddySize();
    await applySkin(browser, me, packName("total-chaos"));
    await switchTo(browser, BUDDY);
    await skinLayoutShown(browser, "reflowed", "Total Chaos in a squeezed window");
    expect(await buddySize()).toEqual(squeezed);
  });
});
