// Plan JW (E3.1/JN1): a join the inviter refuses after it returned. Cara
// (fleet) creates a community and one single-use invite, then goes offline.
// Bea (fleet) and Ari (the app) both join by it: neither exchange is
// answered, so each join stands from the DHT and returns, its exchange
// queued. Ari logs out, so only Bea's retry can reach Cara; Cara comes back
// and admits Bea, which takes the one use. Ari unlocks: his retried exchange
// is the second redemption, Cara refuses it, and the Host withdraws the join
// (netsim join_withdrawn.rs, with real peers: the inviter offline in place
// of Fault::Unanswered, the logout in place of the record-write fault).
// Ari's buddy list must drop the community and each window says the Host's words once.
// Each state a shot.

import { browser, expect } from "@wdio/globals";
import { byText, NET_WAIT_MS, shown, switchTo, waitUntil } from "../../../walk/helpers.ts";
import {
  type Peer,
  peerCreateCommunity,
  peerInvite,
  peerJoinCommunity,
  peerMemberCount,
  startFleet,
  stopFleet,
} from "../../fleet.ts";
import {
  communitiesTab,
  createIdentity,
  joinCommunity,
  logOut,
  newUser,
  openCommunity,
  servedSkinShown,
  type User,
  unlock,
} from "../../journeys.ts";
import { expectPostingDisabled } from "../../posting.ts";
import { shot } from "../../shots.ts";
import { recordToasts, toasts } from "../../toasts.ts";

const COMMUNITY = `Refusal Hall ${Date.now() % 100000}`;
/** The Host's words for an invite whose one use is taken. */
const USED_UP = "This invite has already been used";
const WITHDRAWAL = `${USED_UP}. Ask for a new invite.`;
const ACTION_REASON = WITHDRAWAL;
const POSTING_REASON = `Posting is disabled. ${WITHDRAWAL}`;
const MEMBERS_REASON = `Members are unavailable. ${WITHDRAWAL}`;
const MESSAGES_REASON = `Messages are unavailable. ${WITHDRAWAL}`;

async function expectWithdrawalBanner(): Promise<void> {
  await waitUntil(
    async () =>
      (
        (await browser.execute(
          () => document.querySelector(".removal-banner-text")?.textContent ?? ""
        )) as string
      ).includes(USED_UP),
    NET_WAIT_MS * 2,
    "the community window never showed the withdrawal in place"
  );
}

async function expectWithdrawnPanels(): Promise<void> {
  await byText(browser, ".community-members-withdrawn", MEMBERS_REASON, NET_WAIT_MS);
  await byText(browser, ".community-messages-withdrawn", MESSAGES_REASON, NET_WAIT_MS);
  expect(await browser.execute(() => document.body.innerText)).not.toMatch(/VLD0:/);
  for (const toast of await browser.$$(".toast-item.toast-error")) {
    await expect(toast).not.toBeDisplayed();
  }

  // These are the pack's bottom-bar actions. Profile opens community info.
  for (const id of ["ChatButtonCall", "ButtonMute", "ButtonJoinGame", "ButtonInfo"]) {
    const button = await shown(
      browser,
      `:is(.skin-tree, .skin-reflow) [data-skin-node="${id}"]`,
      NET_WAIT_MS
    );
    await expect(button).toHaveAttribute("aria-disabled", "true");
    await expect(button).toHaveAttribute("data-state", "disabled");
    await expect(button).toHaveAttribute("title", ACTION_REASON);
    expect(
      await browser.execute((nodeId: string) => {
        const node = document.querySelector(`[data-skin-node="${nodeId}"]`);
        if (!(node instanceof HTMLElement)) throw new Error("Skin control missing");
        if (node.dataset.disabledBy === "pack") {
          const paint = () =>
            [node, ...node.querySelectorAll("[data-skin-node]")].flatMap((part) =>
              ["", "::before", "::after"].map(
                (pseudo) => getComputedStyle(part, pseudo || null).backgroundImage
              )
            );
          const disabled = paint();
          node.removeAttribute("data-state");
          const enabled = paint();
          node.dataset.state = "disabled";
          return disabled.some((image, index) => image !== enabled[index]);
        }
        const label = node.querySelector(".skin-node-label");
        if (!label) throw new Error("Disabled skin control label missing");
        const probe = document.createElement("span");
        probe.style.color = "var(--color-xfire-text-disabled)";
        node.append(probe);
        const matches = getComputedStyle(label).color === getComputedStyle(probe).color;
        probe.remove();
        return matches && Number(getComputedStyle(node).opacity) === 1;
      }, id)
    ).toBe(true);
    const descriptionId = await button.getAttribute("aria-describedby");
    expect(descriptionId).toBeTruthy();
    const description = await browser.$(`[id="${descriptionId}"]`);
    expect(await description.getProperty("textContent")).toBe(ACTION_REASON);
  }
  for (const selector of [
    ".channel-topic",
    ".community-settings-btn",
    ".channel-create-category-btn",
    ".member-search-input",
  ]) {
    const control = await shown(browser, selector, NET_WAIT_MS);
    await expect(control).toHaveAttribute("aria-disabled", "true");
    await expect(control).toHaveAttribute("title", ACTION_REASON);
    await expect(control).toHaveAttribute("aria-describedby", "join-withdrawn");
    await expect(await browser.$("#join-withdrawn")).toHaveText(ACTION_REASON);
  }
  await expect(await browser.$("button.community-leave-btn=Leave")).toBeEnabled();
  await expectPostingDisabled(POSTING_REASON);
}

