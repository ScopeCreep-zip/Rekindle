import { reconcile } from "solid-js/store";
import {
  handleLoadAutoModRules,
  handleLoadExpressions,
  handleResolveCommunityImageDataUrls,
} from "../../actions/community/lifecycle";
import { commands } from "../../ipc/commands";
import {
  applyJoinWithdrawal,
  communityMembershipMark,
  communityState,
  readmittedAfter,
  setCommunityMembers,
  setCommunityState,
} from "../../stores/community.store";
import { transformCommunityDetail } from "../../utils/transformers";

// An event can name a community this window does not hold yet (one just
// created or joined elsewhere: walk 13, M45/B61). Writing under its missing
// row throws; dropping the event loses the change. The window re-reads the
// community from the Host instead, as hydration does, and applies the event
// to the row it then holds. Reads for one community coalesce.
const reading = new Map<string, { mark: number; read: Promise<boolean> }>();

/** Read `community` into the store; resolves whether the window holds it. */
export function rereadCommunity(community: string, replace = false): Promise<boolean> {
  const running = reading.get(community);
  if (running && !readmittedAfter(community, running.mark)) return running.read;
  const mark = communityMembershipMark();
  const leftAtStart = communityState.leftPostingReasons[community];
  const read = commands
    .getCommunityDetails()
    .then(async (details) => {
      const leftNow = communityState.leftPostingReasons[community];
      if (leftNow && leftNow !== leftAtStart) return false;
      if (readmittedAfter(community, mark)) return false;
      if (!replace && communityState.communities[community]) return true;
      const detail = details.find((d) => d.id === community);
      // Not one of ours: the event is not this window's to apply.
      if (!detail) return false;
      const row = applyJoinWithdrawal(transformCommunityDetail(detail));
      if (!row) return false;
      setCommunityState("communities", community, reconcile(row));
      const members = await commands.getCommunityMembers(community);
      if (readmittedAfter(community, mark)) return false;
      setCommunityMembers(community, members);
      if (!row.withdrawn) {
        void handleLoadExpressions(community);
        void handleLoadAutoModRules(community);
        void handleResolveCommunityImageDataUrls(community);
      }
      return true;
    })
    .catch(() => {
      console.error("Failed to read community");
      return communityState.communities[community] !== undefined;
    })
    .finally(() => {
      if (reading.get(community)?.read === read) reading.delete(community);
    });
  reading.set(community, { mark, read });
  return read;
}

/**
 * Run `apply` against `community`'s store row: at once when the window holds
 * it, else after re-reading it from the Host (never when the Host does not
 * list it).
 */
export function withCommunity(community: string, apply: () => void): void {
  if (communityState.communities[community]) {
    apply();
    return;
  }
  void rereadCommunity(community).then((held) => {
    if (held) apply();
  });
}
