import type { ChannelCapability, CommunityCapability } from "../ipc/commands/dto_capabilities";
import type { Community } from "../stores/community.store";

/** The Host's refusal of membership-dependent actions on a withdrawn join. */
export function withdrawnActionReason(c: Community | null | undefined): string | null {
  return c?.withdrawn?.reasonText ?? null;
}

export function communityControl(
  reason: string | null,
  label: string | undefined,
  withdrawal: string | null
) {
  return {
    disabled: reason !== null,
    "aria-disabled": reason !== null ? ("true" as const) : undefined,
    "aria-describedby": withdrawal !== null ? "join-withdrawn" : undefined,
    "aria-description": withdrawal === null ? (reason ?? undefined) : undefined,
    title: reason ?? label,
  };
}

/**
 * Why we may not do `cap` in `c`, in the Host's words, or null when we may
 * (never-hide: the control is drawn either way, disabled with this reason).
 */
export function deniedFor(c: Community | undefined, cap: CommunityCapability): string | null {
  return withdrawnActionReason(c) ?? c?.denied?.[cap] ?? null;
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
  return (
    withdrawnActionReason(c) ?? c.channels.find((ch) => ch.id === channelId)?.denied?.[cap] ?? null
  );
}
