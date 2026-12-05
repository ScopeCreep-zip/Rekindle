import { browser, expect } from "@wdio/globals";
import { NET_WAIT_MS, resolveIntent, waitUntil } from "../../../walk/helpers.ts";
import { closeSettings, openSettings, optionBox } from "../../../walk/nav.ts";
import {
  isAlice,
  openPeerDm,
  peer,
  receipt,
  seeChat,
  sendChat,
  sendSignal,
  step,
  user,
  waitForSignal,
} from "../../cross.ts";
import { friendRow } from "../../journeys.ts";

const FIRST = "Alice's cross-device message";
const RELEASE = "cross-step delivery confirmed from Alice";
const REPLY = "Bob's cross-device reply";

describe("cross-device direct messages", () => {
  step("dm-read-receipts", async () => {
    await openSettings(browser, "Privacy");
    const checkbox = await optionBox(browser, "Read receipts");
    await checkbox.waitForEnabled({ timeout: NET_WAIT_MS });
    await checkbox.click();
    expect(
      await resolveIntent(browser, { passphrase: user.passphrase, appearMs: NET_WAIT_MS })
    ).toBe("committed");
    await waitUntil(() => checkbox.isSelected(), NET_WAIT_MS, "Read receipts did not stay enabled");
    // Preserve evidence of the checked preference before returning to the buddy list in the next step.
    return "enabled read receipts";
  });

  step("dm-delivery", async () => {
    await closeSettings(browser);
    if (isAlice) {
      await openPeerDm();
      await waitUntil(
        () => browser.execute(() => document.hasFocus()),
        NET_WAIT_MS,
        "Alice's DM window did not take focus"
      );
      await sendChat(FIRST);
      await receipt(FIRST, "Delivered");
      return "saw Delivered before Bob opened the conversation";
    }
    const row = await friendRow(browser, peer);
    await waitUntil(
      async () => (await (await row.$(".buddy-unread-badge")).getText()) === "2",
      NET_WAIT_MS,
      "Alice's message and delivery confirmation did not reach Bob's unread badge"
    );
    return "saw both messages arrive unread";
  });

  step("dm-read", async () => {
    if (isAlice) {
      await sendChat(RELEASE);
      await receipt(FIRST, "Read");
      return "saw Read after Bob opened the conversation";
    }
    await openPeerDm();
    await waitUntil(
      () => browser.execute(() => document.hasFocus()),
      NET_WAIT_MS,
      "Bob's DM window did not take focus"
    );
    await seeChat(RELEASE);
    await seeChat(FIRST);
    return "read Alice's message";
  });

  step("dm-reply", async () => {
    if (isAlice) {
      await seeChat(REPLY);
      await waitForSignal("reply read");
      return "read Bob's reply";
    }
    await sendChat(REPLY);
    await receipt(REPLY, "Read");
    await sendSignal("reply read");
    return "saw Alice's read receipt for Bob's reply";
  });
});
