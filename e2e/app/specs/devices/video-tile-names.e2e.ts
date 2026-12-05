// Contract VN2 (call and video names): a community call's video tile is
// labelled with its sender's name as the Host serves it, the voice roster's
// shown name, never empty and never a key: the community call stage's
// tile (call_stage/ParticipantTile.tsx) names it over the video.
// Under ADR 0016 a frame decodes only with the sender-owned key the Host
// hands out on roster admission, so a drawn tile's sender is already in the
// served roster; an empty label would be a UI ordering gap. Every sample
// counts, from the first remote tile drawn.
//
// Two real apps (wdio.devices-peers.conf.ts: alice, bob). Alice makes a
// community and its voice channel; Bob joins by invite. Each names their
// community card (the roster's shown name, VN1). Both join the voice channel
// from the call stage; Bob starts his camera from the call controls. Alice's
// remote tile must read "Bob" at every sample. A voice channel opens the
// microphone and a camera opens video capture: Linux only (no TCC prompt on
// the Mac).
//
// The second case proves the webcam itself works end to end: Bob's own
// preview and Alice's tile for him both show live camera frames (a picture
// with detail that keeps changing), not a blank or frozen canvas. Only Bob
// opens the camera: Rekindle is the sole opener of the device (`v4l2src`
// on `/dev/videoN`, rekindle-video-capture/src/device.rs), so a second app
// on the same machine could not stream it at the same time.

import { expect, multiRemoteBrowser } from "@wdio/globals";
import type { Browser } from "webdriverio";
import {
  byText,
  gone,
  NET_WAIT_MS,
  resolveIntent,
  shown,
  typeInto,
  WAIT_MS,
  waitUntil,
} from "../../../walk/helpers.ts";
import { setValue } from "../../../walk/nav.ts";
import {
  createCommunity,
  createIdentity,
  createInvite,
  joinCommunity,
  newUser,
  openCommunity,
  setCommunityName,
  type User,
} from "../../journeys.ts";
import { shot } from "../../shots.ts";

const app = (name: "alice" | "bob"): Browser =>
  multiRemoteBrowser.getInstance(name) as unknown as Browser;

const PLACE = "Video Hall";
const VOICE = "Lounge";
/** `b` joins the voice channel from the call stage's Join button (CallStage.tsx). */
async function joinVoice(b: Browser): Promise<void> {
  await (await byText(b, ".channel-item", VOICE, NET_WAIT_MS)).click();
  await (await shown(b, ".call-stage-join-btn", WAIT_MS)).click();
  await shown(b, ".voice-panel", NET_WAIT_MS);
}

/** The names on the remote video tiles of `b`'s call stage (ParticipantTile:
 *  a stage tile with a decoder canvas that is not mirrored; only our own
 *  camera mirrors). Each tile's name is counted, empty or not. */
async function remoteLabels(b: Browser): Promise<string[]> {
  return (await b.execute(() =>
    Array.from(document.querySelectorAll(".call-stage-tile"))
      .filter(
        (t) =>
          t.querySelector(".call-stage-tile-canvas") !== null &&
          !t.classList.contains("call-stage-tile-mirror")
      )
      .map((t) =>
        (t.querySelector(".call-stage-tile-name")?.textContent ?? "").replace(/\s+/g, " ").trim()
      )
  )) as string[];
}

/** Luma of a stage tile's picture (its decoder canvas, else its video),
 *  downsampled to 64x48. `mirror` picks our own camera's tile; otherwise
 *  the first remote tile that shows a picture. Null when no such tile. */
