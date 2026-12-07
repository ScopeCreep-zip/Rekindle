import { browser } from "@wdio/globals";
import {
  byText,
  gone,
  NET_WAIT_MS,
  press,
  shown,
  waitForHandle,
  waitUntil,
} from "../../../walk/helpers.ts";
import { inBuddy } from "../../../walk/nav.ts";
import { call, connected, rings, voiceCallButton } from "../../call-journeys.ts";
import { isAlice, openPeerDm, peer, sendSignal, step, waitForSignal } from "../../cross.ts";
import { shot } from "../../shots.ts";

const incoming = ".incoming-call-modal";

async function voiceRings(): Promise<void> {
  await rings(browser, peer);
  await byText(browser, `${incoming} .incoming-call-title`, "Incoming voice call");
}

describe("cross-device 1:1 voice calls", () => {
  let callWindow: string;

  step("voice-alice-calls-bob-rings", async () => {
    if (isAlice) {
      await openPeerDm();
      await call(browser, peer);
      await shown(browser, `[aria-label="End call with ${peer}"]`, NET_WAIT_MS);
      return "started a voice call to Bob";
    }
    await voiceRings();
    return "saw an incoming voice call naming Alice";
  });

  step("voice-bob-answers-both-connected", async () => {
    if (!isAlice) await press(browser, await shown(browser, ".incoming-call-accept"));
    callWindow = await waitForHandle(
      browser,
      (handle) => handle.startsWith("call-"),
      NET_WAIT_MS
    ).catch(() => {
      throw new Error(`the connected call window with ${peer} never opened`);
    });
    await browser.switchToWindow(callWindow);
    await connected(browser);
    await byText(browser, ".active-call-peer-name", peer);
    await byText(browser, ".active-call-kind", "voice");
    return `saw the active voice call with ${peer}`;
  });

  step("voice-alice-hangs-up-both-idle", async () => {
    // Bob confirms he captured the active call before Alice can hang up.
    if (isAlice) {
      await waitForSignal("voice call connected");
      await browser.switchToWindow(callWindow);
      await press(browser, await shown(browser, '[aria-label="Hang up"]'));
    } else {
      await sendSignal("voice call connected");
    }
    await waitUntil(
      async () => !(await browser.getWindowHandles()).includes(callWindow),
      NET_WAIT_MS,
      `the call window with ${peer} stayed open after Alice hung up`
    );
    await inBuddy(browser);
    await openPeerDm();
    await shown(browser, voiceCallButton(peer), NET_WAIT_MS);
    return `saw the call window close and the voice call button return for ${peer}`;
  });

  step("voice-bob-calls-alice-declines", async () => {
    if (isAlice) {
      await voiceRings();
      await shot("mac-voice-bob-calls-alice-rings");
      await press(browser, await shown(browser, ".incoming-call-decline"));
      await gone(browser, incoming, NET_WAIT_MS);
      return "saw Bob's incoming voice call, declined it, and saw it close";
    }
    await call(browser, peer);
    await inBuddy(browser);
    await byText(browser, ".toast-item", "Call declined", NET_WAIT_MS);
    await gone(browser, ".outgoing-call-panel", NET_WAIT_MS);
    return "saw Alice's decline and the outgoing call panel close";
  });
});
