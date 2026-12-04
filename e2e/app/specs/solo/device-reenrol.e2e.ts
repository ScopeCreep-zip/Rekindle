// Plan E3.2 S7d-keys.10 (frontend half), the path the lead set
// (2026-11-26): a copy of Ari's data root (a restored backup) starts on a
// peer and re-enrols the device: the copy retires the device key both
// copies share and endorses a fresh one, as one DeviceReEnrol op (ADR 0022
// rule 4). The app, the original, sees its own key retired through its
// own-record watch (.9): the Host's "Signing stopped" alert, then the Host's
// ReEnrolDevice review at the next unlock (TrustChanging, every word the
// Host's), and a held deviceReEnrol op shows the Host's reason beside the
// disabled enrolment control.
//
// Also the held review's standing (part 2b): it survives a reload; it is the
// buddy list's (the Host addresses backend reviews to the buddy list alone,
// event_dispatch audience), so a window opened later shows no copy of it; a
// cancel clears it and the Host raises it again at the next unlock, and the
// alert is shown once. With a
// second held review (Dee, a CLI friend, resets her session: the Host holds
// AcceptSessionReset), the answer to the review on show resolves that one
// only (its holdId), and the other shows next.
//
// Its contract
// (contract-s7dk10b-2026-11-26.md): `rekindle community re-enrol-device`
// (no community flag: one DeviceReEnrol in every community the data root
// holds; TrustChanging, so `--force` is refused), the alert "Signing
// stopped", the review IntentKind::ReEnrolDevice raised by the Host at the
// unlock barrier (subject "this device's key in every community"), and the
// final Host view with the device enrolled and no re-enrolment held.

import { browser, expect } from "@wdio/globals";
import {
  byText,
  gone,
  NET_WAIT_MS,
  resolveIntent,
  shown,
  switchTo,
  typeInto,
  waitUntil,
} from "../../../walk/helpers.ts";
import { BUDDY, inBuddy, LOGIN, menu, openSettings, SETTINGS } from "../../../walk/nav.ts";
import { pageLog, recordPage } from "../../../walk/probe.ts";
import {
  type Peer,
  peerChannelId,
  peerJoinCommunity,
  peerRequestFriend,
  peerReviewed,
  startClone,
  startFleet,
  stopFleet,
} from "../../fleet.ts";
import {
  acceptRequest,
  createCommunity,
  createIdentity,
  createInvite,
  friendCode,
  logOut,
  newUser,
  openCommunity,
  pendingRequest,
  type User,
} from "../../journeys.ts";
import {
  applySkin,
  LINKED_SHEET,
  pressSkinControl,
  servedSkinShown,
  skinShown,
} from "../../journeys_skins.ts";
import { painted } from "../../painted.ts";
import { expectPostingDisabled } from "../../posting.ts";
import { shot } from "../../shots.ts";

const COMMUNITY = "Restore Hall";

/**
 * The inbox opened as the pack offers it (contract alerts: Symbiosis's
 * notifications tab, every main skin's Rekindle menu item, each the Host's
 * openNotifications), shown and seen (hiding it changes its pixels,
 * painted.ts): whether it is seen, logged with the pack.
 */
async function openInbox(pack: string, how: "tab" | "menu"): Promise<boolean> {
  await switchTo(browser, BUDDY);
  // The tab toggles the inbox panel (S7d-keys.10), no view of its own.
  if (how === "tab") await pressSkinControl(browser, "notifications");
  else await menu(browser, "Rekindle", "Notifications");
  await shown(browser, ".notification-panel", NET_WAIT_MS);
  // A dialog takes focus when it opens (WAI-ARIA), from the tab and the menu alike.
  let focus = "";
  await waitUntil(
    async () => {
      focus = (await browser.execute(() => {
        const el = document.activeElement;
        const inPanel = !!el && !!el.closest(".notification-panel");
        return `${inPanel ? "in panel" : "outside"}: ${el ? `${el.tagName.toLowerCase()}.${el.className}`.slice(0, 80) : "none"}`;
      })) as string;
      return focus.startsWith("in panel");
    },
    2_000,
    ""
  ).catch(() => undefined);
  console.log(`[reenrol] ${pack} inbox (${how}) focus: ${focus}`);
  if (!focus.startsWith("in panel"))
    throw new Error(`the ${pack} inbox (${how}) did not take focus: ${focus}`);
  const paint = await painted(browser, ".notification-panel");
  console.log(`[reenrol] ${pack} inbox (${how}) painted: ${JSON.stringify(paint)}`);
  return paint.total > 0 && paint.changed >= paint.total / 2;
}
/** The channel the original creates after the copy: the governance op the copy lacks. */
const AFTER_COPY = "after-the-copy";

/** The CLI subcommand that commits ReEnrolDevice on the copy (.10 part 2). */
const REENROL = ["community", "re-enrol-device"];

