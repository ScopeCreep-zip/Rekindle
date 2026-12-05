import { browser } from "@wdio/globals";
import {
  byText,
  gone,
  NET_WAIT_MS,
  press,
  resolveIntent,
  shown,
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
  step,
  user,
  waitForBaton,
} from "../../cross.ts";
import {
  createCommunity,
  createIdentity,
  createInvite,
  joinCommunity,
  openCommunity,
  setCommunityName,
} from "../../journeys.ts";

const COMMUNITY = "Cross-device Calls";
const VOICE = "Cross-device Lounge";

async function listsPeer(listed: boolean): Promise<void> {
  await waitUntil(
    async () => (await voiceNames(browser)).split(" | ").includes(peer) === listed,
    NET_WAIT_MS,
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
});
