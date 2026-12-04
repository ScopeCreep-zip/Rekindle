// Plan E2.6 G2a/G2d: a departure reaches a non-friend who was offline,
// and the creator can invite the departed member back into the same group.

import { expect, multiRemoteBrowser } from "@wdio/globals";
import type { Browser } from "webdriverio";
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
import { type Peer, peerAcceptGroup, peerSendGroup, startFleet, stopFleet } from "../../fleet.ts";
import {
  acceptRequest,
  createGroup,
  createIdentity,
  friendCode,
  friendRow,
  friendsView,
  newUser,
  openGroup,
  pendingRequest,
  requestFriend,
  type User,
} from "../../journeys.ts";
import { shot } from "../../shots.ts";
import { befriendFleet } from "../../social.ts";

const scenarios = [
  { action: "leave", group: "Departure Leave" },
  { action: "decline", group: "Departure Decline" },
] as const;

const inviteCard = (group: string): string => `article[aria-label="Invite to ${group}"]`;
const composer = (group: string): string => `[role="combobox"][aria-label="Message ${group}"]`;
const message = (body: string): string => `[role="log"] article[aria-label$=": ${body}"]`;

async function acceptInvite(app: Browser, user: User, group: string): Promise<void> {
  await (await shown(app, `button[aria-label="Accept invite to ${group}"]`, NET_WAIT_MS)).click();
  expect(await resolveIntent(app, { passphrase: user.passphrase, appearMs: NET_WAIT_MS })).toBe(
    "committed"
  );
  await gone(app, inviteCard(group), NET_WAIT_MS);
}

async function appRoster(app: Browser, group: string, labels: string[]): Promise<void> {
  const expected = [...labels].sort();
  await waitUntil(
    async () => {
      const items = await app.$$(`ul[aria-label="Members of ${group}"] > li`);
      const actual = (await items.map((item) => item.getText())).sort();
      return (
        actual.length === expected.length &&
        actual.every((label, index) => label === expected[index])
      );
    },
    NET_WAIT_MS * 2,
    `${group} never displayed the roster ${labels.join(", ")}`
  );
}

interface GroupView {
  groupId: string;
  pending: boolean;
  members: { key: string }[];
}

async function fleetRoster(peer: Peer, groupId: string, keys: string[]): Promise<void> {
  await waitUntil(
    async () => {
      const groups = (await peer.cli(["group", "list"])) as GroupView[];
      const held = groups.find((group) => group.groupId === groupId && !group.pending);
      return (
        held?.members.length === keys.length &&
        keys.every((key) => held.members.some((member) => member.key === key))
      );
    },
    NET_WAIT_MS * 2,
    `${peer.displayName} never held the expected ${keys.length}-member roster for ${groupId}`
  );
}

async function fleetReceived(
  peer: Peer,
  groupId: string,
  senderId: string,
  body: string
): Promise<void> {
  await waitUntil(
    async () => {
      const messages = (await peer.cli(["group", "messages", groupId])) as {
        senderId: string;
        body: string;
      }[];
      return messages.some((row) => row.senderId === senderId && row.body === body);
    },
    NET_WAIT_MS * 2,
    `${peer.displayName} never received "${body}"`
  );
}

async function send(app: Browser, user: User, group: string, body: string): Promise<void> {
  await typeAndSend(app, composer(group), body);
  await resolveIntent(app, { passphrase: user.passphrase, appearMs: 1500 });
}

