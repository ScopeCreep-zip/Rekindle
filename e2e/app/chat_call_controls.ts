import type { Browser } from "webdriverio";
import { NET_WAIT_MS, shown, waitUntil } from "../walk/helpers.ts";

export const START_VOICE =
  ':is([data-chat-call="start"], [data-skin-action="hostVoiceChat"], [data-skin-action="hostGroupVoiceChat"]):not([hidden], [hidden] *)';

/**
 * The window's Call control, once the Host allows it. Where the pack authors
 * the control it is the window's only Call, and the Host turns it off with its
 * reason while it reads the friend as offline (`rekindle-node`
 * `host/skin/capability.rs`, `HostVoiceChat`). Presence lags behind a friend
 * who has just come back, so a journey waits for the control and never
 * presses a disabled one; if the Host keeps it off, the wait fails with the
 * Host's reason.
 */
export async function startVoiceControl(b: Browser): Promise<Awaited<ReturnType<Browser["$"]>>> {
  await shown(b, START_VOICE, NET_WAIT_MS);
  let why = "";
  await waitUntil(
    async () => {
      const state = (await b.execute((selector: string) => {
        const el = document.querySelector<HTMLElement>(selector);
        if (!el) return null;
        return {
          off: el.getAttribute("aria-disabled") === "true",
          why: el.title || el.getAttribute("aria-description") || "",
        };
      }, START_VOICE)) as { off: boolean; why: string } | null;
      why = state?.why ?? "";
      return state !== null && !state.off;
    },
    NET_WAIT_MS,
    "the Host kept the window's Call control disabled"
  ).catch((e: unknown) => {
    throw new Error(
      `${e instanceof Error ? e.message : String(e)}; the control says: ${why || "nothing"}`
    );
  });
  return shown(b, START_VOICE, NET_WAIT_MS);
}

/** Visible call actions in the conversation or the info popup it opens. */
export function voiceControls(b: Browser): Promise<string[]> {
  return b.execute(() => {
    const actions: Record<string, string> = {
      hostVoiceChat: "start",
      hostGroupVoiceChat: "start",
      voiceChat: "join",
      groupVoiceChat: "join",
      cancelVoiceChat: "cancel",
      leaveVoiceChat: "end",
      leaveGroupVoiceChat: "end",
      endVoiceChat: "end",
    };
    return Array.from(
      document.querySelectorAll<HTMLElement>(
        'button[data-chat-call], [role="button"][data-skin-action]'
      )
    ).flatMap((el) => {
      const control = el.dataset.chatCall ?? actions[el.dataset.skinAction ?? ""];
      return control && el.checkVisibility() ? [control] : [];
    });
  });
}

export function voiceControlFindings(label: string, controls: string[]): string[] {
  return ["start", "join", "cancel", "end"].flatMap((action) => {
    const count = controls.filter((control) => control === action).length;
    return count > 1 || (action === "start" && count !== 1)
      ? [`${label}: found ${count} voice controls for ${action}`]
      : [];
  });
}
