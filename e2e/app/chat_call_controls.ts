import type { Browser } from "webdriverio";

export const START_VOICE =
  ':is([data-chat-call="start"], [data-skin-action="hostVoiceChat"], [data-skin-action="hostGroupVoiceChat"]):not([hidden], [hidden] *)';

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
