// Plan E7.14 S4: the call window (E7.12's "call" case) in the real app. The
// user befriends a real fleet peer, starts a voice call from the DM window
// (the peer, a headless daemon, never answers, so the call stays outgoing),
// opens it with the test skin's Show Voice action and checks the call
// window at each size, then hangs up.

import { browser, expect } from "@wdio/globals";
import { NET_WAIT_MS, press, shown, switchTo, waitUntil } from "../../../walk/helpers.ts";
import { BUDDY, openSettings } from "../../../walk/nav.ts";
import { type Peer, peerRequestFriend, startFleet, stopFleet } from "../../fleet.ts";
import {
  acceptRequest,
  createIdentity,
  friendCode,
  importAndKeepSkin,
  newUser,
  openChat,
  pendingRequest,
  skinShown,
} from "../../journeys.ts";
import { openOutgoingCallWindow } from "../../journeys_calls.ts";
import { shot } from "../../shots.ts";
import { SHOW_VOICE_PACK, showVoicePack } from "../../skin-pack.ts";
import { CALL } from "../../window_cases.ts";
import { checkWindow } from "../../windows.ts";

describe("call window", () => {
  const me = newUser("caller");
  let peers: Peer[] = [];

  after(async () => {
    await stopFleet(peers);
  });

  it("the dedicated window for an outgoing voice call at each size", async () => {
    await createIdentity(browser, me);
    peers = await startFleet(["callee"]);
    const hello = "call me";
    await peerRequestFriend(peers[0], await friendCode(browser), hello);
    await pendingRequest(browser, hello);
    await acceptRequest(browser, me, hello);

    await openSettings(browser, "Appearance");
    const href = await importAndKeepSkin(browser, me, showVoicePack(), SHOW_VOICE_PACK.name);
    await switchTo(browser, BUDDY);
    await skinShown(browser, href);
    await openChat(browser, peers[0].displayName);
    await openOutgoingCallWindow(browser, peers[0].displayName);
    await shown(browser, ".active-call-controls");
    await expect(
      await checkWindow(browser, CALL, { withData: true, pack: SHOW_VOICE_PACK.name })
    ).toEqual({});

    // The collapsed device row loads its choices only when opened; the window
    // must keep its controls and draw the Host's choices.
    await press(browser, await shown(browser, ".active-call-devices-summary"));
    await shown(
      browser,
      '.active-call-devices[open] [role="radiogroup"] input[type="radio"]',
      NET_WAIT_MS
    );
    await shown(browser, ".active-call-controls");
    await shot("call-audio-devices-open");

    // Only real devices are offered: none of cpal's synthetic PipeWire
    // defaults and no other application's stream (defect 49).
    const labels: string[] = [];
    for (const label of await browser.$$(".active-call-devices[open] .settings-option")) {
      labels.push(await label.getText());
    }
    expect(
      labels.filter((l) => /^(default_sink|default_input|default_output|unknown)\b/.test(l))
    ).toEqual([]);

    // A choice made in the call window is the Host's: it is still checked
    // after the row is closed and reopened, which reloads it.
    const output =
      '.active-call-devices[open] [role="radiogroup"][aria-labelledby^="settings-output-device-label-"]';
    const checkedOutput = async () =>
      (await browser.$(`${output} input[type="radio"]:checked`)).getValue();
    const pick = await shown(browser, `${output} input[type="radio"]:not([value=""]):enabled`);
    const id = await pick.getValue();
    await pick.click();
    await waitUntil(
      async () => (await checkedOutput()) === id,
      NET_WAIT_MS,
      "the call window's output choice did not stick"
    );
    const summary = await shown(browser, ".active-call-devices-summary");
    await press(browser, summary);
    await waitUntil(
      async () => !(await browser.$(".active-call-devices[open]").isExisting()),
      NET_WAIT_MS,
      "the device row did not close"
    );
    await press(browser, summary);
    await waitUntil(
      async () => (await checkedOutput()) === id,
      NET_WAIT_MS,
      "the call window lost the output choice on reopening"
    );
    await shot("call-output-choice-kept");

    await press(browser, await shown(browser, '[aria-label="Hang up"]'));
    await waitUntil(
      async () => !(await browser.getWindowHandles()).some((h) => h.startsWith("call-")),
      NET_WAIT_MS,
      "the call window stayed open after Hang up"
    );
  }).timeout(900_000);
});
