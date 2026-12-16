// Two devices: a group DM of three (rekindle-types group_dm::MIN_MEMBERS).
// Alice (Mac) runs a headless third member, Cara, beside her app (fleet.ts:
// rekindled driven by the rekindle CLI, on the same live Veilid network);
// Bob (Linux) is in his own app. Alice creates the group with Bob and Cara,
// both accept, and each message is seen by the other two. The steps sync
// through the group itself, so no baton is needed.

import { browser, expect } from "@wdio/globals";
import {
  byText,
  gone,
  NET_WAIT_MS,
  press,
  resolveIntent,
  shown,
  switchTo,
  typeAndSend,
  waitUntil,
} from "../../../walk/helpers.ts";
import { BUDDY, inBuddy } from "../../../walk/nav.ts";
import { isAlice, peer, sendSignal, step, user, waitForSignal } from "../../cross.ts";
import {
  DEADLINE_MS,
  judgeLocal,
  mark,
  PEER_PACE_MS,
  seeStamped,
  stamped,
} from "../../cross-latency.ts";
import {
  type Peer,
  peerAcceptGroup,
  peerReviewed,
  peerSendGroup,
  startFleet,
  stopFleet,
} from "../../fleet.ts";
import { groupCallButton, nativeRingCounts } from "../../group_ring.ts";
import { appRoster, inviteGroupMember } from "../../group-journeys.ts";
import { createGroup, friendRow, friendsView, openGroup } from "../../journeys.ts";
import { befriendFleet } from "../../social.ts";

const GROUP = "Cross-device Group";
const FROM_ALICE = "Alice in the cross-device group";
const FROM_BOB = "Bob in the cross-device group";
const FROM_CARA = "Cara in the cross-device group";
const FIRST_CARA_POST_SEEN = "Bob saw Cara's first cross-device group post";
const DEPARTURE_SEEN = "Bob saw Cara leave the cross-device group";
const CARA_REJOINED = "Cara after rejoining the cross-device group";
const BOB_REPLY = "Bob to Cara after she rejoined";
const REPLY_SEEN = "Alice confirmed Cara received Bob's reply";

// A held group ring's life (`RING_DURATION_MS`, rekindle-calls
// signaling/outbound.rs): a leg confirms inside it or ends Not reached, and
// the caller's re-offers run only inside it, so it is the confirmation's
// deadline.
const RING_MS = 30_000;
const banner = ".group-call-incoming-banner";
const legs = ".group-ring-legs";
const legIn = (state: "confirmed" | "notReached"): string => `${legs} [data-ring-state="${state}"]`;
const RING_SETTLED = "the cross-device group ring settled";
const RING_ENDED = "the cross-device group ring ended";

const inviteCard = `article[aria-label="Invite to ${GROUP}"]`;
const composer = `[role="combobox"][aria-label="Message ${GROUP}"]`;
// A post's label is "<sender>: <body> t=<send time>".
const message = (body: string): string => `[role="log"] article[aria-label*=": ${body} t="]`;

async function send(body: string): Promise<void> {
  await typeAndSend(browser, composer, stamped(body));
  await resolveIntent(browser, { passphrase: user.passphrase, appearMs: 1500 });
}

/** See a member's stamped post and judge its hop. */
async function see(body: string): Promise<string> {
  return seeStamped(`group ${body}`, message(body), body, DEADLINE_MS.group, PEER_PACE_MS * 2);
}

async function caraReceived(cara: Peer, groupId: string, body: string): Promise<void> {
  await waitUntil(
    async () => {
      const rows = (await cara.cli(["group", "messages", groupId])) as { body: string }[];
      return rows.some((row) => row.body.startsWith(`${body} t=`));
    },
    NET_WAIT_MS * 2,
    `Cara never received "${body}"`
  );
}

