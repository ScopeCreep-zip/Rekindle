import type { SkinAction, SkinShell } from "../ipc/commands/dto_skin_tree";

const communityLabels: Partial<Record<SkinAction["kind"], string>> = {
  hostVoiceChat: "Call",
  voiceChat: "Call",
  muteSelf: "Mute",
  unmuteSelf: "Unmute",
  joinFriend: "Join",
  joinGameLobby: "Join",
  profileFriend: "Profile",
  viewProfile: "Profile",
};

/** Words for a skin action: its accessible name where the pack draws its label as art. */
export function actionLabel(a: SkinAction, window?: SkinShell["window"]): string {
  const label = window === "community" ? communityLabels[a.kind] : undefined;
  if (label) return label;
  const words = a.kind.replace(/([A-Z])/g, " $1").toLowerCase();
  const arg =
    "arg" in a && typeof a.arg === "string"
      ? ` ${a.arg.replace(/([A-Z])/g, " $1").toLowerCase()}`
      : "";
  return (words + arg).replace(/^./, (c) => c.toUpperCase());
}
