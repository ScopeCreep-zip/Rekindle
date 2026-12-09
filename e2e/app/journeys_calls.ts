// Call journeys for the device specs: reaching the dedicated call window the
// Host opens for a 1:1 call (the active call panel mounts only there).

import type { Browser } from "webdriverio";
import { NET_WAIT_MS, press, shown, switchTo, WAIT_MS, waitForHandle } from "../walk/helpers.ts";
import { BUDDY } from "../walk/nav.ts";
import { startVoiceControl } from "./chat_call_controls.ts";
import { friendsView } from "./journeys.ts";
import { SHOW_VOICE_PACK } from "./skin-pack.ts";

/** Press the test skin's Show Voice button in the buddy list. */
export async function pressShowVoice(b: Browser): Promise<void> {
  await switchTo(b, BUDDY);
  await friendsView(b);
  await press(b, await shown(b, `[data-skin-node="${SHOW_VOICE_PACK.node}"]`, NET_WAIT_MS));
}

/** Start in the peer's DM and use Show Voice to open the still-outgoing call. */
export async function openOutgoingCallWindow(b: Browser, peer: string): Promise<void> {
  const chat = await b.getWindowHandle();
  await press(b, await startVoiceControl(b));
  await switchTo(b, BUDDY);
  try {
    await shown(b, ".outgoing-call-panel", WAIT_MS * 3);
  } catch {
    await switchTo(b, chat);
    const said = await b.execute(() =>
      Array.from(document.querySelectorAll("[role=alert], [role=status]"))
        .map((el) => el.textContent?.trim() ?? "")
        .filter(Boolean)
        .join(" | ")
    );
    throw new Error(`the call never started. The chat window says "${said || "nothing"}"`);
  }

  // The Host opens the window on acceptance. For a peer that never answers,
  // Show Voice can open the outgoing call in the same dedicated window.
  const before = await b.getWindowHandles();
  await pressShowVoice(b);
  const call = await waitForHandle(
    b,
    (h) => h.startsWith("call-") && !before.includes(h),
    NET_WAIT_MS
  );
  await b.switchToWindow(call);
  await shown(b, ".active-call-panel-header", WAIT_MS * 3);
}
