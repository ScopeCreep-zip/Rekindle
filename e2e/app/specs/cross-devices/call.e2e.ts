import { browser } from "@wdio/globals";
import {
  byText,
  gone,
  NET_WAIT_MS,
  press,
  resolveIntent,
  shown,
  sleep,
  typeInto,
  waitUntil,
} from "../../../walk/helpers.ts";
import { setValue } from "../../../walk/nav.ts";
import { joinFromStage, voiceNames } from "../../../walk/rows-voice.ts";
import {
  batonTimeout,
  COMMUNITY_INVITE,
  isAlice,
  peer,
  publishBaton,
  quitsVoice,
  step,
  user,
  VOICE_QUIT_AT,
  VOICE_WATCHING,
  waitForBaton,
} from "../../cross.ts";
import { mark, SKEW_MS, stamped } from "../../cross-latency.ts";
import {
  createCommunity,
  createIdentity,
  createInvite,
  joinCommunity,
  openCommunity,
  postMessage,
  quitApp,
  selectChannel,
  setCommunityName,
} from "../../journeys.ts";
import { shot } from "../../shots.ts";

const COMMUNITY = "Cross-device Calls";
const VOICE = "Cross-device Lounge";
/** Every community has it from its creation. */
const TEXT = "general";
const QUITTING = "Quitting the voice call now";
/** A quit's leave reaches the member who stays (#125). */
const QUIT_DROP_MS = 10_000;
/** How long the member who stays keeps watching once the bound is missed,
 *  so a run without the quit's leave (trunk's ~45 s beat expiry) still
 *  records its drop time. */
const QUIT_WATCH_MS = 60_000;
/** After the drop, the member who stays keeps watching this long for the
 *  quitter to come back: a join of theirs landing after their leave (#125). */
const REAPPEAR_WATCH_MS = 15_000;

async function listsPeer(listed: boolean, within = NET_WAIT_MS): Promise<void> {
  await waitUntil(
    async () => (await voiceNames(browser)).split(" | ").includes(peer) === listed,
    within,
    listed
      ? `the voice roster did not list ${peer}`
      : `${peer} stayed in the voice roster after leaving`
  );
}

async function cameraFrameIsVisible(name: string): Promise<boolean> {
  return browser.execute((label) => {
    const tile = Array.from(document.querySelectorAll(".call-stage-tile")).find(
      (element) => element.querySelector(".call-stage-tile-name")?.textContent?.trim() === label
    );
    if (!tile) return false;
    // Linux's native capture preview and the remote decoder both paint to
    // canvases. An opaque pixel distinguishes a painted frame from an empty tile.
    const canvas = tile.querySelector<HTMLCanvasElement>(".call-stage-tile-canvas canvas");
    if (canvas && canvas.getBoundingClientRect().width > 0) {
      const pixel = canvas
        .getContext("2d")
        ?.getImageData(Math.floor(canvas.width / 2), Math.floor(canvas.height / 2), 1, 1);
      return pixel?.data[3] === 255;
    }
    const preview = tile.querySelector<HTMLVideoElement>(".call-stage-tile-video");
    return !!preview && preview.videoWidth > 0 && preview.currentTime > 0;
  }, name);
}

