import type { Channel, Community } from "../../stores/community.store";

/** Use the same Host reason for the composer and all its controls. */
export function postingDisabledReason(
  community: Community | undefined,
  channel: Channel | undefined
): string | undefined {
  return (
    community?.withdrawn?.postingDisabledReason ??
    community?.removed?.postingDisabledReason ??
    community?.deviceReEnrol?.postingDisabledReason ??
    channel?.denied?.sendMessages ??
    community?.keyStatus?.postingDisabledReason ??
    undefined
  );
}
