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
import {
  byText,
  NET_WAIT_MS,
  resolveIntent,
  shown,
  switchTo,
  waitUntil,
} from "../../../walk/helpers.ts";
import { openSettings } from "../../../walk/nav.ts";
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
import { applySkin, importAndKeepSkin, skinShown } from "../../journeys_skins.ts";
import { floorBelowMin } from "../../pack-roles.ts";
import { expectPostingDisabled } from "../../posting.ts";
import { shot } from "../../shots.ts";
import { builtinPacks, withdrawalPack, WITHDRAWAL_PACK_NAME } from "../../skin-pack.ts";
import { squeezedSize } from "../../squeeze.ts";
import { recordToasts, toasts } from "../../toasts.ts";
import {
  layAuthored,
  nativeWayland,
  sizeWindow,
  skinLayoutOf,
  skinLayoutShown,
  treeLimits,
} from "../../windows.ts";

const COMMUNITY = `Refusal Hall ${Date.now() % 100000}`;
/** The Host's words for an invite whose one use is taken. */
const USED_UP = "This invite has already been used";
const WITHDRAWAL = `${USED_UP}. Ask for a new invite.`;
const ACTION_REASON = "This action is unavailable because the join was refused.";
const POSTING_REASON = "Posting is disabled because the join was refused.";
const MEMBERS_REASON = "Members are unavailable because the join was refused.";
const MESSAGES_REASON = "Messages are unavailable because the join was refused.";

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
    await expect(await browser.$("#join-withdrawn")).toHaveText(WITHDRAWAL);
  }
  await expect(await browser.$("button.community-leave-btn=Leave")).toBeEnabled();
  await expectPostingDisabled(POSTING_REASON);
}

async function expectRetainedWithdrawal(): Promise<void> {
  await browser.pause(5000);
  const kept = await browser.execute(
    (n: string, refusal: string) => {
      // The composer exposes its disabled reason in attributes as well as visible text.
      const surface = [
        document.body.innerText,
        ...Array.from(
          document.querySelectorAll("[placeholder], [title], [aria-description]")
        ).flatMap((element) =>
          ["placeholder", "title", "aria-description"].map(
            (name) => element.getAttribute(name) ?? ""
          )
        ),
      ];
      return {
        banner: document.querySelector(".removal-banner-text")?.textContent ?? "",
        refusalCount: surface.reduce((count, text) => count + text.split(refusal).length - 1, 0),
        keyPending: document.querySelector(".key-pending-notice:not(.catch-up-notice)") !== null,
        redundantVerdict: Array.from(
          document.querySelectorAll(".governance-publication-failed")
        ).some((line) => line.textContent?.includes("the community's converged state refuses it")),
        held: Array.from(document.querySelectorAll(".community-sidebar .community-item")).some(
          (row) => (row.textContent ?? "").includes(n)
        ),
      };
    },
    COMMUNITY.slice(0, 24),
    USED_UP
  );
  expect(kept.banner).toBe(WITHDRAWAL);
  expect(kept.refusalCount).toBe(1);
  expect(kept.keyPending).toBe(false);
  expect(kept.redundantVerdict).toBe(false);
  await expect(await browser.$(".community-device-status")).not.toExist();
  await expect(await browser.$(".catch-up-op=Leave")).not.toExist();
  expect(await browser.$$("button.community-leave-btn=Leave")).toHaveLength(1);
  await expect(await browser.$("button.community-leave-btn=Leave")).toBeEnabled();
  await expectPostingDisabled(POSTING_REASON);
  expect(kept.held).toBe(true);
}

const TOOLBAR_ROLES = [
  ["hostVoiceChat", "voiceChat"],
  ["muteSelf", "unmuteSelf"],
  ["joinFriend", "joinGameLobby"],
  ["profileFriend", "viewProfile"],
];

