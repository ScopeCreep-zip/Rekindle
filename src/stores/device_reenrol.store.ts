import type { DeviceReEnrolControl } from "../ipc/channels/community_governance_events";
import { communityState, setCommunityState } from "./community.store";
import { getRecordEntry } from "./record-entry";

/**
 * The Host's re-enrol control (`CommunityView.deviceReEnrol`) arrives two
 * ways: in every community details read, and in each `catchUp` event (sent
 * on hold and release). A read that began before a catch-up event for the
 * same community is older than that event, so its control is not applied.
 * Each community counts its catch-up events; a read notes the count when it
 * starts and applies only if it is unchanged.
 */
const events = new Map<string, number>();

/** Check each community in a multi-community snapshot against live events. */
export function deviceReEnrolMarks(): ReadonlyMap<string, number> {
  return new Map(events);
}

/** Count a catch-up event for `community` and apply its control. */
export function applyDeviceReEnrolEvent(community: string, control: DeviceReEnrolControl): void {
  events.set(community, (events.get(community) ?? 0) + 1);
  const row = communityState.communities[community];
  if (!row || row.withdrawn) return;
  setCommunityState((draft) => {
    getRecordEntry(draft.communities, community).deviceReEnrol = control;
  });
}

/** The catch-up count for `community`, noted when a details read starts. */
export function deviceReEnrolMark(community: string): number {
  return events.get(community) ?? 0;
}

/** Apply a details read's control unless a catch-up event arrived since `mark`. */
export function applyDeviceReEnrolRead(
  community: string,
  mark: number,
  control: DeviceReEnrolControl
): void {
  const row = communityState.communities[community];
  if (deviceReEnrolMark(community) !== mark || !row || row.withdrawn) return;
  setCommunityState((draft) => {
    getRecordEntry(draft.communities, community).deviceReEnrol = control;
  });
}
