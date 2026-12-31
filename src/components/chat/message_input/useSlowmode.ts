import { createMemo, createSignal } from "solid-js";
import { useNodeNow } from "../../../hooks/useNodeNow";
import { nodeNowMs } from "../../../ipc/node_time";
import type { MessageInputProps } from "./types";

// Persists the most recent successful-send timestamp per channel/peer across
// MessageInput remounts (switching channels destroys the component but the map
// is module-scoped so the cooldown survives).
const lastSendAtMs = new Map<string, number>();

// Architecture §slowmode — per-channel send cooldown. The component is told
// whether sending is disabled (`effectiveDisabled`) and why
// (`effectiveDisabledMessage`); `recordSent` stamps the last successful send.
export function useSlowmode(props: MessageInputProps) {
  const applies = () => (props.slowmodeSeconds ?? 0) > 0 && !props.bypassSlowmode;
  const now = useNodeNow(applies);
  // Raised by a send, so the cooldown shows before the next tick.
  const [sends, setSends] = createSignal(0);

  const cooldownRemainingMs = createMemo(() => {
    sends();
    if (!applies()) return 0;
    const last = lastSendAtMs.get(props.peerId) ?? 0;
    const cooldown = (props.slowmodeSeconds ?? 0) * 1000;
    return Math.min(cooldown, Math.max(0, cooldown - (now() - last)));
  });

  const cooldownActive = createMemo(() => cooldownRemainingMs() > 0);
  const cooldownLabel = createMemo(() => {
    const remaining = cooldownRemainingMs();
    if (remaining <= 0) return "";
    const seconds = Math.ceil(remaining / 1000);
    return `Slowmode: wait ${seconds}s before sending`;
  });

  const effectiveDisabled = createMemo(
    () => Boolean(props.disabled) || (cooldownActive() && !props.editMode)
  );
  const effectiveDisabledMessage = createMemo(() => {
    if (!props.disabled && cooldownActive() && !props.editMode) return cooldownLabel();
    return props.disabledMessage ?? "You cannot send messages here";
  });

  function recordSent(): void {
    if (applies()) {
      lastSendAtMs.set(props.peerId, nodeNowMs());
      setSends((n) => n + 1);
    }
  }

  return { effectiveDisabled, effectiveDisabledMessage, recordSent };
}
