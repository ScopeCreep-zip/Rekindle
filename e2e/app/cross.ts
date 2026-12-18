import { mkdirSync, writeFileSync } from "node:fs";
import { readFile } from "node:fs/promises";
import path from "node:path";
import { browser } from "@wdio/globals";
import { doubleClick, resolveIntent, sleep, typeAndSend, waitUntil } from "../walk/helpers.ts";
import { crossEnvironment } from "./cross-env.ts";
import { DEADLINE_MS, judgeLocal, PEER_PACE_MS, seeStamped, stamped } from "./cross-latency.ts";
import { friendRow, newUser, openChat } from "./journeys.ts";
import { shot } from "./shots.ts";

const { role, directory, batonTimeout, voiceQuitter } = crossEnvironment();

export { batonTimeout };
export const isAlice = role === "mac";
export const user = { ...newUser(role), displayName: isAlice ? "Alice" : "Bob" };
export const peer = isAlice ? "Bob" : "Alice";
/** This machine quits at the end of the community voice call (cross-env.ts). */
export const quitsVoice = voiceQuitter === (isAlice ? "alice" : "bob");
export const FRIEND_CODE = "alice-friend-code";
export const COMMUNITY_INVITE = "community-invite";
/** Bob's fresh code after Alice removed him (specs/cross/removal.e2e.ts): the one baton Bob publishes. */
export const BOB_FRIEND_CODE = "bob-friend-code";
/** The member who stays is watching its voice panel; the quitter may quit (call-quit). */
export const VOICE_WATCHING = "voice-watching";
/** The quitter's clock at its Quit click, epoch ms, printed by the spec process, which outlives the app. */
export const VOICE_QUIT_AT = "voice-quit-at";
/**
 * Bob finished readd-dm, passed or failed: Alice stays until then, so her
 * DmAck for his first message, held 2 to 10 s before it is sent
 * (rekindle-transport dm/ack.rs ACK_DELAY_MIN_MS/MAX_MS), leaves while her app runs.
 */
export const BOB_READD_DM = "bob-readd-dm";
/**
 * Alice finished readd-dm's reply, Delivered or not: Bob stays until then,
 * so his DmAck for her reply, held 2 to 10 s before it is sent, leaves
 * while his app runs (the mirror of `BOB_READD_DM`).
 */
export const ALICE_READD_DM = "alice-readd-dm";
/** Bob's run ended, passed or failed: Alice's app stays up until then. */
export const BOB_DONE = "bob-done";

type Baton =
  | typeof FRIEND_CODE
  | typeof COMMUNITY_INVITE
  | typeof BOB_FRIEND_CODE
  | typeof VOICE_WATCHING
  | typeof VOICE_QUIT_AT
  | typeof BOB_READD_DM
  | typeof ALICE_READD_DM
  | typeof BOB_DONE;

export function publishBaton(name: Baton, value: string): void {
  if (!value || /\s/.test(value)) throw new Error(`Invalid value for baton "${name}"`);
  console.log(`[cross-baton] ${name}=${value}`);
  // The worker's stdout reaches the run log in bursts, seconds late; the
  // relay reads this file instead, written before the step goes on.
  const published = path.join(directory, "published");
  mkdirSync(published, { recursive: true });
  writeFileSync(path.join(published, name), `${value}\n`);
}

/**
 * Wait for the peer to finish a stretch it publishes `name` at, without
 * failing this machine's step when it never does (the peer's own steps
 * report their failures): how long it waited, for the step's detail.
 */
export async function awaitPeerFinished(name: Baton): Promise<string> {
  const started = Date.now();
  const finished = await waitForBaton(name).then(
    () => true,
    () => false
  );
  return `${peer} ${finished ? "finished" : "did not report finishing"} after ${Date.now() - started} ms`;
}

