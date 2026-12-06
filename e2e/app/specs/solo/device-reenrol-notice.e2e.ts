import { browser, expect } from "@wdio/globals";
import {
  byText,
  gone,
  NET_WAIT_MS,
  resolveIntent,
  switchTo,
  waitUntil,
} from "../../../walk/helpers.ts";
import { BUDDY, inBuddy, openSettings } from "../../../walk/nav.ts";
import { type Peer, stopFleet } from "../../fleet.ts";
import { openCommunity } from "../../journeys.ts";
import { applySkin, LINKED_SHEET, servedSkinShown, skinShown } from "../../journeys_skins.ts";
import { expectPostingDisabled } from "../../posting.ts";
import { shot } from "../../shots.ts";
import {
  COMMUNITY,
  deviceView,
  ME,
  openInbox,
  retireDeviceKey,
  reviewSays,
  unlockAgain,
} from "./device-reenrol.fixture.ts";

/** A reset from Dee can arrive when her persistent outbox resumes. */
async function declineSessionReset(): Promise<boolean> {
  const title = await browser.$(".intent-dialog .modal-title");
  if (!(await title.isDisplayed()) || (await title.getText()) !== "Accept session reset")
    return false;
  expect(await resolveIntent(browser, { passphrase: ME.passphrase, cancel: true })).toBe(
    "cancelled"
  );
  return true;
}