async function expectWithdrawnToolbar(requireRoles: boolean): Promise<void> {
  const mode = await skinLayoutOf(browser);
  expect(mode).toBeDefined();
  const probe = await browser.execute(
    (groups, authored, reason) => {
      const root = document.querySelector(authored ? ".skin-tree" : ".skin-reflow");
      if (!root) throw new Error("Community skin layout missing");
      const visible = (node: Element) => node.checkVisibility({ checkVisibilityCSS: true });
      const paint = (node: HTMLElement) =>
        [node, ...node.querySelectorAll("[data-skin-node]")].flatMap((part) =>
          ["", "::before", "::after"].map(
            (pseudo) => getComputedStyle(part, pseudo || null).backgroundImage
          )
        );
      const controls = [...root.querySelectorAll<HTMLElement>("[data-skin-action]")].filter(
        (node) =>
          visible(node) &&
          (groups.flat().includes(node.dataset.skinAction ?? "") || node.title === reason)
      );
      const faults = [];
      for (const node of controls) {
        const role = node.dataset.skinAction;
        const description = document.getElementById(node.getAttribute("aria-describedby") ?? "");
        if (
          node.getAttribute("aria-disabled") !== "true" ||
          node.dataset.state !== "disabled" ||
          node.title !== reason ||
          description?.textContent !== reason
        ) {
          faults.push(`${role}: withdrawal verdict missing`);
        }
        if (node.dataset.disabledBy === "pack" && authored) {
          const disabled = paint(node);
          node.removeAttribute("data-state");
          try {
            if (!paint(node).some((image, index) => image !== disabled[index])) {
              faults.push(`${role}: pack disabled art matches enabled art`);
            }
          } finally {
            node.dataset.state = "disabled";
          }
        } else {
          const label = node.querySelector<HTMLElement>(".skin-node-label, .skin-reflow-label");
          if (!label) {
            faults.push(`${role}: disabled label missing`);
          } else {
            const colourProbe = document.createElement("span");
            colourProbe.style.color = "var(--color-xfire-text-disabled)";
            node.append(colourProbe);
            if (
              getComputedStyle(label).color !== getComputedStyle(colourProbe).color ||
              Number(getComputedStyle(node).opacity) !== 1
            ) {
              faults.push(`${role}: disabled treatment differs from the skin`);
            }
            colourProbe.remove();
          }
        }
        const words = node.querySelector<HTMLElement>(".skin-node-label-text, .skin-reflow-label");
        if (words?.textContent?.trim() && visible(words)) {
          const range = document.createRange();
          range.selectNodeContents(words);
          const ink = range.getBoundingClientRect();
          const box = node.getBoundingClientRect();
          if (
            ink.left < box.left - 1 ||
            ink.right > box.right + 1 ||
            ink.top < box.top - 1 ||
            ink.bottom > box.bottom + 1 ||
            ink.left < -1 ||
            ink.right > innerWidth + 1 ||
            ink.top < -1 ||
            ink.bottom > innerHeight + 1
          ) {
            faults.push(`${role}: disabled label is clipped`);
          }
        }
      }
      return { faults, actions: controls.map((node) => node.dataset.skinAction ?? "") };
    },
    TOOLBAR_ROLES,
    mode === "authored",
    ACTION_REASON
  );
  expect(probe.faults).toEqual([]);
  if (requireRoles) {
    for (const alternatives of TOOLBAR_ROLES) {
      expect(alternatives.some((role) => probe.actions.includes(role))).toBe(true);
    }
  }
}

async function captureWithdrawnLayouts(file: string, requireRoles = false): Promise<void> {
  const check = async (required: boolean) => {
    await expectWithdrawnPanels();
    await expectWithdrawnToolbar(required);
    await shot(`withdrawn-${file}-${await skinLayoutOf(browser)}`);
  };
  if (nativeWayland(browser)) {
    await check(requireRoles);
    return;
  }
  await layAuthored(browser, `withdrawn community in ${file}`);
  await check(requireRoles);
  const limits = await treeLimits(browser);
  expect(limits).toBeDefined();
  if (limits && floorBelowMin(limits)) {
    await sizeWindow(browser, squeezedSize(limits));
    await skinLayoutShown(browser, "reflowed", `withdrawn community in ${file}`);
    await check(false);
  }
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
    if (!nativeWayland(browser)) await layAuthored(browser, "original withdrawn community");
    await skinLayoutShown(browser, "authored", "original withdrawn community");
    await expectWithdrawnToolbar(true);
    await shot("withdrawn-from-open-window");
    expect(await toasts(browser)).not.toContain("Failed to load messages");
    expect(await toasts(browser)).not.toContain("Failed to load members");
    await expectRetainedWithdrawal();
    await shot("withdrawn-in-place-later");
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
    await expectRetainedWithdrawal();
    expect(await toasts(browser)).not.toContain("Failed to load messages");
    expect(await toasts(browser)).not.toContain("Failed to load members");
    await shot("withdrawn-reopened-later");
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

    await openSettings(browser, "Appearance");
    for (const pack of builtinPacks()) {
      const href = await applySkin(browser, me, pack.name);
      await browser.switchToWindow(communityWindow);
      await skinShown(browser, href);
      await captureWithdrawnLayouts(pack.file);
    }
    const imported = await importAndKeepSkin(browser, me, withdrawalPack(), WITHDRAWAL_PACK_NAME);
    await browser.switchToWindow(communityWindow);
    await skinShown(browser, imported);
    await captureWithdrawnLayouts("imported", true);

    await (await shown(browser, "button.community-leave-btn=Leave", NET_WAIT_MS)).click();
    await waitUntil(
      async () => {
        if (await (await browser.$(".intent-dialog")).isDisplayed()) {
          await resolveIntent(browser, { passphrase: me.passphrase });
        }
        return (
          !(await (await browser.$("#join-withdrawn")).isExisting()) &&
          !(await browser.execute(
            (n: string) =>
              [...document.querySelectorAll(".community-item")].some((row) =>
                row.textContent?.includes(n)
              ),
            COMMUNITY.slice(0, 24)
          ))
        );
      },
      NET_WAIT_MS,
      "Leave did not dismiss the retained withdrawal"
    );
    await shot("withdrawn-dismissed");
  });
});