async function copyDeviceStatus(copy: Peer): Promise<"enrolled" | "needsReenrol"> {
  const detail = (await copy.cli(["community", "info", "--community", COMMUNITY])) as {
    device_status: "enrolled" | "needsReenrol";
  };
  return detail.device_status;
}

/** Log off and unlock again (the Host raises held reviews at the unlock barrier). */
async function unlockAgain(): Promise<void> {
  await logOut(browser, ME);
  await unlock();
  await inBuddy(browser);
}

/** Unlock from the login window. */
async function unlock(): Promise<void> {
  await switchTo(browser, LOGIN, NET_WAIT_MS);
  await typeInto(
    await shown(browser, 'form.login-container input[type="password"]'),
    ME.passphrase
  );
  const submit = await browser.$('form.login-container button[type="submit"]');
  await submit.waitForEnabled({
    timeout: NET_WAIT_MS,
    timeoutMsg: "Unlock stayed disabled (Connecting…)",
  });
  await submit.click();
}

/** What the review the window shows says, once it shows. */
async function reviewSays(b: typeof browser): Promise<string> {
  return ((await (await shown(b, ".intent-dialog", NET_WAIT_MS)).getText()) ?? "").replace(
    /\s+/g,
    " "
  );
}

/** The real Host's device and unlock-barrier view for Restore Hall. */
async function deviceView() {
  return browser.execute(
    async (name: string, publishedChannel: string) => {
      const { invoke } = (
        window as unknown as {
          __TAURI_INTERNALS__: {
            invoke(command: string): Promise<{
              value: {
                name: string;
                deviceStatus: "enrolled" | "needsReenrol";
                deviceReEnrol: { disabledReason: string | null };
                catchUp?: { pending: { kind: string }[] };
                channels: { name: string }[];
                opPublications?: Record<string, unknown>;
              }[];
            }>;
          };
        }
      ).__TAURI_INTERNALS__;
      const community = (await invoke("get_community_details")).value.find(
        (item) => item.name === name
      );
      if (!community) return null;
      const publishing =
        (community.catchUp?.pending.length ?? 0) > 0 ||
        Object.keys(community.opPublications ?? {}).length > 0;
      return {
        status: community.deviceStatus,
        held: community.catchUp?.pending.some((op) => op.kind === "deviceReEnrol") ?? false,
        disabledReason: community.deviceReEnrol.disabledReason,
        publishing,
        publishedChannel:
          !publishing && community.channels.some((channel) => channel.name === publishedChannel),
      };
    },
    COMMUNITY,
    AFTER_COPY
  );
}

const ME: User = { ...newUser("restore"), displayName: "Ari" };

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

