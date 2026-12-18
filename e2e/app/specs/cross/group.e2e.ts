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
  resolveIntent,
  shown,
  typeAndSend,
  waitUntil,
} from "../../../walk/helpers.ts";
import { inBuddy } from "../../../walk/nav.ts";
import { isAlice, peer, step, user } from "../../cross.ts";
import { DEADLINE_MS, PEER_PACE_MS, seeStamped, stamped } from "../../cross-latency.ts";
import {
  type Peer,
  peerAcceptGroup,
  peerReviewed,
  peerSendGroup,
  startFleet,
} from "../../fleet.ts";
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
  // Cara stays up until Alice's run ends (cross-end.ts): Alice's removal
  // of Bob, after this spec, rotates her presence key to Cara too.
  let fleet: Peer[] = [];
  let groupId = "";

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
