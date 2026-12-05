import { reconcile } from "solid-js";
import {
  handleLoadAutoModRules,
  handleResolveCommunityImageDataUrls,
} from "../actions/community.actions";
import { fetchAvatarUrl } from "../ipc/avatar";
import { commands } from "../ipc/commands";
import { errorMessage } from "../utils/error";
import {
  foldFriendSnapshot,
  transformCommunityMap,
  transformExpression,
  transformMember,
} from "../utils/transformers";
import type { UserStatus } from "./auth.store";
import { setAuthState } from "./auth.store";
import {
  communityState,
  markMembersFailed,
  setCommunityMembers,
  setCommunityState,
} from "./community.store";
import { deviceReEnrolMark, deviceReEnrolMarks } from "./device_reenrol.store";
import { friendsState, setFriendsState } from "./friends.store";
import { getRecordEntry, setRecordEntry } from "./record-entry";

/**
 * Hydrate frontend stores from the Rust backend.
 *
 * Lives in `stores/`, not `ipc/`. It reads through the IPC wrappers and
 * writes store state — which is the stores tier's job description, not
 * the Tauri boundary's. Sitting under `src/ipc/` made it four
 * `ipc-is-leaf` violations on its own, since a leaf may not reach up
 * into stores or handlers.
 *
 * Each Tauri webview has its own isolated JavaScript context,
 * so SolidJS stores are empty when a new window opens.
 * This function loads identity + friends + communities from the backend.
 */
/** Whether this is a community window (`setWindowKind`). */
function inCommunityWindow(): boolean {
  return document.documentElement.dataset.window === "community";
}

export async function hydrateState(): Promise<void> {
  try {
    const identity = await commands.getIdentity();
    if (identity) {
      const avatarUrl = await fetchAvatarUrl(identity.publicKey);
      // Our status from the Host's own presence, the one source every
      // window reads (an auto-away or a pick made before this window
      // opened, or before a stream resync, is never reset to Online).
      const presence = await commands.getOwnPresence();
      setAuthState((draft) => {
        Object.assign(draft, {
          isLoggedIn: true,
          publicKey: identity.publicKey,
          fingerprint: identity.fingerprint,
          displayName: identity.displayName,
          avatarUrl,
          status: presence.status as UserStatus,
          statusMessage: presence.statusMessage || null,
        });
      });
    }
  } catch (e) {
    console.error("Failed to hydrate identity:", e);
  }

  try {
    const friends = await commands.getFriends();
    setFriendsState((draft) => {
      reconcile(foldFriendSnapshot(friends, friendsState.friends))(draft.friends);
    });
  } catch (e) {
    console.error("Failed to hydrate friends:", e);
  }

  try {
    const marks = deviceReEnrolMarks();
    const details = await commands.getCommunityDetails();
    const snapshot = transformCommunityMap(details);
    for (const [id, row] of Object.entries(snapshot)) {
      const current = communityState.communities[id];
      // A withdrawn join the Host kept (plan JW): only a community window
      // shows it, with its banner; every other window lists none.
      if (communityState.leftPostingReasons[id] || (row.withdrawn && !inCommunityWindow())) {
        delete snapshot[id];
      } else if (current && deviceReEnrolMark(id) !== (marks.get(id) ?? 0)) {
        row.catchUp = current.catchUp;
        row.deviceReEnrol = current.deviceReEnrol;
      }
    }
    // A dedicated window retains a withdrawn row and its notice through resync.
    for (const [id, current] of Object.entries(communityState.communities)) {
      if (current.withdrawn) setRecordEntry(snapshot, id, current);
    }
    setCommunityState((draft) => {
      draft.communities = snapshot;
    });
    // Our ops not yet landed, from the Host (ADR 0013: a new window gets no
    // replay, so one opened after an op's `Pending` reads it here).
    setCommunityState((draft) => {
      reconcile(Object.fromEntries(details.map((c) => [c.id, c.opPublications ?? {}])))(
        draft.opPublications
      );
    });
    // Hydrate members for each community (fire-and-forget, parallel)
    for (const c of details) {
      commands
        .getCommunityMembers(c.id)
        .then((members) => {
          setCommunityMembers(c.id, members.map(transformMember));
        })
        .catch((e) => {
          console.error(`Failed to hydrate members for ${c.id}:`, e);
          markMembersFailed(c.id, errorMessage(e));
        });
      commands
        .listExpressions(c.id)
        .then((expressions) => {
          setCommunityState((draft) => {
            getRecordEntry(draft.communities, c.id).expressions =
              expressions.map(transformExpression);
          });
        })
        .catch((e) => {
          console.error(`Failed to hydrate expressions for ${c.id}:`, e);
        });
      void handleLoadAutoModRules(c.id);
      void handleResolveCommunityImageDataUrls(c.id);
    }
  } catch (e) {
    console.error("Failed to hydrate communities:", e);
  }
}
