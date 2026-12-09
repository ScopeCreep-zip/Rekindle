import { browser } from "@wdio/globals";
import { press, shown, switchTo, waitUntil } from "../../../walk/helpers.ts";
import { BUDDY } from "../../../walk/nav.ts";
import { createIdentity, newUser } from "../../journeys.ts";
import { shot } from "../../shots.ts";

describe("the skin info popup can collapse itself", () => {
  it("closes from its own control and reopens from the buddy list", async () => {
    await createIdentity(browser, newUser("popup"));
    const target = '[data-skin-popup-target~="MainInfoViewPopup"]';
    const popup = "popup-buddy-list-MainInfoViewPopup";
    await press(browser, await shown(browser, target));
    await switchTo(browser, popup, 10_000);
    await shown(browser, "[data-skin-role=infoView] .infoview-section");
    await shot("infoview-before-collapse");
    await press(browser, await shown(browser, target));
    await waitUntil(
      async () => !(await browser.getWindowHandles()).includes(popup),
      6_000,
      "the popup's own collapse button did not close it"
    );
    await switchTo(browser, BUDDY, 10_000);
    await shot("buddy-after-collapse");
    await press(browser, await shown(browser, target));
    await switchTo(browser, popup, 10_000);
    await shown(browser, "[data-skin-role=infoView] .infoview-section");
    await shot("infoview-reopened");
  });
});