describe("a join the inviter refuses after it returned is withdrawn, in the Host's words", function () {
  this.timeout(2_400_000);
  const me: User = { ...newUser("jw"), displayName: "Ari" };
  let peers: Peer[] = [];
  let anchor = "";

  before(async () => {
    await createIdentity(browser, me);
    peers = await startFleet(["Cara", "Bea"]);
  });

  after(async () => {
    await stopFleet(peers);
  });

  it("both joins return while the inviter is offline", async () => {
    const [cara, bea] = peers;
    anchor = await peerCreateCommunity(cara, COMMUNITY);
    const link = await peerInvite(cara, anchor, 1);
    await cara.pause();
    await peerJoinCommunity(bea, link);
    await joinCommunity(browser, me, link, COMMUNITY);
    await shot("joined-while-inviter-offline");
  });

  it("the inviter returns and admits Bea while Ari is away", async () => {
    const [cara] = peers;
    await logOut(browser, me);
    await cara.resume();
    await waitUntil(
      async () => (await peerMemberCount(cara, anchor)) >= 2,
      NET_WAIT_MS * 2,
      "Cara never admitted Bea"
    );
  });

  it("Ari unlocks: his retried join is refused, the community leaves his list and the Host's words show once", async () => {
    const [cara] = peers;
    await cara.pause();
    await unlock(browser, me);
    await recordToasts(browser);
    const buddy = await browser.getWindowHandle();
    await openCommunity(browser, COMMUNITY);
    const liveWindow = await browser.getWindowHandle();
    await recordToasts(browser);
    await browser.switchToWindow(buddy);
    await Promise.all([
      cara.resume(),
      (async () => {
        await byText(browser, ".toast-message", WITHDRAWAL, NET_WAIT_MS * 2);
        await shot("withdrawn-notice");
      })(),
    ]);

    await browser.switchToWindow(liveWindow);
    await expectWithdrawalBanner();
    await expectWithdrawnPanels();
    await shot("withdrawn-from-open-window");
    expect(await toasts(browser)).not.toContain("Failed to load messages");
    expect(await toasts(browser)).not.toContain("Failed to load members");
    await browser.closeWindow();
    await browser.switchToWindow(buddy);

    // Reopen after the Host withdraws the join so the window must hydrate
    // the banner from the snapshot. The joined list has already lost the row.
    await browser.execute(async (communityId: string) => {
      const w = window as unknown as {
        __TAURI_INTERNALS__: {
          invoke: (command: string, args: { communityId: string }) => Promise<unknown>;
        };
      };
      await w.__TAURI_INTERNALS__.invoke("open_community_window", { communityId });
    }, anchor);
    const communityWindow = `community-${Array.from(anchor).slice(0, 16).join("")}`;
    await switchTo(browser, communityWindow, NET_WAIT_MS);
    await recordToasts(browser);
    await shown(browser, ".community-sidebar", NET_WAIT_MS);
    await servedSkinShown(browser);
    await expectWithdrawalBanner();
    await expectWithdrawnPanels();
    await shot("withdrawn-in-place");
    await shot("withdrawn-panels-and-controls");
    await browser.pause(5000);
    const kept = await browser.execute(
      (n: string) => {
        return {
          banner: document.querySelector(".removal-banner-text")?.textContent ?? "",
          refusalCount: document.querySelectorAll(".removal-banner-text").length,
          keyPending: document.querySelector(".key-pending-notice:not(.catch-up-notice)") !== null,
          redundantVerdict: Array.from(
            document.querySelectorAll(".governance-publication-failed")
          ).some((line) =>
            line.textContent?.includes("the community's converged state refuses it")
          ),
          held: Array.from(document.querySelectorAll(".community-sidebar .community-item")).some(
            (row) => (row.textContent ?? "").includes(n)
          ),
        };
      },
      COMMUNITY.slice(0, 24)
    );
    await shot("withdrawn-in-place-later");
    expect(kept.banner).toBe(WITHDRAWAL);
    expect(await toasts(browser)).not.toContain("Failed to load messages");
    expect(await toasts(browser)).not.toContain("Failed to load members");
    expect(kept.refusalCount).toBe(1);
    expect(kept.keyPending).toBe(false);
    expect(kept.redundantVerdict).toBe(false);
    await expect(await browser.$(".community-device-status")).not.toExist();
    await expect(await browser.$(".catch-up-op=Leave")).not.toExist();
    expect(await browser.$$("button.community-leave-btn=Leave")).toHaveLength(1);
    await expect(await browser.$("button.community-leave-btn=Leave")).toBeEnabled();
    await expectPostingDisabled(POSTING_REASON);
    expect(kept.held).toBe(true);
    await browser.switchToWindow(buddy);
    await communitiesTab(browser);
    let seen: string[] = [];
    await waitUntil(
      async () => {
        seen = await toasts(browser);
        return seen.some((t) => t.includes(USED_UP));
      },
      NET_WAIT_MS * 2,
      ""
    ).catch(() => {
      throw new Error(`no withdrawal notice (toasts: ${JSON.stringify(seen)})`);
    });
    expect(seen.filter((t) => t.includes(USED_UP))).toHaveLength(1);
    await waitUntil(
      async () =>
        !((await browser.execute(
          (n: string) =>
            Array.from(document.querySelectorAll(".community-item")).some((r) =>
              (r.textContent ?? "").includes(n)
            ),
          COMMUNITY.slice(0, 24)
        )) as boolean),
      NET_WAIT_MS,
      `${COMMUNITY} stayed in Ari's list`
    );
    await shot("withdrawn-list");
    // Never a second notice for the same withdrawal.
    await browser.pause(5000);
    expect((await toasts(browser)).filter((t) => t.includes(USED_UP))).toHaveLength(1);
  });
});
