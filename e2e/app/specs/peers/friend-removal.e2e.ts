// Plan E7.14 S2, decision 67 item 2: a friendship ends and starts again in
// two real apps (multiremote, wdio.peers.conf.ts). Alice and Bob befriend
// and DM; Alice removes Bob through the real confirm while a DM to him is
// still unacknowledged (Bob logged out): her list drops him, that DM is
// shown failed, and Bob, unlocked, no longer lists her. Alice adds him again
// by a fresh code and a DM each way is delivered. Each step asserts only
// what the Host shows, and each is a shot.

import { multiRemoteBrowser } from "@wdio/globals";
import type { Browser } from "webdriverio";
import { NET_WAIT_MS, resolveIntent, typeAndSend, waitForHandle } from "../../../walk/helpers.ts";
import { inBuddy } from "../../../walk/nav.ts";
import { contextMenu } from "../../../walk/rows-community.ts";
import { befriendByCode, notListed, ownRowDelivered, ownRowFailed } from "../../delivery.ts";
import {
  createIdentity,
  friendRow,
  logOut,
  newUser,
  openChat,
  seesMessage,
  type User,
  unlock,
} from "../../journeys.ts";
import { shot } from "../../shots.ts";

const alice = newUser("alice");
const bob = newUser("bob");

function app(name: "alice" | "bob"): Browser {
  return multiRemoteBrowser.getInstance(name);
}

/** `from` sends `text` in the chat already open with `to`, and `to` reads it there; `from`'s row reaches Delivered. */
async function dm(fromB: Browser, from: User, toB: Browser, to: User, text: string): Promise<void> {
  await typeAndSend(fromB, ".message-input-field", text);
  await resolveIntent(fromB, { passphrase: from.passphrase, appearMs: 1500 });
  await seesMessage(fromB, from, text);
  await seesMessage(toB, to, text);
  await ownRowDelivered(fromB, text);
}

/** Open each one's chat with the other, then a DM each way. */
async function talk(tag: string): Promise<void> {
  const [a, b] = [app("alice"), app("bob")];
  await openChat(a, bob.displayName);
  await openChat(b, alice.displayName);
  await dm(a, alice, b, bob, `${tag} a→b ${Date.now()}`);
  await dm(b, bob, a, alice, `${tag} b→a ${Date.now()}`);
}

/** Close every window of `b` but the buddy list, and land there. */
async function backToBuddy(b: Browser): Promise<void> {
  for (const h of await b.getWindowHandles()) {
    if (h.startsWith("chat-") || h.startsWith("settings")) {
      await b.switchToWindow(h);
      await b.closeWindow();
    }
  }
  await inBuddy(b);
}

describe("a friend removed and added again", () => {
  /** A DM Alice sent while Bob was logged out, still unacknowledged when she removes him. */
  const queued = `queued a→b ${Date.now()}`;

  it("befriends by code and delivers a DM each way", async () => {
    await Promise.all([createIdentity(app("alice"), alice), createIdentity(app("bob"), bob)]);
    await befriendByCode(app("alice"), alice, app("bob"), bob, `hi bob, from ${alice.displayName}`);
    await talk("first");
    await shot("friends-talking");
  });

  it("removes Bob through the confirm: he leaves Alice's list and her unacknowledged DM is shown failed", async () => {
    const [a, b] = [app("alice"), app("bob")];
    await backToBuddy(b);
    await logOut(b, bob);
    // Alice's chat with Bob is still open: this DM can reach no one who
    // acknowledges it, so it stays unsettled until the removal ends it.
    await a.switchToWindow(await waitForHandle(a, (h) => h.startsWith("chat-"), NET_WAIT_MS));
    await typeAndSend(a, ".message-input-field", queued);
    await resolveIntent(a, { passphrase: alice.passphrase, appearMs: 1500 });
    await seesMessage(a, alice, queued);
    await shot("queued-before-removal");
    const chat = await a.getWindowHandle();
    await inBuddy(a);
    await contextMenu(a, await friendRow(a, bob.displayName), "Remove Friend");
    await resolveIntent(a, { passphrase: alice.passphrase, appearMs: 10_000 });
    await notListed(a, bob.displayName);
    await shot("removed-from-alice");
    await a.switchToWindow(chat);
    await ownRowFailed(a, queued);
    await shot("queued-shown-failed");
  });

  it("Bob, unlocked, no longer lists Alice", async () => {
    const b = app("bob");
    await unlock(b, bob);
    await notListed(b, alice.displayName);
    await shot("removed-from-bob");
  });

  it("adds Bob again by a fresh code, and a DM each way is delivered", async () => {
    const [a, b] = [app("alice"), app("bob")];
    await backToBuddy(a);
    await befriendByCode(a, alice, b, bob, `again, from ${alice.displayName}`);
    await shot("friends-again");
    await talk("again");
    await shot("talking-again");
  });
});
