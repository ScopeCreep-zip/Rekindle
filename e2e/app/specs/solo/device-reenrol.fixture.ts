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
import { BUDDY, inBuddy, LOGIN, menu } from "../../../walk/nav.ts";
import {
  type Peer,
  peerChannelId,
  peerJoinCommunity,
  peerRequestFriend,
  peerReviewed,
  startClone,
  startFleet,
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
import { pressSkinControl } from "../../journeys_skins.ts";
import { painted } from "../../painted.ts";

export const COMMUNITY = "Restore Hall";

/**
 * The inbox opened as the pack offers it (contract alerts: Symbiosis's
 * notifications tab, every main skin's Rekindle menu item, each the Host's
 * openNotifications), shown and seen (hiding it changes its pixels,
 * painted.ts): whether it is seen, logged with the pack.
 */
export async function openInbox(pack: string, how: "tab" | "menu"): Promise<boolean> {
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
export async function unlockAgain(): Promise<void> {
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
export async function reviewSays(b: typeof browser): Promise<string> {
  return ((await (await shown(b, ".intent-dialog", NET_WAIT_MS)).getText()) ?? "").replace(
    /\s+/g,
    " "
  );
}

/** The real Host's device and unlock-barrier view for Restore Hall. */
export async function deviceView() {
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

export const ME: User = { ...newUser("restore"), displayName: "Ari" };

/** Retire the original's shared key and leave its re-enrolment review open. */
export async function retireDeviceKey(peers: Peer[]) {
  const me = ME;
  await createIdentity(browser, me);
  // Dee, a friend over the CLI: later her session reset is a second
  // review the Host holds, beside the re-enrolment.
  const fleet = await startFleet(["Dee"]);
  peers.push(...fleet);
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
  const dataRoot = (browser.requestedCapabilities as Record<string, unknown>)["rekindle:dataRoot"];
  if (typeof dataRoot !== "string")
    throw new Error("the launcher handed no rekindle:dataRoot capability");

  // The copy: Ari's own files on a second daemon, unlocked with her
  // passphrase; it must hold the community before it re-enrols in it. A
  // backup is taken of a locked root (as the netsim locks the node before
  // its snapshot): copying the live one raced Veilid's own files (ENOENT).
  await logOut(browser, me);
  const copy = await startClone("Ari's copy", { dataRoot, passphrase: me.passphrase });
  peers.push(copy);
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
  // Check publication as well as the local row: Dee must see the signed
  // channel before the copy is brought back to the network.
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
  return { dee, copy, said };
}
