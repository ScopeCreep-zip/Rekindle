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
import { byText, NET_WAIT_MS, waitUntil } from "../../../walk/helpers.ts";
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
    await unlock(browser, me);
    await recordToasts(browser);
    // The community window open before the retried join is refused (a round
    // trip to Cara): it keeps the community and shows the withdrawal in place,
    // in the Host's words, and the banner stays (JW ruling; LF2: no Forgotten
    // for a withdrawn join blanks it).
    const buddy = await browser.getWindowHandle();
    await openCommunity(browser, COMMUNITY);
    // Record this window's toasts too (a toast already showing is counted).
    await recordToasts(browser);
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
    const communityWindow = await browser.getWindowHandle();
    await browser.switchToWindow(buddy);
    // A toast dismisses after four seconds. Capture it before the retained-window checks.
    await byText(browser, ".toast-message", WITHDRAWAL, 2_000);
    await shot("withdrawn-notice");
    await browser.switchToWindow(communityWindow);
    await shot("withdrawn-in-place");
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
          ).some((line) =>
            line.textContent?.includes("the community's converged state refuses it")
          ),
          held: Array.from(document.querySelectorAll(".community-sidebar .community-item")).some(
            (row) => (row.textContent ?? "").includes(n)
          ),
        };
      },
      COMMUNITY.slice(0, 24),
      USED_UP
    );
    await shot("withdrawn-in-place-later");
    expect(kept.banner).toBe(WITHDRAWAL);
    expect(kept.refusalCount).toBe(1);
    expect(kept.keyPending).toBe(false);
    expect(kept.redundantVerdict).toBe(false);
    await expect(await browser.$(".community-device-status")).not.toExist();
    await expect(await browser.$(".catch-up-op=Leave")).not.toExist();
    expect(await browser.$$("button.community-leave-btn=Leave")).toHaveLength(1);
    await expect(await browser.$("button.community-leave-btn=Leave")).toBeDisabled();
    await expectPostingDisabled("Posting is disabled because the join was refused.");
    expect(kept.held).toBe(true);
    // The Host answers the withdrawn community's reads from the view it
    // held (defect 160): no load fails, and the member panel shows the
    // members it held, never an error or an invented 0.
    expect((await toasts(browser)).filter((t) => t.startsWith("Failed to load"))).toEqual([]);
    const membersHeader = await (await browser.$(".member-list-header")).getText();
    expect(membersHeader).toMatch(/^Members — [1-9]\d*$/i);
    await expect(await browser.$(".member-list-loading")).not.toExist();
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
