import { browser, expect } from "@wdio/globals";
import {
  byText,
  gone,
  NET_WAIT_MS,
  resolveIntent,
  shown,
  switchTo,
  waitUntil,
} from "../../../walk/helpers.ts";
import { BUDDY, SETTINGS } from "../../../walk/nav.ts";
import { pageLog, recordPage } from "../../../walk/probe.ts";
import { type Peer, peerReviewed, stopFleet } from "../../fleet.ts";
import { LINKED_SHEET, servedSkinShown, skinShown } from "../../journeys_skins.ts";
import { shot } from "../../shots.ts";
import {
  deviceView,
  ME,
  openInbox,
  retireDeviceKey,
  reviewSays,
  unlockAgain,
} from "./device-reenrol.fixture.ts";

describe("a restored copy re-enrols the device: the original is told and offered its own re-enrolment (S7d-keys.10)", function () {
  this.timeout(1_200_000);
  const me = ME;
  const peers: Peer[] = [];

  after(async () => {
    await stopFleet(peers);
  });

  it("the copy's re-enrolment retires the shared key: the Host's re-enrol review at once, and Signing stopped", async () => {
    const { dee, copy, said } = await retireDeviceKey(peers);
    const buddyTree = '[data-skin-window="main"] .skin-tree';
    await servedSkinShown(browser);
    await shown(browser, buddyTree, NET_WAIT_MS);
    const skinBeforeReload = (await browser.execute(LINKED_SHEET)) as string;
    await shot("reenrol-review");
    expect(said).toContain("this device's key in every community");
    expect(said).toContain("this device's key is retired at seq");
    expect((await deviceView())?.status).toBe("needsReenrol");

    // The review is the Host's, held (standing heldReviews on every subscribe
    // and resume): a reload of the buddy list shows it again. It is the
    // buddy list's alone, so a window opened now shows no copy of it, and the
    // buddy list still does.
    await browser.refresh();
    await skinShown(browser, skinBeforeReload);
    await shown(browser, buddyTree, NET_WAIT_MS);
    expect(await reviewSays(browser)).toContain("this device's key in every community");
    await shot("reenrol-review-after-reload");
    await browser.execute(async () => {
      const { invoke } = (
        window as unknown as {
          __TAURI_INTERNALS__: { invoke(cmd: string, args: unknown): Promise<unknown> };
        }
      ).__TAURI_INTERNALS__;
      await invoke("open_settings_window", { tab: null });
    });
    await switchTo(browser, SETTINGS, NET_WAIT_MS);
    await shown(browser, ".form-tabs", NET_WAIT_MS);
    expect(await browser.execute(() => document.querySelector(".intent-dialog") === null)).toBe(
      true
    );
    await shot("reenrol-review-not-in-new-window");
    await switchTo(browser, BUDDY, NET_WAIT_MS);
    expect(await reviewSays(browser)).toContain("this device's key in every community");

    // Cancelled, it is gone; the Host raises it again at the next unlock,
    // until it is committed.
    expect(
      await resolveIntent(browser, {
        passphrase: me.passphrase,
        cancel: true,
        appearMs: NET_WAIT_MS,
      })
    ).toBe("cancelled");
    await gone(browser, ".intent-dialog", NET_WAIT_MS);
    await shot("reenrol-review-cancelled");
    // With the review answered, the Host's alert, as served, in the inbox
    // Symbiosis's notifications tab opens; Escape closes it.
    const inboxSymbiosis = await openInbox("Symbiosis", "tab");
    const alert = await byText(
      browser,
      ".notification-panel .notification-item",
      "Signing stopped",
      NET_WAIT_MS * 2
    );
    console.log(`[reenrol] alert: ${(await alert.getText()).replace(/\s+/g, " ").slice(0, 200)}`);
    await shot("signing-stopped");
    // Where focus is when Escape is pressed (the panel takes it on open).
    const focused = (await browser.execute(() => {
      const el = document.activeElement;
      return el ? `${el.tagName.toLowerCase()}.${el.className}`.slice(0, 120) : "none";
    })) as string;
    console.log(`[reenrol] focus before Escape: ${focused}`);
    // Escape belongs to the topmost layer: a review raised over the open
    // inbox takes the first press and only it closes; the inbox stays, and
    // the next press closes the inbox. The review is Report Bug's
    // (Symbiosis's Help menu: dto/skin_menu.rs:105-106 → host/skin/actions.rs:426
    // ShellOp::ReportBug → app_menu.actions.ts:25 openExternalUrl, a
    // TrustChanging intent, always reviewed: gate.rs:4-12), chosen by keyboard
    // so no press lands outside the inbox; Escape cancels it, so nothing opens.
    const help = await shown(browser, '[data-skin-action="menu:help"]', NET_WAIT_MS);
    await browser.execute((node: HTMLElement) => node.focus(), help as unknown as HTMLElement);
    await browser.keys("Enter");
    const report = await byText(browser, ".menu-dropdown-item", "Report Bug", NET_WAIT_MS);
    await browser.execute((node: HTMLElement) => node.focus(), report as unknown as HTMLElement);
    await browser.keys("Enter");
    await shown(browser, ".intent-dialog", NET_WAIT_MS);
    expect(await (await browser.$(".notification-panel")).isDisplayed()).toBe(true);
    await shot("review-over-inbox");
    await browser.keys("Escape");
    await gone(browser, ".intent-dialog", NET_WAIT_MS);
    expect(await (await browser.$(".notification-panel")).isDisplayed()).toBe(true);
    console.log("[reenrol] Escape closed the review over the inbox only");
    await shot("inbox-after-review-escape");
    await browser.keys("Escape");
    await gone(browser, ".notification-panel");
    // Until device pairing (plan E5.3) gives each device of one identity its
    // own route, the original and the copy both write Ari's profile route
    // subkey, and a friend's 1:1 frame goes to whichever route the network
    // holds (dre17: the copy's write won, so Dee's reset reached the copy).
    // This step is about the original's held reviews, not that race: the
    // copy stays offline for the rest of this test, and the
    // original's unlock publishes its route over the copy's (a set after a
    // Superseded answer is written above the newer value it learned).
    await copy.pause();
    await unlockAgain();
    expect(await reviewSays(browser)).toContain("this device's key in every community");

    // A second held review: Dee resets her session with Ari, so Ari's Host
    // also holds AcceptSessionReset. The dialog shows the first held (the
    // re-enrolment); its answer must resolve that review only (its holdId),
    // and the session reset must then show.
    const deeFriends = (await dee.cli(["friend", "list"])) as
      | { publicKey?: string; displayName?: string }[]
      | null;
    const ariKey =
      (deeFriends ?? []).find((f) => f.displayName === me.displayName)?.publicKey ??
      (deeFriends ?? [])[0]?.publicKey;
    if (!ariKey) throw new Error("the peer could not find the original device in its friend list");
    // The second review is gated on the Host's own event: the window's
    // channel delivers an IntentPending whose review is acceptSessionReset
    // (walk/probe.ts wraps the channel's callback), while the re-enrolment
    // is still the review on show. Only then is the first one answered.
    await recordPage(browser, [], ['"kind":"acceptSessionReset"']);
    await peerReviewed(dee, ["friend", "reset-session", "--friend", ariKey]);
    await waitUntil(
      async () => /\+\d+ms event /.test(await pageLog(browser)),
      NET_WAIT_MS,
      "the Host did not hold Dee's session reset while re-enrolment was still open (if Ari's published route was still the copy's, the reset went to the copy: plan E5.3)"
    );
    // The probe really saw the channel (a wrapper on invoke once saw nothing):
    // every delivery it logged before the gate, by kind.
    const seen = (await pageLog(browser)).split(" ; ").filter((line) => /^\+\d+ms /.test(line));
    console.log(
      `[reenrol] probe saw ${seen.length} channel deliveries before the gate, ${seen.filter((l) => / event /.test(l)).length} of them acceptSessionReset`
    );
    expect(seen.filter((l) => / event /.test(l)).length).toBeGreaterThan(0);
    expect(await reviewSays(browser)).toContain("this device's key in every community");
    await shot("two-held-reviews");

    // Answered (cancelled): the dialog answers the review it shows (its
    // holdId). The re-enrolment comes back at the next unlock, below. Its
    // Cancel is pressed directly: the dialog stays open, showing the session
    // reset still held, so resolveIntent's wait for it to close cannot hold.
    await (await shown(browser, ".intent-dialog .sec-btn-secondary", NET_WAIT_MS)).click();
    console.log("[reenrol] the re-enrolment review was cancelled");
    // Only the re-enrolment resolved: the session reset is now the review on
    // show. A second re-enrolment review in its place (a duplicate raise) is
    // named as such.
    let next = "";
    await waitUntil(
      async () => {
        next = (
          (await (await browser.$(".intent-dialog")).getText().catch(() => "")) ?? ""
        ).replace(/\s+/g, " ");
        // The probe above saw the Host hold the session reset (its
        // acceptSessionReset review) while the re-enrolment was on show, so
        // the next review shown is that one: anything but the re-enrolment.
        return next !== "" && !next.includes("this device's key in every community");
      },
      NET_WAIT_MS,
      ""
    ).catch(() => {
      throw new Error(
        next.includes("this device's key in every community")
          ? "after its Cancel a re-enrolment review is still on show: a duplicate raise, not the held session reset"
          : `after the re-enrolment was answered the session reset review never showed (on show: ${next.slice(0, 200) || "nothing"})`
      );
    });
    await shot("session-reset-review-after-answer");
    // Cancelled, it leaves too.
    expect(
      await resolveIntent(browser, {
        passphrase: me.passphrase,
        cancel: true,
        appearMs: NET_WAIT_MS,
      })
    ).toBe("cancelled");
    await gone(browser, ".intent-dialog", NET_WAIT_MS);
    await shot("reenrol-review-done");

    expect(inboxSymbiosis).toBe(true);
  });
});
