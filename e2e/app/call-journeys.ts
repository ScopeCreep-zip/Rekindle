import type { Browser } from "webdriverio";
import {
  NET_WAIT_MS,
  press,
  shown,
  switchTo,
  WAIT_MS,
  waitForHandle,
  waitUntil,
} from "../walk/helpers.ts";
import { BUDDY } from "../walk/nav.ts";

/** What `b`'s current window says when a call does not start: its alerts, statuses and toasts. */
async function windowSays(b: Browser): Promise<string> {
  return (await b.execute(() =>
    Array.from(document.querySelectorAll("[role=alert], [role=status], .toast-item"))
      .map((el) => el.textContent?.trim() ?? "")
      .filter(Boolean)
      .join(" | ")
  )) as string;
}

/** In the DM window `b` is on, start a voice call with `peer`. */
export async function call(b: Browser, peer: string): Promise<void> {
  await press(b, await shown(b, voiceCallButton(peer), NET_WAIT_MS));
}

export const voiceCallButton = (peer: string): string =>
  `[aria-label="Start voice call with ${peer}"]`;

/** `b`'s buddy list shows the incoming-call modal from `from`. */
export async function rings(b: Browser, from: string, timeout = NET_WAIT_MS): Promise<void> {
  await switchTo(b, BUDDY);
  const modal = await shown(b, ".incoming-call-modal", timeout).catch(async () => {
    throw new Error(
      `no incoming call from ${from} rang; the buddy list says: ${(await windowSays(b)) || "nothing"}`
    );
  });
  await waitUntil(
    async () => (await modal.getText()).includes(from),
    WAIT_MS,
    `the ringing call is not from ${from}`
  );
}

/** Wait for the active panel in the Host's call window, then restore the previous window. */
export async function connected(b: Browser, match: (handle: string) => boolean): Promise<string> {
  const previous = await b.getWindowHandle();
  const handle = await waitForHandle(b, match, NET_WAIT_MS);
  await switchTo(b, handle);
  try {
    await shown(b, ".active-call-panel", NET_WAIT_MS).catch(async () => {
      throw new Error(
        `the call never connected; the window says: ${(await windowSays(b)) || "nothing"}`
      );
    });
    return handle;
  } finally {
    if (handle !== previous) await switchTo(b, previous);
  }
}