describe("a group DM survives a departure while a non-friend is offline", function () {
  this.timeout(1_800_000);
  const alice = newUser("Alice");
  const cara = newUser("Cara");
  const a = () => multiRemoteBrowser.getInstance("alice");
  // The peers config's second app drives Cara so Bob can go offline via the fleet.
  const c = () => multiRemoteBrowser.getInstance("bob");
  let caraKey = "";
  let peers: Peer[] = [];

  before(async () => {
    await Promise.all([createIdentity(a(), alice), createIdentity(c(), cara)]);
    const code = await friendCode(c());
    caraKey = /^rekindle:\/\/add\/([0-9a-f]{64})\//.exec(code)?.[1] ?? "";
    expect(caraKey).toMatch(/^[0-9a-f]{64}$/);
    const hello = "Departure test friends";
    await requestFriend(a(), alice, code, hello);
    await pendingRequest(c(), hello);
    await acceptRequest(c(), cara, hello);
    await friendRow(a(), cara.displayName);
    await friendRow(c(), alice.displayName);
  });

  afterEach(async () => {
    await stopFleet(peers);
    peers = [];
  });

  for (const { action, group } of scenarios) {
    it(`Cara can ${action} with Bob offline, then rejoin and chat with him`, async () => {
      const aliceApp = a();
      const caraApp = c();
      // A fresh Bob per scenario gives Decline a peer with no earlier group session with Cara.
      peers = await startFleet([newUser("Bob").displayName]);
      const [bob] = peers;
      const aliceKey = await befriendFleet(aliceApp, alice, peers);
      const remainingKeys = [aliceKey, bob.publicKey];
      const allKeys = [...remainingKeys, caraKey];
      const aliceRoster = ["You", bob.displayName, cara.displayName];
      const caraRoster = [alice.displayName, `${bob.displayName} (not a friend)`, "You"];
      const acceptedRow = `//section[@aria-label="Group chats"]//button[span[normalize-space(.)="${group}"]]`;

      await createGroup(aliceApp, alice, group, [bob.displayName, cara.displayName]);
      const groupId = await peerAcceptGroup(bob, group);
      await fleetRoster(bob, groupId, allKeys);
      await openGroup(aliceApp, group);
      expect(await aliceApp.getWindowHandle()).toBe(`chat-g${groupId}`);
      await appRoster(aliceApp, group, aliceRoster);
      await inBuddy(caraApp);
      await friendsView(caraApp);
      await byText(caraApp, inviteCard(group), `${bob.displayName} (not a friend)`, NET_WAIT_MS);

      if (action === "leave") {
        await acceptInvite(caraApp, cara, group);
        await shown(caraApp, acceptedRow, NET_WAIT_MS);
        await openGroup(caraApp, group);
        await appRoster(caraApp, group, caraRoster);
        // Establish the non-friend session before the accepted member leaves.
        await send(caraApp, cara, group, "Cara before leaving");
        await fleetReceived(bob, groupId, caraKey, "Cara before leaving");
        await peerSendGroup(bob, groupId, "Bob before leaving");
        await byText(caraApp, message("Bob before leaving"), "Bob before leaving", NET_WAIT_MS);
      }
      await shot("00-before-departure");

      await bob.pause();
      const departureLabel = action === "leave" ? `Leave ${group}` : `Decline invite to ${group}`;
      await (await shown(caraApp, `button[aria-label="${departureLabel}"]`)).click();
      expect(
        await resolveIntent(caraApp, { passphrase: cara.passphrase, appearMs: NET_WAIT_MS })
      ).toBe("committed");
      if (action === "leave") {
        await waitUntil(
          async () => !(await caraApp.getWindowHandles()).includes(`chat-g${groupId}`),
          NET_WAIT_MS,
          "Cara's group chat stayed open after leaving"
        );
        await inBuddy(caraApp);
      }
      await gone(caraApp, inviteCard(group), NET_WAIT_MS);
      await gone(caraApp, acceptedRow, NET_WAIT_MS);
      await shot("01-cara-departed-while-bob-offline");

      await bob.resume();
      await appRoster(aliceApp, group, ["You", bob.displayName]);
      await fleetRoster(bob, groupId, remainingKeys);
      const fromAlice = "Alice after Cara departed";
      const fromBob = "Bob after Cara departed";
      await send(aliceApp, alice, group, fromAlice);
      await fleetReceived(bob, groupId, aliceKey, fromAlice);
      await peerSendGroup(bob, groupId, fromBob);
      await byText(aliceApp, message(fromBob), fromBob, NET_WAIT_MS);
      await gone(caraApp, acceptedRow);
      await gone(caraApp, inviteCard(group));
      await shot("02-remaining-members-exchange-messages");

      const invite = await shown(aliceApp, '//button[normalize-space(.)="Invite…"]');
      expect(await invite.getAttribute("aria-disabled")).toBeNull();
      expect(
        await (await shown(aliceApp, '//button[normalize-space(.)="Rename"]')).getAttribute(
          "aria-disabled"
        )
      ).toBeNull();
      await invite.click();
      const picker = `[role="dialog"] fieldset[aria-label="Friends to invite"]`;
      const checkbox = await shown(
        aliceApp,
        `//fieldset[@aria-label="Friends to invite"]//label[span[normalize-space(.)="${cara.displayName}"]]/input[@type="checkbox"]`,
        NET_WAIT_MS
      );
      await checkbox.waitForEnabled({ timeout: NET_WAIT_MS });
      await checkbox.click();
      await (await shown(aliceApp, '[role="dialog"] button[type="submit"]')).click();
      expect(
        await resolveIntent(aliceApp, { passphrase: alice.passphrase, appearMs: NET_WAIT_MS })
      ).toBe("committed");
      await gone(aliceApp, picker, NET_WAIT_MS);
      await acceptInvite(caraApp, cara, group);
      await openGroup(caraApp, group);
      expect(await caraApp.getWindowHandle()).toBe(`chat-g${groupId}`);
      await appRoster(aliceApp, group, aliceRoster);
      await appRoster(caraApp, group, caraRoster);
      await fleetRoster(bob, groupId, allKeys);

      await send(caraApp, cara, group, "Cara after rejoining");
      await fleetReceived(bob, groupId, caraKey, "Cara after rejoining");
      await peerSendGroup(bob, groupId, "Bob after Cara rejoined");
      await byText(
        caraApp,
        message("Bob after Cara rejoined"),
        "Bob after Cara rejoined",
        NET_WAIT_MS
      );
      if (action === "leave") {
        // Check the reopened history as well as the buddy list while Cara was out.
        expect(await caraApp.$$(message(fromAlice))).toHaveLength(0);
        expect(await caraApp.$$(message(fromBob))).toHaveLength(0);
      }
      await shot("03-cara-rejoined-and-exchanged-messages");
    });
  }
});
