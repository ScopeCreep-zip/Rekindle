import { browser, expect } from "@wdio/globals";
import {
  byText,
  gone,
  NET_WAIT_MS,
  press,
  resolveIntent,
  shown,
  typeInto,
} from "../../../walk/helpers.ts";
import { openSettings } from "../../../walk/nav.ts";
import { contextMenu, openCommunitySettings } from "../../../walk/rows-community.ts";
import { type Peer, peerJoinCommunity, startFleet, stopFleet } from "../../fleet.ts";
import {
  applySkin,
  createCommunity,
  createIdentity,
  createInvite,
  newUser,
  openCommunity,
  skinShown,
} from "../../journeys.ts";
import { shot } from "../../shots.ts";

describe("community member actions", function () {
  this.timeout(300_000);
  const owner = newUser("moderator");
  let fleet: Peer[] = [];

  after(async () => {
    await stopFleet(fleet);
  });

  it("fits Timeout in the window and assigns a role through search", async () => {
    await createIdentity(browser, owner);
    fleet = await startFleet(["Menu peer"]);
    await openSettings(browser, "Appearance");
    const skin = await applySkin(browser, owner, "Total Chaos");
    await createCommunity(browser, owner, "Menu Hall");
    await openCommunity(browser, "Menu Hall");
    await skinShown(browser, skin);
    await peerJoinCommunity(fleet[0], await createInvite(browser, owner, 1));
    // Community members can choose to display their pseudonym instead of their account name.
    const peer = () => byText(browser, ".member-item", "member", NET_WAIT_MS);
    await peer();
    await openCommunitySettings(browser, "Roles");
    await press(
      browser,
      await byText(browser, ".modal-container .form-btn-secondary", "Create Role")
    );
    await typeInto(await shown(browser, 'input[placeholder="Role name..."]'), "Bookkeeper");
    await press(browser, await byText(browser, ".modal-container .form-btn-primary", "Create"));
    await resolveIntent(browser, { passphrase: owner.passphrase });
    await byText(browser, ".settings-role-row", "Bookkeeper", NET_WAIT_MS);
    await browser.keys("Escape");
    await gone(browser, ".modal-container");

    await contextMenu(browser, await peer(), "Timeout");
    const timeout = '[aria-label="Timeout duration"]';
    await shown(browser, timeout);
    const fits = await browser.execute((selector) => {
      const menu = document.querySelector(selector) as HTMLElement;
      const rect = menu.getBoundingClientRect();
      const rail = document.querySelector(".member-list") as HTMLElement;
      return (
        rect.left >= 0 &&
        rect.top >= 0 &&
        rect.right <= rail.getBoundingClientRect().right + 1 &&
        rect.bottom <= innerHeight + 1 &&
        menu.scrollHeight <= menu.clientHeight + 1
      );
    }, timeout);
    expect(fits).toBe(true);
    await shot("timeout-submenu");
    await browser.keys("Escape");
    await browser.keys("Escape");
    await gone(browser, ".community-member-menu");

    const row = await peer();
    const pseudonym = await row.getAttribute("data-pseudonym");
    await contextMenu(browser, row, "Manage Roles…");
    const search = await shown(browser, '.member-role-editor input[type="search"]');
    await typeInto(search, "unmatched");
    await byText(browser, ".member-role-choices [role=status]", "No matching roles");
    await typeInto(search, "book");
    await shot("roles-search");
    await press(browser, await shown(browser, '.member-role-choice input[type="checkbox"]'));
    await resolveIntent(browser, { passphrase: owner.passphrase });
    await expect(browser.$('.member-role-choice input[type="checkbox"]')).toBeSelected({
      wait: NET_WAIT_MS,
    });
    await browser.keys("Escape");
    await gone(browser, ".member-role-editor");
    const focused = await browser.execute(() =>
      document.activeElement?.getAttribute("data-pseudonym")
    );
    expect(focused).toBe(pseudonym);
    await byText(browser, ".member-item", "Bookkeeper", NET_WAIT_MS);
  });
});