describe("cross-device group DM of three", function () {
  this.timeout(1_800_000);
  let fleet: Peer[] = [];
  let groupId = "";
  let callId = "";
  let bobGroupWindow = "";
  let ringStarted = 0;

  after(async () => {
    await stopFleet(fleet);
    fleet = [];
  });

  if (isAlice) {
    step("group-create", async () => {
      fleet = await startFleet(["Cara"]);
      await befriendFleet(browser, user, fleet);
      await friendRow(browser, peer);
      await createGroup(browser, user, GROUP, [peer, "Cara"]);
      groupId = await peerAcceptGroup(fleet[0], GROUP);
      await openGroup(browser, GROUP);
      expect(await browser.getWindowHandle()).toBe(`chat-g${groupId}`);
      return `created ${GROUP} with ${peer} and Cara; Cara accepted`;
    });
    step("group-messages", async () => {
      // Bob posts only after he has seen Alice's post, so his post arriving
      // here also proves hers reached the other machine.
      await send(FROM_ALICE);
      await caraReceived(fleet[0], groupId, FROM_ALICE);
      const bob = await see(FROM_BOB);
      await caraReceived(fleet[0], groupId, FROM_BOB);
      await peerSendGroup(fleet[0], groupId, stamped(FROM_CARA));
      const cara = await see(FROM_CARA);
      return `${peer} and Cara received Alice's post; Alice and Cara received ${peer}'s (${bob}); Alice saw Cara's (${cara})`;
    });
    // A held group call across the machines (defect 156, ADR 0026): Bob's
    // leg is confirmed once his app shows the ring. Cara is a daemon with no
    // window, and only a desktop's stream can show a ring (rekindle-node
    // host/api.rs `desktop_events`), so her leg ends Not reached.
    step("group-call-rings", async () => {
      await switchTo(browser, `chat-g${groupId}`, NET_WAIT_MS);
      await press(browser, await groupCallButton(browser, "start"));
      await press(
        browser,
        await byText(browser, ".modal-footer button.form-btn-primary", "Call", NET_WAIT_MS)
      );
      ringStarted = Date.now();
      mark("group-ring-start");
      const ring = await shown(browser, legs, NET_WAIT_MS);
      callId = (await ring.getAttribute("data-call-id")) ?? "";
      expect(callId).toMatch(/^[a-f0-9]{32}$/);
      return `started a group call to ${peer} and Cara`;
    });
    step("group-call-confirmed", async () => {
      const groupWindow = `chat-g${groupId}`;
      await switchTo(browser, groupWindow, NET_WAIT_MS);
      await waitUntil(
        async () => (await browser.$$(legIn("confirmed"))).length === 1,
        RING_MS,
        `${peer}'s leg confirmed inside the ring`
      );
      const confirmed = judgeLocal("group ring confirmed", ringStarted, RING_MS);
      await waitUntil(
        async () => (await browser.$$(legIn("notReached"))).length === 1,
        NET_WAIT_MS,
        "Cara's leg reached its deadline"
      );
      expect(await (await browser.$(legIn("notReached"))).getText()).toContain("Not reached");
      const counts = await nativeRingCounts(browser, groupWindow, callId);
      expect(counts.confirmed).toHaveLength(1);
      expect(counts.notReached).toHaveLength(1);
      expect(counts.confirmed[0]).not.toEqual(counts.notReached[0]);
      const callWindow = `call-${callId.slice(0, 12)}`;
      await switchTo(browser, callWindow, NET_WAIT_MS);
      await shown(browser, legIn("confirmed"), NET_WAIT_MS);
      const inCall = await nativeRingCounts(browser, callWindow, callId);
      expect(inCall.confirmed).toEqual(counts.confirmed);
      expect(inCall.notReached).toEqual(counts.notReached);
      await sendSignal(`${RING_SETTLED} ${callId}`);
      await browser.switchToWindow(groupWindow);
      return `${peer}'s leg confirmed (${confirmed}) and Cara's ended Not reached, in both windows`;
    });
    step("group-call-ends", async () => {
      const callWindow = `call-${callId.slice(0, 12)}`;
      await switchTo(browser, `chat-g${groupId}`, NET_WAIT_MS);
      await press(browser, await groupCallButton(browser, "cancel"));
      await waitUntil(
        async () => !(await browser.getWindowHandles()).includes(callWindow),
        NET_WAIT_MS,
        "ending the ring closes its call window"
      );
      await sendSignal(RING_ENDED);
      // The steps after this one post and read in the group's window.
      await switchTo(browser, `chat-g${groupId}`, NET_WAIT_MS);
      return "ended the ring and saw its call window close";
    });
  } else {
    step("group-create", async () => {
      await inBuddy(browser);
      await friendsView(browser);
      await shown(browser, inviteCard, NET_WAIT_MS * 2);
      await (await shown(browser, `button[aria-label="Accept invite to ${GROUP}"]`)).click();
      expect(
        await resolveIntent(browser, { passphrase: user.passphrase, appearMs: NET_WAIT_MS })
      ).toBe("committed");
      await gone(browser, inviteCard, NET_WAIT_MS);
      await openGroup(browser, GROUP);
      return `accepted ${peer}'s invite to ${GROUP}`;
    });
    step("group-messages", async () => {
      const alice = await see(FROM_ALICE);
      await send(FROM_BOB);
      const cara = await see(FROM_CARA);
      return `saw ${peer}'s post (${alice}), posted, and saw Cara's (${cara})`;
    });
    step("group-call-rings", async () => {
      bobGroupWindow = await browser.getWindowHandle();
      expect(bobGroupWindow).toMatch(/^chat-g[a-f0-9]+$/);
      await switchTo(browser, BUDDY, NET_WAIT_MS);
      const ring = await shown(browser, banner, NET_WAIT_MS);
      mark("group-ring-banner");
      callId = (await ring.getAttribute("data-call-id")) ?? "";
      expect(callId).toMatch(/^[a-f0-9]{32}$/);
      return `saw ${peer}'s group call ring`;
    });
    step("group-call-confirmed", async () => {
      // Alice names her call id: it is the one this banner shows.
      await waitForSignal(`${RING_SETTLED} ${callId}`);
      await switchTo(browser, BUDDY, NET_WAIT_MS);
      expect((await nativeRingCounts(browser, BUDDY, callId)).incoming).toEqual(1);
      return `the ring was shown once while ${peer}'s legs settled`;
    });
    step("group-call-ends", async () => {
      await waitForSignal(RING_ENDED);
      await switchTo(browser, BUDDY, NET_WAIT_MS);
      await gone(browser, banner, NET_WAIT_MS);
      expect((await nativeRingCounts(browser, BUDDY, callId)).incoming).toEqual(1);
      // The steps after this one post and read in the group's window.
      await browser.switchToWindow(bobGroupWindow);
      return `saw ${peer}'s ended ring leave the buddy list`;
    });
  }

  step("group-cara-leaves", async () => {
    if (isAlice) {
      await see(FIRST_CARA_POST_SEEN);
      await peerReviewed(fleet[0], ["group", "leave", groupId]);
    } else {
      await send(FIRST_CARA_POST_SEEN);
    }
    await appRoster(browser, GROUP, ["You", peer]);
    return `saw only ${peer} and self on the roster after Cara left`;
  });

  step("group-cara-rejoins-and-posts", async () => {
    if (isAlice) {
      await see(DEPARTURE_SEEN);
      await inviteGroupMember(browser, user, "Cara");
      expect(await peerAcceptGroup(fleet[0], GROUP)).toBe(groupId);
      // Cara accepts and posts without waiting for Bob to see Alice's roster grow.
      await peerSendGroup(fleet[0], groupId, stamped(CARA_REJOINED));
      const cara = await see(CARA_REJOINED);
      await appRoster(browser, GROUP, ["You", peer, "Cara"]);
      return `reinvited Cara and saw her back on the roster and posting (${cara})`;
    }
    await send(DEPARTURE_SEEN);
    const cara = await see(CARA_REJOINED);
    return `saw Cara's post from outside the friend list after she rejoined (${cara})`;
  });

  step("group-cara-receives-bobs-reply", async () => {
    if (isAlice) {
      const bob = await see(BOB_REPLY);
      await caraReceived(fleet[0], groupId, BOB_REPLY);
      await send(REPLY_SEEN);
      return `saw Bob's reply (${bob}) and confirmed Cara received it`;
    }
    await send(BOB_REPLY);
    await byText(browser, message(BOB_REPLY), BOB_REPLY, NET_WAIT_MS);
    const confirmed = await see(REPLY_SEEN);
    return `posted a reply to Cara and saw Alice's confirmation (${confirmed})`;
  });
});
