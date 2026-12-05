import { readFile } from "node:fs/promises";
import path from "node:path";
import { browser } from "@wdio/globals";
import {
  byText,
  doubleClick,
  NET_WAIT_MS,
  resolveIntent,
  sleep,
  typeAndSend,
  waitUntil,
} from "../walk/helpers.ts";
import { crossEnvironment } from "./cross-env.ts";
import { friendRow, newUser, openChat } from "./journeys.ts";
import { shot } from "./shots.ts";

const { role, directory, batonTimeout } = crossEnvironment();

export { batonTimeout };
export const isAlice = role === "mac";
export const user = { ...newUser(role), displayName: isAlice ? "Alice" : "Bob" };
export const peer = isAlice ? "Bob" : "Alice";
export const FRIEND_CODE = "alice-friend-code";
export const COMMUNITY_INVITE = "community-invite";

type Baton = typeof FRIEND_CODE | typeof COMMUNITY_INVITE;

export function publishBaton(name: Baton, value: string): void {
  if (!value || /\s/.test(value)) throw new Error(`Invalid value for baton "${name}"`);
  console.log(`[cross-baton] ${name}=${value}`);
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

export async function sendChat(text: string): Promise<void> {
  await typeAndSend(browser, ".message-input-field", text);
  await resolveIntent(browser, { passphrase: user.passphrase, appearMs: 1500 });
}

export async function seeChat(text: string): Promise<void> {
  await byText(browser, ".chat-message", text, NET_WAIT_MS);
}

export async function receipt(
  text: string,
  state: "Delivered" | "Read",
  allowRead = false
): Promise<void> {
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
    NET_WAIT_MS,
    ""
  ).catch(() => {
    throw new Error(`"${text}" did not reach ${state} (last: ${last || "no receipt"})`);
  });
}

export async function sendSignal(name: string): Promise<void> {
  await openPeerDm();
  const text = `cross-step ${name} from ${user.displayName}`;
  await sendChat(text);
  await receipt(text, "Delivered", true);
}

export async function waitForSignal(name: string): Promise<void> {
  await openPeerDm();
  await seeChat(`cross-step ${name} from ${peer}`);
}
