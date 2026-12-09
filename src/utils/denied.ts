import type {
  ChannelCapability,
  CommunityCapability,
  WithdrawalAction,
} from "../ipc/commands/dto_capabilities";
import type { Community } from "../stores/community.store";

export function withdrawalDenied(
  c: Community | null | undefined,
  action: WithdrawalAction
): string | null {
  return c?.withdrawn?.controls.actions[action] ?? null;
}

export function communityControl(
  reason: string | null,
  label: string | undefined,
  withdrawal: string | null
) {
  return {
    disabled: reason !== null,
    "aria-disabled": reason !== null ? ("true" as const) : undefined,
    "aria-describedby": reason !== null && withdrawal !== null ? "join-withdrawn" : undefined,
    "aria-description": reason === withdrawal ? undefined : (reason ?? undefined),
    title: reason ?? label,
  };
}

/**
 * Why we may not do `cap` in `c`, in the Host's words, or null when we may
 * (never-hide: the control is drawn either way, disabled with this reason).
 */
export function deniedFor(c: Community | undefined, cap: CommunityCapability): string | null {
  const denied = c?.withdrawn ? c.withdrawn.controls.community : c?.denied;
  return denied?.[cap] ?? null;
}

/**
 * Why we may not do the channel-scoped `cap` in channel `channelId` of `c`
 * (judged with the channel's overwrites by the Host), or null when we may.
 */
export function channelDeniedFor(
  c: Community | null | undefined,
  channelId: string | null | undefined,
  cap: ChannelCapability
): string | null {
  if (!c || !channelId) return null;
  const denied = c.withdrawn
    ? c.withdrawn.controls.channel
    : c.channels.find((ch) => ch.id === channelId)?.denied;
  return denied?.[cap] ?? null;
}