describe("cross-device voice and Bob's camera", () => {
  step("call-identity", async () => {
    await createIdentity(browser, user);
    return `created ${user.displayName}`;
  });

  step("call-invite", async () => {
    if (isAlice) {
      await createCommunity(browser, user, COMMUNITY);
      await openCommunity(browser, COMMUNITY);
      await setCommunityName(browser, user, user.displayName);
      await (await shown(browser, '[title="Create Channel"]')).click();
      const input = 'input[placeholder="Channel name..."]';
      await typeInto(await shown(browser, input), VOICE);
      await setValue(browser, ".modal-container select.form-select", "voice");
      await (await shown(browser, '.modal-container button[type="submit"]')).click();
      await resolveIntent(browser, { passphrase: user.passphrase, appearMs: NET_WAIT_MS });
      await gone(browser, input, NET_WAIT_MS);
      publishBaton(COMMUNITY_INVITE, await createInvite(browser, user, 1));
      return "created the voice channel and published its community invite";
    }
    await joinCommunity(browser, user, await waitForBaton(COMMUNITY_INVITE), COMMUNITY);
    await openCommunity(browser, COMMUNITY);
    await setCommunityName(browser, user, user.displayName);
    return "joined Alice's call community";
  });

  step("call-voice", async () => {
    if (isAlice) {
      await byText(browser, ".member-item .member-name", peer, batonTimeout + NET_WAIT_MS);
    }
    await (await byText(browser, ".channel-item", VOICE, NET_WAIT_MS)).click();
    await joinFromStage(browser);
    await listsPeer(true);
    await byText(browser, ".voice-panel-status", "Voice Connected", NET_WAIT_MS);
    return `voice connected with ${peer}`;
  });

  step("call-camera", async () => {
    if (isAlice) {
      await waitUntil(
        () => cameraFrameIsVisible(peer),
        NET_WAIT_MS,
        "Bob's remote webcam never painted a frame on Alice's call stage"
      );
      return "saw a decoded frame from Bob's webcam";
    }
    await press(browser, await shown(browser, '[aria-label="Start camera"]', NET_WAIT_MS));
    await shown(browser, '[aria-label="Stop camera"]', NET_WAIT_MS);
    await waitUntil(
      () => cameraFrameIsVisible(`${user.displayName} (you)`),
      NET_WAIT_MS,
      "Bob's webcam preview did not paint a frame"
    );
    return "started Bob's real webcam";
  });

  step("call-leave", async () => {
    // Alice leaves only after seeing Bob's camera. Her departure releases Bob.
    if (!isAlice) {
      await listsPeer(false);
      await press(browser, await shown(browser, '[aria-label="Stop camera"]', NET_WAIT_MS));
    }
    await press(
      browser,
      await shown(browser, '.call-stage [aria-label="Leave voice channel"]', NET_WAIT_MS)
    );
    await gone(browser, ".voice-panel", NET_WAIT_MS);
    return "left the voice channel";
  });

  step("call-quit", async () => {
    // Both back in the channel, then one quits its app (cross-env.ts picks
    // who): the other's voice panel drops them by the quit's leave, within
    // QUIT_DROP_MS of the quit, and they do not come back. The member who
    // stays is watching before the quitter is told to quit, so a fast drop
    // is never missed; the quitter's clock at the click comes by baton,
    // printed by the spec process, which outlives the app. Both clocks keep
    // NTP time (SKEW_MS, cross-latency.ts).
    await (await byText(browser, ".channel-item", VOICE, NET_WAIT_MS)).click();
    await joinFromStage(browser);
    // The peer finishes its own leave first (call-leave): its pace, not the network's.
    await listsPeer(true, batonTimeout);
    await selectChannel(browser, TEXT);
    if (quitsVoice) {
      await shot(`${user.displayName}-before-quit`);
      // A marker for whoever reads the channel; nothing waits on it (a post
      // this close to a quit can be lost, defect 131).
      await postMessage(browser, user, stamped(QUITTING));
      await waitForBaton(VOICE_WATCHING);
      mark("voice-quit");
      // At or before the click: the measure is high by the menu's open.
      const quitAt = Date.now();
      publishBaton(VOICE_QUIT_AT, String(quitAt));
      await quitApp(browser);
      console.log(`[cross] voice-quit clicked Quit ${Date.now() - quitAt} ms after voice-quit-at`);
      return `quit the app from its Rekindle menu while in the voice channel (voice-quit-at ${quitAt})`;
    }
    // Watch the panel from now: the first poll without the peer is the drop,
    // and any later poll with them is a return.
    let dropped: number | undefined;
    let returned: number | undefined;
    let watching = true;
    const watch = (async () => {
      while (watching) {
        const listed = (await voiceNames(browser)).split(" | ").includes(peer);
        const now = Date.now();
        if (!listed && dropped === undefined) dropped = now;
        if (listed && dropped !== undefined && returned === undefined) returned = now;
        await sleep(100);
      }
    })();
    publishBaton(VOICE_WATCHING, "1");
    const quitAt = Number(await waitForBaton(VOICE_QUIT_AT));
    if (!Number.isFinite(quitAt)) throw new Error("voice-quit-at is not an epoch ms");
    // Until the drop plus the return watch, or the ceiling with no drop.
    await waitUntil(
      async () =>
        dropped === undefined
          ? Date.now() >= quitAt + QUIT_WATCH_MS
          : Date.now() >= dropped + REAPPEAR_WATCH_MS,
      QUIT_WATCH_MS + REAPPEAR_WATCH_MS + batonTimeout,
      "the quit watch never ended"
    );
    watching = false;
    await watch;
    mark("voice-quit-dropped");
    const took = dropped === undefined ? undefined : dropped - quitAt;
    console.log(
      `[latency] voice-quit-drop ${took === undefined ? `not within ${QUIT_WATCH_MS}` : took}ms deadline=${QUIT_DROP_MS}ms returned=${returned === undefined ? "no" : `${returned - quitAt}ms`}`
    );
    if (took === undefined) {
      throw new Error(`${peer} stayed in the voice panel ${QUIT_WATCH_MS / 1000} s after quitting`);
    }
    if (took > QUIT_DROP_MS + SKEW_MS) {
      throw new Error(
        `${peer}'s quit dropped them from the voice panel after ${took} ms, over ${QUIT_DROP_MS} ms`
      );
    }
    if (returned !== undefined) {
      throw new Error(
        `${peer} came back to the voice panel ${returned - quitAt - took} ms after their quit dropped them`
      );
    }
    return `${peer}'s quit dropped them from the voice panel in ${took} ms, and they stayed gone ${REAPPEAR_WATCH_MS / 1000} s`;
  });
});