describe("the community notice follows a restored device through re-enrolment (S7d-keys.10)", function () {
  this.timeout(1_200_000);
  const me = ME;
  const peers: Peer[] = [];

  after(async () => {
    await stopFleet(peers);
  });

  it("offers re-enrolment, shows the hold, and clears the notice when posting resumes", async () => {
    const { dee, copy } = await retireDeviceKey(peers);
    await servedSkinShown(browser);
    const skinBeforeReload = (await browser.execute(LINKED_SHEET)) as string;
    await browser.refresh();
    await skinShown(browser, skinBeforeReload);
    await resolveIntent(browser, {
      passphrase: me.passphrase,
      cancel: true,
      appearMs: NET_WAIT_MS,
    });
    const inboxSymbiosis = await openInbox("Symbiosis", "tab");
    await browser.keys("Escape");
    await gone(browser, ".notification-panel");
    await copy.pause();
    await unlockAgain();
    await resolveIntent(browser, {
      passphrase: me.passphrase,
      cancel: true,
      appearMs: NET_WAIT_MS,
    });

    await openCommunity(browser, COMMUNITY);
    const enrolSelector = "button.community-device-enrol";
    const noticeSelector = "#community-device-status-notice";
    const availableNotice = "This device can't post here until it is enrolled again.";
    await expect(await browser.$(noticeSelector)).toHaveText(availableNotice);
    const availableEnrol = await browser.$(enrolSelector);
    await expect(availableEnrol).toBeEnabled();
    await expect(availableEnrol).toHaveAttribute("aria-disabled", "false");
    const availableOpacity = Number((await availableEnrol.getCSSProperty("opacity")).value);
    await expectPostingDisabled("Re-enrol this device to post here.");
    await shot("community-needs-reenrol-notice-available");

    // The re-enrolment is committed while the unlock barrier cannot pass:
    // it passes only on a frontier answer from a known ring peer and retries
    // with no time limit while none answers (rekindle-node
    // host/adapters/governance/unlock_barrier_loop.rs:1-12, :134), and a
    // write is held while it has not passed (rekindle-governance-runtime
    // unlock_barrier.rs:156-159, apply.rs:265-290). With both ring peers
    // paused (the peer now; the copy since the previous unlock), the original's
    // third unlock raises the review again and its commit is held until
    // they resume.
    await dee.pause();
    await unlockAgain();
    expect(await reviewSays(browser)).toContain("this device's key in every community");
    expect(await resolveIntent(browser, { passphrase: me.passphrase, appearMs: NET_WAIT_MS })).toBe(
      "committed"
    );
    await openCommunity(browser, COMMUNITY);
    await waitUntil(async () => (await deviceView())?.held === true, NET_WAIT_MS, "").catch(() => {
      throw new Error("the committed re-enrolment was never held while every ring peer was paused");
    });
    const heldReason = "A re-enrolment for this device is already waiting for catch-up.";
    expect((await deviceView())?.status).toBe("needsReenrol");
    expect((await deviceView())?.disabledReason).toBe(heldReason);
    const heldLine = await byText(browser, noticeSelector, heldReason, NET_WAIT_MS);
    await expect(heldLine).toHaveAttribute("role", "status");
    const enrol = await browser.$(enrolSelector);
    await expect(enrol).toBeDisabled();
    await expect(enrol).toHaveAttribute("disabled");
    await expect(enrol).toHaveAttribute("aria-disabled", "true");
    await expect(enrol).toHaveAttribute("aria-describedby", "community-device-status-notice");
    await expect(enrol).toHaveAttribute("title", heldReason);
    expect(Number((await enrol.getCSSProperty("opacity")).value)).toBeLessThan(availableOpacity);
    const visibleText = await browser.execute(() => document.body.innerText);
    expect(visibleText.split(heldReason)).toHaveLength(2);
    expect(visibleText).not.toContain(availableNotice);
    expect(visibleText).not.toContain("Re-enrolling this device");
    const heldPostingReason = "You can post here once the waiting re-enrolment catches up.";
    const heldComposer = await browser.$("textarea.message-input-field");
    await expect(heldComposer).toHaveAttribute("placeholder", heldPostingReason);
    await expect(heldComposer).toHaveAttribute("aria-description", heldPostingReason);
    await shot("community-needs-reenrol-notice-held");
    await expectPostingDisabled(heldPostingReason);
    await shot("catch-up-reenrolling");

    // The ring peers return: the barrier passes, the op signs and lands.
    await dee.resume();
    await copy.resume();

    // The Host's "Signing stopped" alert is one alert (de-duplicated by its
    // id) through the reload and three unlocks, in the inbox Alloy's
    // Rekindle menu opens.
    await inBuddy(browser);
    await waitUntil(
      async () => {
        await declineSessionReset();
        const view = await deviceView();
        return view?.status === "enrolled" && !view.held;
      },
      NET_WAIT_MS * 2,
      "the Host did not complete the held re-enrolment after the ring peers resumed"
    );
    await declineSessionReset();
    await openSettings(browser, "Appearance").catch(async (error: unknown) => {
      if (!(await declineSessionReset())) throw error;
      await openSettings(browser, "Appearance");
    });
    const alloy = await applySkin(browser, me, "Alloy");
    await switchTo(browser, BUDDY);
    await skinShown(browser, alloy);
    await declineSessionReset();
    const inboxAlloy = await openInbox("Alloy", "menu");
    const alerts = (await browser.execute(
      () =>
        Array.from(document.querySelectorAll(".notification-panel .notification-item")).filter(
          (n) => (n.textContent ?? "").includes("Signing stopped")
        ).length
    )) as number;
    console.log(`[reenrol] Signing stopped alerts shown: ${alerts}`);
    await shot("signing-stopped-alloy");
    expect({ alerts, inboxSymbiosis, inboxAlloy }).toEqual({
      alerts: 1,
      inboxSymbiosis: true,
      inboxAlloy: true,
    });

    // The notice disappears once the Host reports the device enrolled again.
    // Read the notice before the Host's view to detect a premature change.
    // The final assertion allows time for the Host's event to reach the window.
    await openCommunity(browser, COMMUNITY);
    const disagreements: string[] = [];
    await waitUntil(
      async () => {
        const line = (
          (await browser.execute(
            (selector: string) => document.querySelector(selector)?.textContent ?? "",
            noticeSelector
          )) as string
        ).trim();
        const view = await deviceView();
        if (view?.status === "needsReenrol" && view.held && line !== heldReason)
          disagreements.push(`line "${line}" gone while the Host still held the op`);
        return view?.status === "enrolled" && !view.held;
      },
      NET_WAIT_MS * 2,
      "the Host did not restore the device to enrolled and clear its held re-enrolment"
    );
    await expect(await browser.$(noticeSelector)).not.toExist();
    const composer = await browser.$("textarea.message-input-field");
    await expect(composer).toBeEnabled();
    await expect(composer).toHaveAttribute("aria-disabled", "false");
    await shot("catch-up-cleared");
    expect(disagreements).toEqual([]);
  });
});