export async function waitForBaton(name: Baton): Promise<string> {
  const file = path.join(directory, name);
  const deadline = Date.now() + batonTimeout;
  for (;;) {
    const value = await readFile(file, "utf8").catch((error: NodeJS.ErrnoException) => {
      if (error.code === "ENOENT") return "";
      throw new Error(`Could not read baton "${name}" at ${file}: ${error.message}`);
    });
    const baton = value.trim();
    if (baton) {
      if (/\s/.test(baton)) throw new Error(`Expected one value in baton "${name}" at ${file}`);
      return baton;
    }
    if (Date.now() >= deadline) {
      throw new Error(`Timed out after ${batonTimeout} ms waiting for baton "${name}" at ${file}`);
    }
    await sleep(Math.min(250, deadline - Date.now()));
  }
}

function errorLine(error: unknown): string {
  return String(error instanceof Error ? error.message : error)
    .replace(/\s+/g, " ")
    .trim();
}

/**
 * A `[cross]` line's clock: the wall-clock end (UTC, ms) and the step's
 * duration, so the two machines' lines line up hop by hop against the
 * delivery targets (docs/architecture/communities-overview.md:276).
 */
function clock(started: number): string {
  return `at=${new Date().toISOString()} took=${Date.now() - started}ms`;
}

/** Use the active window for evidence even when the step fails. */
export function step(name: string, run: () => Promise<string>): void {
  it(name, async () => {
    const started = Date.now();
    let captured = false;
    try {
      const detail = await run();
      const timed = clock(started);
      captured = true;
      await shot(`${role}-${name}`);
      console.log(`[cross] ${name} ok ${timed} ${detail}`);
    } catch (error) {
      const timed = clock(started);
      if (!captured) await shot(`${role}-${name}-failed`).catch(() => undefined);
      console.log(`[cross] ${name} fail ${timed} ${errorLine(error)}`);
      throw error;
    }
  });
}

let dmWindow: string | undefined;

export async function openPeerDm(): Promise<void> {
  if (dmWindow) {
    if ((await browser.getWindowHandle()) !== dmWindow) {
      // The app raises the window on a friend-row activation. A WebDriver
      // context switch alone leaves the OS focus where it was.
      await doubleClick(browser, await friendRow(browser, peer));
      await browser.switchToWindow(dmWindow);
    }
  } else {
    await openChat(browser, peer);
    dmWindow = await browser.getWindowHandle();
  }
}

/** Send `text` stamped with its send time; resolves to the send time. */
export async function sendChat(text: string): Promise<number> {
  const body = stamped(text);
  await typeAndSend(browser, ".message-input-field", body);
  await resolveIntent(browser, { passphrase: user.passphrase, appearMs: 1500 });
  return Number(body.slice(body.lastIndexOf("t=") + 2));
}

/** See the peer's stamped `text` and judge its hop as `name`. */
export async function seeChat(name: string, text: string): Promise<string> {
  return seeStamped(name, ".chat-message", text, DEADLINE_MS.dm);
}

/**
 * Wait for `text`'s receipt. A Delivered is judged from `sent` (the hop
 * there and the DmAck back); a Read waits on the peer opening the
 * conversation, which the lead pairs from both machines' marks.
 */
export async function receipt(
  text: string,
  state: "Delivered" | "Read",
  { allowRead = false, sent }: { allowRead?: boolean; sent?: number } = {}
): Promise<string> {
  let last = "";
  await waitUntil(
    async () => {
      last = await browser.execute((body) => {
        const row = Array.from(document.querySelectorAll(".chat-message")).find((element) =>
          element.textContent?.includes(body)
        );
        return row?.querySelector(".message-status")?.getAttribute("aria-label") ?? "no receipt";
      }, text);
      return last === state || (allowRead && last === "Read");
    },
    PEER_PACE_MS,
    ""
  ).catch(() => {
    throw new Error(`"${text}" did not reach ${state} (last: ${last || "no receipt"})`);
  });
  return sent === undefined
    ? `saw ${last}`
    : judgeLocal(`${state} ${text}`, sent, DEADLINE_MS.delivered);
}

export async function sendSignal(name: string): Promise<void> {
  await openPeerDm();
  const text = `cross-step ${name} from ${user.displayName}`;
  const sent = await sendChat(text);
  await receipt(text, "Delivered", { allowRead: true, sent });
}

export async function waitForSignal(name: string): Promise<void> {
  await openPeerDm();
  await seeChat(`signal ${name}`, `cross-step ${name} from ${peer}`);
}
