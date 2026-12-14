// A join the inviter refused after it returned (plan JW, defect 160), as
// this window holds it. The Host keeps the withdrawal as session state and
// hands it to every window, live or in its standing snapshot, so a window
// that read its community list after the Host dropped the community, or
// subscribed after the event, still shows the community it was opened for,
// withdrawn, in the Host's words. Nothing here decides policy: the row's
// `withdrawn` field, set from the Host's event, closes the composer and
// disables Leave exactly as it does for a row the window already held.

import { batch } from "solid-js";
import { transformCommunityDetail, transformMember } from "../utils/transformers";
import {
  type Community,
  communityState,
  setCommunityState,
  type Withdrawal,
} from "./community.store";

/** The row's `withdrawn` fields of `w`, as the Host said them. */
function withdrawnFields(w: Withdrawal): NonNullable<Community["withdrawn"]> {
  return { reasonText: w.reasonText, op: w.op, postingDisabledReason: w.postingDisabledReason };
}

/**
 * The Host withdrew `community`'s join: keep it apart from the rows, and
 * mark a row this window holds. The row keeps its history; its key wait,
 * catch-up and re-enrol control end with the withdrawal. Whether or not the
 * window had read the row, its channels and members are the Host's held
 * view's (one rule for both orders): the Host's view at the withdrawal is
 * the truth for a withdrawn community.
 */
export function applyWithdrawal(community: string, w: Withdrawal): void {
  batch(() => {
    setCommunityState("withdrawals", community, w);
    if (communityState.communities[community]) {
      setCommunityState("communities", community, {
        ...(w.held ? heldLayout(w.held) : {}),
        withdrawn: withdrawnFields(w),
        catchUp: null,
        deviceReEnrol: null,
        keyStatus: null,
      });
    }
  });
}

/** A held view's channel list and members, as a held row lays them out. */
function heldLayout(
  held: NonNullable<Withdrawal["held"]>
): Pick<Community, "channels" | "categories" | "members" | "membersState"> {
  const row = transformCommunityDetail(held.view);
  return {
    channels: row.channels,
    categories: row.categories,
    members: held.members.map(transformMember),
    membersState: "known",
  };
}

/**
 * The row of a withdrawn community this window never read: the community
 * as the Host held it at the withdrawal (its view and member list, built
 * as a held row is built), marked withdrawn. Without a held view, the
 * Host's name and words only, with nothing listed under it.
 */
function withdrawnRow(id: string, w: Withdrawal): Community {
  if (w.held) {
    return {
      ...transformCommunityDetail(w.held.view),
      ...heldLayout(w.held),
      withdrawn: withdrawnFields(w),
      catchUp: null,
      deviceReEnrol: null,
      keyStatus: null,
    };
  }
  return {
    id,
    name: w.name,
    description: null,
    iconHash: null,
    bannerHash: null,
    iconDataUrl: null,
    bannerDataUrl: null,
    channels: [],
    categories: [],
    members: [],
    membersState: "known",
    roles: [],
    myRoleIds: [],
    myPseudonymKey: null,
    myPermissions: "0",
    myChannelPermissions: {},
    mekGeneration: 0,
    events: [],
    anchor: null,
    onboardingComplete: true,
    weAreCreator: false,
    deviceStatus: "enrolled",
    deviceReEnrol: null,
    myDisplayName: "",
    myCardName: null,
    myCustomStatus: null,
    expressions: [],
    automodRules: [],
    myBio: null,
    myPronouns: null,
    myThemeColor: null,
    myBadges: [],
    myAvatarRef: null,
    myBannerRef: null,
    removed: null,
    keyStatus: null,
    catchUp: null,
    denied: {},
    withdrawn: withdrawnFields(w),
  };
}

/**
 * The community this window was opened for (`requested`), if the Host
 * withdrew its join: its row, held or built from the withdrawal. Returns
 * whether there is one to show.
 */
export function showRequestedWithdrawal(requested: string | null): boolean {
  if (!requested) return false;
  const w = communityState.withdrawals[requested];
  if (!w) return false;
  if (!communityState.communities[requested]) {
    setCommunityState("communities", requested, withdrawnRow(requested, w));
  }
  return true;
}
