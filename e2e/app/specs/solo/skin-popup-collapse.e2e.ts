import assert from "node:assert/strict";
import { browser, expect } from "@wdio/globals";
import { press, shown, switchTo, waitUntil } from "../../../walk/helpers.ts";
import { BUDDY } from "../../../walk/nav.ts";
import { createIdentity, newUser } from "../../journeys.ts";
import { painted } from "../../painted.ts";
import { shot } from "../../shots.ts";

describe("the skin info popup can collapse itself", () => {
  it("closes from its own control and reopens from the buddy list", async () => {
    await createIdentity(browser, newUser("popup"));
    const target = '[data-skin-popup-target~="MainInfoViewPopup"]';
    const popup = "popup-buddy-list-MainInfoViewPopup";
    await press(browser, await shown(browser, target), true);
    await switchTo(browser, popup, 10_000);
    const section = "[data-skin-role=infoView] .infoview-section";
    await shown(browser, section);
    expect((await painted(browser, section)).changed).toBeGreaterThan(0);
    await shot("infoview-before-collapse");
    const collapse = await shown(browser, target);
    await browser.execute(() => {
      const cover = document.createElement("div");
      cover.id = "test-popup-overlay";
      Object.assign(cover.style, { position: "fixed", inset: 0, zIndex: 2147483647, pointerEvents: "auto" });
      document.body.append(cover);
    });
    try {
      await assert.rejects(press(browser, collapse, true), /blocked at its centre/);
      expect(await browser.getWindowHandles()).toContain(popup);
    } finally {
      await browser.execute(() => document.getElementById("test-popup-overlay")?.remove());
    }
    await press(browser, collapse, true);
    await waitUntil(
      async () => !(await browser.getWindowHandles()).includes(popup),
      6_000,
      "the popup's own collapse button did not close it"
    );
    await switchTo(browser, BUDDY, 10_000);
    await shot("buddy-after-collapse");
    await press(browser, await shown(browser, target), true);
    await switchTo(browser, popup, 10_000);
    await shown(browser, section);
    expect((await painted(browser, section)).changed).toBeGreaterThan(0);
    await shot("infoview-reopened");
  });
});
