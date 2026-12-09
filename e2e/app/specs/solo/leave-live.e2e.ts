// Leaving a community removes its row live, in every window holding the
// list (the store kept a deleted key: a setter given a copy without it
// merged it back). Cara (fleet) creates a community and Ari (the app) joins;
// with the community window open, Ari presses Leave. The buddy list's
// Communities list must no longer show it, without reopening anything.
// Before and after shots.

import { browser, expect } from "@wdio/globals";
import {
  NET_WAIT_MS,
  press,
  resolveIntent,
  shown,
  sleep,
  switchTo,
  waitUntil,
} from "../../../walk/helpers.ts";
import { BUDDY } from "../../../walk/nav.ts";
import { type Peer, peerCreateCommunity, peerInvite, startFleet, stopFleet } from "../../fleet.ts";
import {
  communitiesTab,
  createIdentity,
  joinCommunity,
  newUser,
  openCommunity,
  type User,
} from "../../journeys.ts";
import { expectPostingDisabled } from "../../posting.ts";
import { shot } from "../../shots.ts";
import { recordToasts, toasts } from "../../toasts.ts";

const COMMUNITY = `Leave Hall ${Date.now() % 100000}`;

/** Whether the buddy list's Communities list shows the community. */
async function listed(): Promise<boolean> {
  return (await browser.execute(
    (n: string) =>
      Array.from(document.querySelectorAll(".community-item")).some((r) =>
        (r.textContent ?? "").includes(n)
      ),
    COMMUNITY.slice(0, 24)
  )) as boolean;
}

/**
 * Opens each pack menu in the community window's tree until one holds an item
 * the Host refuses (a member action), and returns the refused items' labels
 * and refusal text. The menu holding them is left open for the shot.
 */
async function refusedMenuItems(frame: string): Promise<{ label: string; reason: string }[]> {
  const actions = (await browser.execute(
    (root: string) =>
      Array.from(document.querySelectorAll<HTMLElement>(`${root} [data-skin-action^='menu:']`))
        .filter((el) => el.checkVisibility())
        .map((el) => el.getAttribute("data-skin-action") ?? ""),
    frame
  )) as string[];
  for (const action of [...new Set(actions)]) {
    await press(browser, await shown(browser, `${frame} [data-skin-action="${action}"]`));
    await shown(browser, ".menu-dropdown");
    const refused = (await browser.execute(() =>
      Array.from(
        document.querySelectorAll<HTMLElement>(".menu-dropdown .menu-dropdown-item-disabled")
      )
        .filter((el) => el.checkVisibility())
        .map((el) => ({
          label: (el.textContent ?? "").trim(),
          reason: el.getAttribute("aria-description") ?? "",
          disabled: el.getAttribute("aria-disabled") === "true" || el.hasAttribute("data-disabled"),
        }))
        .filter((item) => item.disabled)
        .map(({ label, reason }) => ({ label, reason }))
    )) as { label: string; reason: string }[];
    if (refused.length > 0) return refused;
    await browser.keys("Escape");
    await sleep(300);
  }
  return [];
}

describe("leaving a community removes its row live", function () {
  this.timeout(1_200_000);
  const me: User = { ...newUser("leavelive"), displayName: "Ari" };
  let peers: Peer[] = [];

  after(async () => {
    await stopFleet(peers);
  });

  it("Ari leaves from the community window and the buddy list drops the row", async () => {
    await createIdentity(browser, me);
    peers = await startFleet(["Cara"]);
    const anchor = await peerCreateCommunity(peers[0], COMMUNITY);
    await joinCommunity(browser, me, await peerInvite(peers[0], anchor, 1), COMMUNITY);
    await communitiesTab(browser);
    if (!(await listed())) throw new Error(`${COMMUNITY} was never listed after joining`);
    await recordToasts(browser);
    await shot("before-leave");
    await openCommunity(browser, COMMUNITY);
    // The sidebar's Search shares Leave's class (its styling): the Leave button by its word.
    await press(browser, await shown(browser, "button.community-leave-btn*=Leave", NET_WAIT_MS));
    await resolveIntent(browser, { passphrase: me.passphrase, appearMs: 1500 }).catch(
      () => undefined
    );
    const frame = '[data-skin-window="community"] .skin-tree';
    const notice = `${frame} [data-skin-role="slot:chatArea"] .removal-banner`;
    await expect(await browser.$(notice)).toHaveText("You left this community.");
    await expect(await browser.$(`${frame} .skin-chat-title`)).toHaveText(COMMUNITY);
    await expect(await browser.$(`${frame} [data-skin-role="menuBar"]`)).toBeDisplayed();
    await expect(await browser.$(`${frame} [data-skin-action="close"]`)).toBeDisplayed();
    const profile = await browser.$(`${frame} [data-skin-action="profileFriend"]`);
    await expect(profile).toHaveAttribute("aria-disabled", "true");
    await expect(
      await browser.$(`${frame} [data-skin-role="slot:chatEdit"] .message-input-field`)
    ).toBeDisplayed();
    await expect(
      await browser.$(`${frame} [data-skin-role="slot:chatSend"] .message-input-send-btn`)
    ).toBeDisplayed();
    await expectPostingDisabled("You left this community.", "community-left-notice");
    const enabled = await browser.execute(
      () =>
        document.querySelectorAll(
          "main :is(button:enabled, a[href], [role=button]:not([aria-disabled=true]))"
        ).length
    );
    expect(enabled).toBe(0);
    await expect(await browser.$(".community-layout")).not.toExist();
    await shot("left-window");
    // The pack's menus draw a member action as Disabled, with the Host's reason.
    const refused = await refusedMenuItems(frame);
    expect(refused.length).toBeGreaterThan(0);
    for (const item of refused) expect(item.reason).toBe("You left this community.");
    await shot("left-window-menu");
    await browser.keys("Escape");
    await switchTo(browser, BUDDY);
    await communitiesTab(browser);
    await waitUntil(
      async () => !(await listed()),
      NET_WAIT_MS,
      `${COMMUNITY} stayed in the buddy list after leaving`
    );
    expect(
      (await toasts(browser)).filter((toast) =>
        /refused this join|ask for a new invite|ask a member of the community/i.test(toast)
      )
    ).toEqual([]);
    await shot("after-leave");
  });
});