async function tileLuma(b: Browser, mirror: boolean): Promise<number[] | null> {
  return (await b.execute((own: boolean) => {
    // Only tiles that show a picture: a participant whose camera is off
    // (our own avatar tile, "Alice (you)") has neither canvas nor video.
    const picture = ".call-stage-tile-canvas canvas, video.call-stage-tile-video";
    const tile = Array.from(document.querySelectorAll(".call-stage-tile")).find(
      (t) =>
        t.classList.contains("call-stage-tile-mirror") === own && t.querySelector(picture) !== null
    );
    // ParticipantTile: the decoder's canvas is appended inside the
    // `.call-stage-tile-canvas` wrapper; a tile without one shows its
    // `<video>` instead.
    const canvas = tile?.querySelector<HTMLCanvasElement>(".call-stage-tile-canvas canvas");
    const video = tile?.querySelector<HTMLVideoElement>("video.call-stage-tile-video");
    const src = canvas ?? video;
    const [w, h] = canvas
      ? [canvas.width, canvas.height]
      : [video?.videoWidth ?? 0, video?.videoHeight ?? 0];
    if (!src || w === 0 || h === 0) return null;
    const small = document.createElement("canvas");
    small.width = 64;
    small.height = 48;
    const ctx = small.getContext("2d");
    if (!ctx) return null;
    ctx.drawImage(src, 0, 0, 64, 48);
    const px = ctx.getImageData(0, 0, 64, 48).data;
    const out: number[] = [];
    for (let i = 0; i < px.length; i += 4)
      out.push(0.299 * px[i] + 0.587 * px[i + 1] + 0.114 * px[i + 2]);
    return out;
  }, mirror)) as number[] | null;
}

const W = 64;
const H = 48;
/** An edge: a luma step this large between neighbours (central difference)
 *  after a 3x3 blur. Calibrated on Linux's covered camera (160x120 GRAY8:
 *  luma 91-138 as a smooth vignette, sensor noise 2.4 mean |diff| per
 *  frame): at 64x48 the vignette steps about 1.5 per pixel and the blurred
 *  noise well under 1, so a covered lens has no edge at all. */
const EDGE_STEP = 12;
/** A scene has detail: at least this share of pixels on an edge. */
const MIN_EDGES = 0.02;
/** Frames differ: mean |luma change| between the samples. A frozen decoder
 *  or a static placeholder repeats the picture exactly (0); a live camera
 *  never does, even on a still scene (sensor noise survives the encoder).
 *  This proves liveness, not motion; detail is EDGE_STEP's job. */
const MIN_CHANGE = 0.2;

function blur(l: number[]): number[] {
  const at = (x: number, y: number) =>
    l[Math.min(H - 1, Math.max(0, y)) * W + Math.min(W - 1, Math.max(0, x))];
  return l.map((_, i) => {
    const x = i % W;
    const y = Math.floor(i / W);
    let sum = 0;
    for (let dy = -1; dy <= 1; dy++) for (let dx = -1; dx <= 1; dx++) sum += at(x + dx, y + dy);
    return sum / 9;
  });
}

/** Share of interior pixels whose blurred luma gradient is an edge. */
function edgeShare(l: number[]): number {
  const b = blur(l);
  let edges = 0;
  for (let y = 1; y < H - 1; y++)
    for (let x = 1; x < W - 1; x++) {
      const gx = (b[y * W + x + 1] - b[y * W + x - 1]) / 2;
      const gy = (b[(y + 1) * W + x] - b[(y - 1) * W + x]) / 2;
      if (Math.hypot(gx, gy) >= EDGE_STEP) edges += 1;
    }
  return edges / ((W - 2) * (H - 2));
}

type Frames = { edges: number[]; change: number };

/** Two samples of a tile 1.5 s apart: each one's edge share, and the mean
 *  luma change between them. */
async function liveFrames(b: Browser, mirror: boolean): Promise<Frames> {
  const one = await tileLuma(b, mirror);
  await new Promise((r) => setTimeout(r, 1500));
  const two = await tileLuma(b, mirror);
  if (!one || !two) return { edges: [], change: 0 };
  const change = one.reduce((x, y, i) => x + Math.abs(y - two[i]), 0) / one.length;
  return { edges: [edgeShare(one), edgeShare(two)], change };
}