describe("a restored copy re-enrols the device: the original is told and offered its own re-enrolment (S7d-keys.10)", function () {
  this.timeout(1_200_000);
  const me = ME;
  let peers: Peer[] = [];

  after(async () => {
    await stopFleet(peers);
  });

  it("the copy's re-enrolment retires the shared key: the Host's re-enrol review at once, and Signing stopped", async () => {
    await createIdentity(browser, me);
    // Dee, a friend over the CLI: later her session reset is a second
    // review the Host holds, beside the re-enrolment.
    const fleet = await startFleet(["Dee"]);
    peers = [...fleet];
    const [dee] = fleet;
    if (!dee) throw new Error("Dee's daemon did not start");
    const hello = "hello from Dee";
    await peerRequestFriend(dee, await friendCode(browser), hello);
    await pendingRequest(browser, hello);
    await acceptRequest(browser, me, hello);
    await createCommunity(browser, me, COMMUNITY);
    await openCommunity(browser, COMMUNITY);
    // Dee is a member too: a re-enrolment does not write the old record, so
    // the original learns of it from another member who merged the op and
    // carries its locator (the netsim's cloned-root case has four nodes).
    // She is admitted (her row shows) before the copy is taken.
    await peerJoinCommunity(dee, await createInvite(browser, me, 1));
    await waitUntil(
      async () => (await browser.$$(".member-item[data-pseudonym]")).length >= 2,
      NET_WAIT_MS * 2,
      "Dee's member row never showed in Ari's community"
    );
    await waitUntil(
      async () => (await deviceView())?.publishing === false,
      NET_WAIT_MS * 2,
      "Ari's Host still had unpublished writes before taking the copy"
    );
    const dataRoot = (browser.requestedCapabilities as Record<string, unknown>)[
      "rekindle:dataRoot"
    ];
    if (typeof dataRoot !== "string")
      throw new Error("the launcher handed no rekindle:dataRoot capability");

    // The copy: Ari's own files on a second daemon, unlocked with her
    // passphrase; it must hold the community before it re-enrols in it. A
    // backup is taken of a locked root (as the netsim locks the node before
    // its snapshot): copying the live one raced Veilid's own files (ENOENT).
    await logOut(browser, me);
    const copy = await startClone("Ari's copy", { dataRoot, passphrase: me.passphrase });
    peers = [...peers, copy];
    expect(await copyDeviceStatus(copy)).toBe("enrolled");

    // A copy that matches its own published record has nothing to re-enrol
    // (the Host answers "this device's key needs no re-enrolment"). As in the
    // netsim's cloned-root case, the original moves on while the copy is
    // offline: a governance op of her own (a new channel) puts the copy
    // behind its own record, so at its next unlock its Host finds the copy
    // and holds the re-enrolment, and the CLI commits it.
    await copy.pause();
    await unlock();
    await inBuddy(browser);
    await openCommunity(browser, COMMUNITY);
    await (await shown(browser, '[title="Create Channel"]')).click();
    await typeInto(await shown(browser, 'input[placeholder="Channel name..."]'), AFTER_COPY);
    await (await browser.$('.modal-container button[type="submit"]')).click();
    await resolveIntent(browser, { passphrase: me.passphrase, appearMs: 3000 });
    await gone(browser, 'input[placeholder="Channel name..."]', NET_WAIT_MS);
    await byText(browser, ".channel-item", AFTER_COPY, NET_WAIT_MS);
    // The local row can be visible while the write is held. Dee must see
    // the signed channel before the copy is brought back to the network.
    await waitUntil(
      async () => Boolean(await peerChannelId(dee, COMMUNITY, AFTER_COPY)),
      NET_WAIT_MS * 2,
      `Dee never received Ari's #${AFTER_COPY} while the copy was offline`
    );
    await waitUntil(
      async () => (await deviceView())?.publishedChannel === true,
      NET_WAIT_MS * 2,
      "Ari's Host never finished publishing the new channel on its own record"
    );
    await copy.resume();
    await waitUntil(
      async () => (await copyDeviceStatus(copy)) === "needsReenrol",
      NET_WAIT_MS * 2,
      "the copy's Host never reported needsReenrol after reading its own newer record"
    );
    await peerReviewed(copy, REENROL);
    console.log("[reenrol] the copy's re-enrolment was accepted");

    // The original's own-record watch finds its key retired: the Host raises
    // its ReEnrolDevice review (TrustChanging) at once, over the buddy list,
    // in the Host's words (and its "Signing stopped" alert, seen once the
    // review is answered).
    await inBuddy(browser);
    const said = await reviewSays(browser);
    console.log(`[reenrol] review: ${said.slice(0, 400)}`);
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
    // copy stays offline from here to the ring-peer step below, and the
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
    if (!ariKey)
      throw new Error(`Dee's friend list has no Ari: ${JSON.stringify(deeFriends).slice(0, 200)}`);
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
    console.log(`[reenrol] next held review: ${next.slice(0, 300)}`);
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

    await openCommunity(browser, COMMUNITY);
    const enrolSelector = "button.community-device-enrol";
    const noticeSelector = "#community-device-status-notice";
    const availableNotice = "This device can't post here until it is enrolled again.";
    await expect(await browser.$(noticeSelector)).toHaveText(availableNotice);
    const availableEnrol = await browser.$(enrolSelector);
    await expect(availableEnrol).toBeEnabled();
    await expect(availableEnrol).toHaveAttribute("aria-disabled", "false");
    const availableOpacity = Number((await availableEnrol.getCSSProperty("opacity")).value);

    // The re-enrolment is committed while the unlock barrier cannot pass:
    // it passes only on a frontier answer from a known ring peer and retries
    // with no time limit while none answers (rekindle-node
    // host/adapters/governance/unlock_barrier_loop.rs:1-12, :134), and a
    // write is held while it has not passed (rekindle-governance-runtime
    // unlock_barrier.rs:156-159, apply.rs:265-290). With both ring peers
    // paused (Dee now; the copy since the session-reset step above), Ari's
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
    await expectPostingDisabled("Re-enrol this device to post here.");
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

    // Read the normal Host view from the real app: the device is enrolled
    // again and the unlock barrier no longer holds its op; the reason for
    // the hold is replaced by the enrolled status. Read the notice before
    // the Host's view to detect a premature change. The final assertion
    // allows time for the Host's event to reach the window.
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
        if (view?.held === true && line !== heldReason)
          disagreements.push(`line "${line}" gone while the Host still held the op`);
        return view?.status === "enrolled" && !view.held;
      },
      NET_WAIT_MS * 2,
      "the Host did not restore the device to enrolled and clear its held re-enrolment"
    );
    await expect(await browser.$(noticeSelector)).toHaveText("This device is enrolled.");
    const composer = await browser.$("textarea.message-input-field");
    await expect(composer).toBeEnabled();
    await expect(composer).toHaveAttribute("aria-disabled", "false");
    await shot("catch-up-cleared");
    expect(disagreements).toEqual([]);
  });
});
