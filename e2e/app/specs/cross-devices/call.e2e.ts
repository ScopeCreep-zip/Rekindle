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
/** The Host's media-ready gate, as the call bar's screen-share button says
 *  it (CallControlBar.tsx): closed reads "preview only". In a two-member
 *  call the gate closes with reason roster-empty only when the SIGNALING
 *  roster loses the other member (VoiceRosterChanged), never on the
 *  receive loop's 5 s media-silence timeout, which empties the voice panel
 *  of a quiet member (defect 133). */
const SHARE_SCREEN = '.call-control-bar button[aria-label="Share screen"]';

/** What the member who stays saw of the quitter, each at its first poll. */
interface QuitWatch {
  /** The voice panel stopped listing them. */
  panelDrop?: number;
  /** The panel listed them again after that. */
  panelBack?: number;
  /** The media-ready gate closed: the signaling roster lost them. */
  rosterDrop?: number;
  /** The gate opened again after that: a join of theirs landed. */
  rosterBack?: number;
}

async function gateOpen(): Promise<boolean> {
  const button = await browser.$(SHARE_SCREEN);
  if (!(await button.isExisting())) return false;
  return !((await button.getAttribute("title")) ?? "").includes("preview only");
}

/** Poll the panel and the gate every 100 ms until `stop()` says so. */
async function watchQuitter(seen: QuitWatch, stop: () => boolean): Promise<void> {
  while (!stop()) {
    const listed = (await voiceNames(browser)).split(" | ").includes(peer);
    const open = await gateOpen();
    const now = Date.now();
    if (!listed && seen.panelDrop === undefined) seen.panelDrop = now;
    if (listed && seen.panelDrop !== undefined && seen.panelBack === undefined)
      seen.panelBack = now;
    if (!open && seen.rosterDrop === undefined) seen.rosterDrop = now;
    if (open && seen.rosterDrop !== undefined && seen.rosterBack === undefined)
      seen.rosterBack = now;
    await sleep(100);
  }
}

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
    // who). #125 claims (a) the quit sends our leave and (b) no join of ours
    // follows it. The member who stays reads (a) on the signaling roster
    // (the media-ready gate) and (b) on both the gate and the voice panel.
    // It is watching before the quitter is told to quit; the quitter's clock
    // at the click comes by baton, printed by the spec process, which
    // outlives the app. Both clocks keep NTP time (SKEW_MS, cross-latency.ts).
    await (await byText(browser, ".channel-item", VOICE, NET_WAIT_MS)).click();
    await joinFromStage(browser);
    // The peer finishes its own leave first (call-leave): its pace, not the network's.
    await listsPeer(true, batonTimeout);
    if (quitsVoice) {
      await selectChannel(browser, TEXT);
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
    // The stayer stays on the voice channel, where the call bar shows the gate.
    await waitUntil(
      gateOpen,
      NET_WAIT_MS,
      `the media-ready gate never opened with ${peer} in the call`
    );
    const seen: QuitWatch = {};
    let watching = true;
    const watch = watchQuitter(seen, () => !watching);
    publishBaton(VOICE_WATCHING, "1");
    const quitAt = Number(await waitForBaton(VOICE_QUIT_AT));
    if (!Number.isFinite(quitAt)) throw new Error("voice-quit-at is not an epoch ms");
    // Until the roster's drop plus the return watch, or the ceiling with no drop.
    await waitUntil(
      async () =>
        seen.rosterDrop === undefined
          ? Date.now() >= quitAt + QUIT_WATCH_MS
          : Date.now() >= Math.max(seen.rosterDrop, quitAt + QUIT_DROP_MS) + REAPPEAR_WATCH_MS,
      QUIT_WATCH_MS + REAPPEAR_WATCH_MS + batonTimeout,
      "the quit watch never ended"
    );
    watching = false;
    await watch;
    mark("voice-quit-dropped");
    await shot(`${user.displayName}-after-quit`);
    const since = (t: number | undefined): string => (t === undefined ? "none" : `${t - quitAt}ms`);
    // The panel: a quiet quitter can be gone from it before the quit, on
    // the media timeout (defect 133). That is printed, never counted.
    const preQuit = seen.panelDrop !== undefined && seen.panelDrop < quitAt - SKEW_MS;
    console.log(
      preQuit
        ? `[latency] voice-quit-drop pre-quit-timeout=${quitAt - (seen.panelDrop ?? quitAt)}ms (defect 133: the media timeout emptied the panel; not the quit's drop)`
        : `[latency] voice-quit-drop ${since(seen.panelDrop)} deadline=${QUIT_DROP_MS}ms`
    );
    console.log(
      `[latency] voice-quit-leave ${since(seen.rosterDrop)} deadline=${QUIT_DROP_MS}ms (signaling roster, media-ready gate) panel-back=${since(seen.panelBack)} roster-back=${since(seen.rosterBack)}`
    );
    // (a) The quit's leave reached us: the signaling roster lost them, not
    // before the quit and within the bound.
    if (seen.rosterDrop === undefined) {
      throw new Error(
        `${peer} stayed in the signaling roster ${QUIT_WATCH_MS / 1000} s after quitting`
      );
    }
    if (seen.rosterDrop < quitAt - SKEW_MS) {
      throw new Error(
        `the media-ready gate closed ${quitAt - seen.rosterDrop} ms before ${peer} quit`
      );
    }
    const took = seen.rosterDrop - quitAt;
    if (took > QUIT_DROP_MS + SKEW_MS) {
      throw new Error(
        `${peer}'s quit left the signaling roster after ${took} ms, over ${QUIT_DROP_MS} ms`
      );
    }
    // Gone from the panel by the bound, by either cause.
    if (seen.panelDrop === undefined || seen.panelDrop > quitAt + QUIT_DROP_MS + SKEW_MS) {
      throw new Error(
        `${peer} was still in the voice panel ${QUIT_DROP_MS / 1000} s after quitting`
      );
    }
    // (b) No join of theirs after the leave: neither view takes them back.
    if (seen.rosterBack !== undefined || seen.panelBack !== undefined) {
      throw new Error(
        `${peer} came back after their quit (roster ${since(seen.rosterBack)}, panel ${since(seen.panelBack)} after voice-quit-at)`
      );
    }
    return `${peer}'s quit left the signaling roster in ${took} ms; the panel ${preQuit ? "had already dropped them on the media timeout (defect 133)" : `dropped them in ${since(seen.panelDrop)}`}; neither took them back`;
  });
});