describe("a community call's video tiles carry the Host's names (VN2)", function () {
  this.timeout(1_800_000);
  const alice: User = { ...newUser("vt-alice"), displayName: "Alice" };
  const bob: User = { ...newUser("vt-bob"), displayName: "Bob" };

  it("Alice's tile for Bob's camera reads Bob from its first frame on", async () => {
    if (process.platform === "darwin")
      throw new Error(
        "macOS: a voice channel and a camera open capture (a TCC check); run this on Linux"
      );
    const a = app("alice");
    const b = app("bob");
    await Promise.all([createIdentity(a, alice), createIdentity(b, bob)]);

    // Alice's community, its voice channel (as show-voice makes one), and an invite.
    await createCommunity(a, alice, PLACE);
    await openCommunity(a, PLACE);
    await setCommunityName(a, alice, alice.displayName);
    await (await shown(a, '[title="Create Channel"]')).click();
    await typeInto(await shown(a, 'input[placeholder="Channel name..."]'), VOICE);
    await setValue(a, ".modal-container select.form-select", "voice");
    await (await a.$('.modal-container button[type="submit"]')).click();
    await resolveIntent(a, { passphrase: alice.passphrase, appearMs: 3000 });
    await gone(a, 'input[placeholder="Channel name..."]', NET_WAIT_MS);
    const link = await createInvite(a, alice, 1);

    // Bob joins and names his card.
    await joinCommunity(b, bob, link, PLACE);
    await openCommunity(b, PLACE);
    await setCommunityName(b, bob, bob.displayName);

    // Both in the voice channel; Alice's roster shows Bob by his served name.
    await joinVoice(a);
    await joinVoice(b);
    await byText(a, ".voice-panel", bob.displayName, NET_WAIT_MS);

    // Bob starts his camera from the call controls (CallControlBar.tsx).
    await (await shown(b, '[aria-label^="Start camera"]', NET_WAIT_MS)).click();
    await shown(b, '[aria-label="Stop camera"]', WAIT_MS);

    // Alice: every sample from her first remote tile on, for 10 s more.
    const off: string[][] = [];
    let samples = 0;
    let first: string[] = [];
    await waitUntil(
      async () => {
        first = await remoteLabels(a);
        return first.length > 0;
      },
      NET_WAIT_MS,
      ""
    ).catch(() => {
      throw new Error("Alice never drew a remote video tile for Bob's camera");
    });
    for (let labels = first, until = Date.now() + 10_000; ; labels = await remoteLabels(a)) {
      samples += 1;
      if (labels.some((l) => l !== bob.displayName) && off.length < 10) off.push(labels);
      if (Date.now() >= until) break;
      await new Promise((r) => setTimeout(r, 250));
    }
    const last = await remoteLabels(a);
    const hexRuns =
      last
        .join(" ")
        .toLowerCase()
        .match(/[0-9a-f]{8,}/g) ?? [];
    console.log(
      `[video-tile] first remote labels ${JSON.stringify(first)}; ${samples} samples; off samples (a label empty or not the served name): ${JSON.stringify(off)}; last ${JSON.stringify(last)}`
    );
    await shot("video-tile-names");

    expect({ firstSample: first, off, last, hexRuns }).toEqual({
      firstSample: [bob.displayName],
      off: [],
      last: [bob.displayName],
      hexRuns: [],
    });
  });

  // Runs on the call the first case left up: Bob's camera is still on.
  it("Bob's webcam shows live frames in his preview and on Alice's tile", async () => {
    const a = app("alice");
    const b = app("bob");
    const own = await liveFrames(b, true);
    const remote = await liveFrames(a, false);
    console.log(
      `[video-live] bounds: edge share >= ${MIN_EDGES} (step ${EDGE_STEP}), change > ${MIN_CHANGE}; Bob's preview edges ${JSON.stringify(own.edges)} change ${own.change}; Alice's tile edges ${JSON.stringify(remote.edges)} change ${remote.change}`
    );
    await shot("video-live");
    const live = (f: Frames) =>
      f.edges.length === 2 && f.edges.every((e) => e >= MIN_EDGES) && f.change > MIN_CHANGE;
    expect({ bobPreview: live(own), aliceTile: live(remote) }).toEqual({
      bobPreview: true,
      aliceTile: true,
    });
  });
});
