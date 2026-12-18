// Plan E7.14 S2, decision 67 item 2, between the two machines: Alice (Mac)
// removes Bob (Linux) through the real confirm. Each side's Host drops the
// other from its Friends list. Bob publishes a fresh friend code, Alice
// adds him again by it, and a DM goes each way and is delivered. Each step
// asserts what the Host shows, never a timing. The removal is carried by
// no message, so both machines print a mark for the lead to pair; the
// re-add request and DMs carry their send times and are judged against
// DEADLINE_MS's request, dm and delivered lines.

import { browser, expect } from "@wdio/globals";
import { NET_WAIT_MS, doubleClick, resolveIntent, shown, waitForHandle } from "../../../walk/helpers.ts";
import { contextMenu } from "../../../walk/rows-community.ts";
import {
  ALICE_READD_DM,
  awaitPeerFinished,
  BOB_FRIEND_CODE,
  BOB_READD_DM,
  batonTimeout,
  isAlice,
  peer,
  publishBaton,
  receipt,
  seeChat,
  sendChat,
  step,
  user,
  waitForBaton,
} from "../../cross.ts";
import { DEADLINE_MS, mark, seeStamped, stamped } from "../../cross-latency.ts";
import { notListed } from "../../delivery.ts";
import { acceptRequest, friendCode, friendRow, requestFriend } from "../../journeys.ts";

const REQUEST = "Cross-device request after the removal";
const BOB_FIRST = "Bob's first message after the re-add";
const ALICE_REPLY = "Alice's reply after the re-add";
/** Alice's first DM in specs/cross/direct-messages.e2e.ts, sent before the removal. */
const BEFORE_REMOVAL = "Alice's cross-device message";

/** A 1:1 chat window: `chat-<peer>`, where a group's is `chat-g<group>` (src-tauri window_labels.rs). */
const isPeerChat = (handle: string): boolean => handle.startsWith("chat-") && !handle.startsWith("chat-g");

/** The 1:1 chat window open before the removal, if any. */
let chatBefore: string | undefined;

/** Open the chat with the peer from their row (or raise it) and switch to it. */
async function openPeerChat(): Promise<string> {
  await doubleClick(browser, await friendRow(browser, peer));
  const handle = await waitForHandle(browser, isPeerChat, NET_WAIT_MS);
  await browser.switchToWindow(handle);
  await shown(browser, ".message-input-field", NET_WAIT_MS);
  return handle;
}

/** What the open chat shows: how many messages, and whether the DM from before the removal is among them. */
async function history(): Promise<string> {
  const { rows, before } = await browser.execute((text: string) => {
    const all = Array.from(document.querySelectorAll(".chat-message"));
    return { rows: all.length, before: all.some((row) => row.textContent?.includes(text) ?? false) };
  }, BEFORE_REMOVAL);
  return `${rows} messages, ${before ? "with" : "without"} the DM from before the removal`;
}

describe("cross-device friend removal", () => {
  step("removal", async () => {
    chatBefore = (await browser.getWindowHandles()).find(isPeerChat);
    if (isAlice) {
      await contextMenu(browser, await friendRow(browser, peer), "Remove Friend");
      expect(await resolveIntent(browser, { passphrase: user.passphrase, appearMs: NET_WAIT_MS })).toBe(
        "committed"
      );
      mark("removal-committed");
      await notListed(browser, peer);
    } else {
      // Listed first, so the wait below cannot pass on a list never drawn.
      // Alice reaches her confirm at her own pace, after the group spec.
      await friendRow(browser, peer);
      await notListed(browser, peer, batonTimeout);
      mark("removal-seen");
    }
    const chat = chatBefore && (await browser.getWindowHandles()).includes(chatBefore);
    return `${peer} is no longer listed; the chat with ${peer} is ${chat ? "still open" : "closed"}`;
  });

  step("readd", async () => {
    if (isAlice) {
      // Bob's code reaches Alice through the agents, not the network.
      await requestFriend(browser, user, await waitForBaton(BOB_FRIEND_CODE), stamped(REQUEST));
      await friendRow(browser, peer);
      return `requested ${peer} by his fresh code; listed ${peer} after he accepted`;
    }
    publishBaton(BOB_FRIEND_CODE, await friendCode(browser));
    // Alice requests once the agents carry the code to her.
    const landed = await seeStamped("readd-request", ".pending-item", REQUEST, DEADLINE_MS.request, batonTimeout);
    await acceptRequest(browser, user, REQUEST);
    await friendRow(browser, peer);
    return `published a fresh code, accepted Alice's request (${landed}); listed ${peer}`;
  });

  step("readd-dm", async () => {
    const chat = await openPeerChat();
    let detail: string;
    if (isAlice) {
      // Bob sends once he has accepted and opened the chat, at his pace.
      const first = await seeStamped("readd-dm-first", ".chat-message", BOB_FIRST, DEADLINE_MS.dm, batonTimeout);
      const sent = await sendChat(ALICE_REPLY);
      let reply: string;
      try {
        reply = await receipt(ALICE_REPLY, "Delivered", { allowRead: true, sent });
      } finally {
        // Bob stays until here: his DmAck for this reply waits 2 to 10 s
        // before it leaves (trunk baseline runs 3 and 5: his app exited
        // inside that hold and the reply stayed Sent).
        publishBaton(ALICE_READD_DM, "finished");
      }
      detail = `saw ${peer}'s first message (${first}); reply ${reply}`;
      // Her DmAck for his first message waits 2 to 10 s before it leaves:
      // she stays until he has seen it (#134 run 3b, #135 run 3: her app
      // exited inside that hold and his message stayed Sent).
      detail += `; ${await awaitPeerFinished(BOB_READD_DM)}`;
    } else {
      try {
        const sent = await sendChat(BOB_FIRST);
        const delivered = await receipt(BOB_FIRST, "Delivered", { allowRead: true, sent });
        detail = `first message ${delivered}; saw ${peer}'s reply (${await seeChat("readd-dm-reply", ALICE_REPLY)})`;
        detail += `; ${await awaitPeerFinished(ALICE_READD_DM)}`;
      } finally {
        publishBaton(BOB_READD_DM, "finished");
      }
    }
    // One conversation with the peer, whatever history the Host keeps
    // across a removal (no policy is decided; the text records it).
    const chats = (await browser.getWindowHandles()).filter(isPeerChat);
    expect(chats).toEqual([chat]);
    const same = chatBefore === undefined ? "none was open before" : chat === chatBefore ? "the same window as before" : "a new window";
    return `${detail}; one chat with ${peer} (${same}): ${await history()}`;
  });
});
