import { browser, expect } from "@wdio/globals";
import { byText, NET_WAIT_MS, shown, typeInto } from "../../../walk/helpers.ts";
import { menu, underTree } from "../../../walk/nav.ts";
import { peer, step } from "../../cross.ts";
import { friendRow } from "../../journeys.ts";

describe("cross-device group DM membership requirement", () => {
  step("group-minimum", async () => {
    await friendRow(browser, peer);
    if (await underTree(browser)) {
      await menu(browser, "Rekindle", "New Group…");
    } else {
      await (await shown(browser, '[aria-label="New Group"]')).click();
    }
    await typeInto(await shown(browser, "#new-group-name"), "Cross-device Group");
    const option = await byText(browser, "label.group-dm-picker-option", peer);
    const checkbox = await option.$("input[type=checkbox]");
    await checkbox.waitForEnabled({ timeout: NET_WAIT_MS });
    await checkbox.click();
    await byText(browser, ".group-dm-picker-hint", "1 chosen");
    expect(await (await shown(browser, '.modal-container button[type="submit"]')).isEnabled()).toBe(
      false
    );
    return `selected ${peer} and saw Create disabled with one friend selected`;
  });
});
