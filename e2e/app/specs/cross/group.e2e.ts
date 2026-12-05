// Two devices: a group DM of three (rekindle-types group_dm::MIN_MEMBERS).
// Alice (Mac) runs a headless third member, Cara, beside her app (fleet.ts:
// rekindled driven by the rekindle CLI, on the same live Veilid network);
// Bob (Linux) is in his own app. Alice creates the group with Bob and Cara,
// both accept, and each message is seen by the other two. The steps sync
// through the group itself, so no baton is needed.

import { browser, expect } from "@wdio/globals";
import {
  gone,
  NET_WAIT_MS,
  resolveIntent,
  shown,
  typeAndSend,
  waitUntil,
} from "../../../walk/helpers.ts";
import { inBuddy } from "../../../walk/nav.ts";
import { isAlice, peer, step, user } from "../../cross.ts";
import { DEADLINE_MS, PEER_PACE_MS, seeStamped, stamped } from "../../cross-latency.ts";
import { type Peer, peerAcceptGroup, peerSendGroup, startFleet, stopFleet } from "../../fleet.ts";
import { createGroup, friendRow, friendsView, openGroup } from "../../journeys.ts";
import { befriendFleet } from "../../social.ts";

const GROUP = "Cross-device Group";
const FROM_ALICE = "Alice in the cross-device group";
const FROM_BOB = "Bob in the cross-device group";
const FROM_CARA = "Cara in the cross-device group";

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
  }
});
