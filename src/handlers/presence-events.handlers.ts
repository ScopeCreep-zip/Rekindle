import { subscribePresenceEvents, type UnlistenFn } from "../ipc/channels";
import type { PresenceEvent, PresenceSnapshot } from "../ipc/channels/presence_events";
import { gameName } from "../ipc/channels/presence_events";
import type { UserStatus } from "../stores/auth.store";
import { authState, setAuthState } from "../stores/auth.store";
import { communityState, setCommunityState } from "../stores/community.store";
import { friendsState, setFriendsState } from "../stores/friends.store";
import { getRecordEntry } from "../stores/record-entry";
import { transformGameInfo } from "../utils/transformers";
import { refreshCommunityMembers, refreshForUnlistedMember } from "./community/members_refresh";

/**
 * Who the event is about, and what was observed about them.
 *
 * The four old event kinds (friendOnline / friendOffline / statusChanged
 * / gameChanged) collapsed into three subjects plus one snapshot, so
 * every handler below asks the same two questions instead of switching
 * on a kind and then re-deriving the key from a differently-named field.
 */
function subject(event: PresenceEvent): {
  key: string;
  snapshot: PresenceSnapshot;
  isSelf: boolean;
} | null {
  // Our profile (name, avatar) is not a presence observation.
  if ("selfProfileChanged" in event) return null;
  if ("friendChanged" in event) {
    return {
      key: event.friendChanged.peerKey,
      snapshot: event.friendChanged.snapshot,
      isSelf: false,
    };
  }
  if ("selfChanged" in event) {
    return {
      key: event.selfChanged.publicKey,
      snapshot: event.selfChanged.snapshot,
      isSelf: true,
    };
  }
  return {
    key: event.communityMemberChanged.pseudonym,
    snapshot: event.communityMemberChanged.snapshot,
    isSelf: false,
  };
}

/**
 * Apply the observed fields of a snapshot to one friend row.
 *
 * Only what was observed: `status: null` means the emitter never looked
 * at the status, so leaving it alone is what stops a game update from
 * knocking a friend offline (and a status update from clearing a game).
 */
function applyToFriend(publicKey: string, snapshot: PresenceSnapshot): void {
  if (!friendsState.friends[publicKey]) return;

  if (snapshot.status !== null) {
    setFriendsState((draft) => {
      getRecordEntry(draft.friends, publicKey).status = snapshot.status as UserStatus;
    });
    if (snapshot.status === "offline") {
      setFriendsState((draft) => {
        getRecordEntry(draft.friends, publicKey).lastSeenAt = Date.now();
      });
    }
  }
  if (snapshot.statusMessage !== null) {
    setFriendsState((draft) => {
      getRecordEntry(draft.friends, publicKey).statusMessage = snapshot.statusMessage;
    });
  }
  if (snapshot.game !== null) {
    const name = gameName(snapshot);
    if (name === null) {
      setFriendsState((draft) => {
        getRecordEntry(draft.friends, publicKey).gameInfo = null;
      });
    } else {
      const playing = snapshot.game === "idle" ? null : snapshot.game.playing;
      setFriendsState((draft) => {
        getRecordEntry(draft.friends, publicKey).gameInfo = transformGameInfo({
          gameName: name,
          gameId: playing?.gameId ?? null,
          elapsedSeconds: playing?.elapsedSeconds ?? null,
          serverAddress: playing?.serverAddress ?? null,
          iconKey: playing?.iconKey ?? null,
          joinable: playing?.joinable ?? false,
          joinableReason: playing?.joinableReason ?? null,
        });
      });
    }
  }
}

/** Apply our own observed presence to the auth store. */
function applyToSelf(snapshot: PresenceSnapshot): void {
  if (snapshot.status !== null) {
    setAuthState((draft) => {
      draft.status = snapshot.status as UserStatus;
    });
  }
  if (snapshot.statusMessage !== null) {
    setAuthState((draft) => {
      draft.statusMessage = snapshot.statusMessage || null;
    });
  }
  if (snapshot.game !== null) {
    const playing = snapshot.game === "idle" ? null : snapshot.game.playing;
    setAuthState((draft) => {
      draft.gameInfo =
        playing === null
          ? null
          : {
              gameId: playing.gameId ?? 0,
              gameName: playing.gameName,
              elapsedSeconds: playing.elapsedSeconds ?? 0,
              serverAddress: playing.serverAddress,
              iconKey: playing.iconKey,
            };
    });
  }
}

export function subscribeBuddyListPresenceEvents(): Promise<UnlistenFn> {
  return subscribePresenceEvents((event) => {
    const observed = subject(event);
    if (observed === null) return;
    const { key, snapshot, isSelf } = observed;

    // Our own presence, as the Host publishes it (a pick, auto-away, the
    // tray, the detected game).
    if (isSelf || key === authState.publicKey) {
      applyToSelf(snapshot);
    }
    if (!isSelf) applyToFriend(key, snapshot);
  });
}

function applyCommunityPresence(
  communityId: string,
  memberIdx: number,
  snapshot: PresenceSnapshot
): void {
  const { status } = snapshot;
  if (status !== null) {
    setCommunityState((draft) => {
      getRecordEntry(draft.communities, communityId).members[memberIdx].status = status;
    });
    refreshCommunityMembers(communityId);
  }
  if (snapshot.game === null) return;
  const name = gameName(snapshot);
  const playing = snapshot.game === "idle" ? null : snapshot.game.playing;
  setCommunityState((draft) => {
    getRecordEntry(draft.communities, communityId).members[memberIdx].gameInfo =
      name === null
        ? null
        : {
            gameName: name,
            gameId: playing?.gameId ?? null,
            startedAt: playing?.elapsedSeconds ?? null,
            serverAddress: playing?.serverAddress ?? null,
            iconKey: playing?.iconKey ?? null,
            joinable: playing?.joinable ?? false,
            joinableReason: playing?.joinableReason ?? null,
          };
  });
}

export function subscribeCommunityPresenceEvents(): Promise<UnlistenFn> {
  return subscribePresenceEvents((event) => {
    const observed = subject(event);
    if (observed === null) return;
    const { key, snapshot, isSelf } = observed;
    if (snapshot.status === null && snapshot.game === null) return;

    if (isSelf) {
      if (snapshot.status !== null) {
        for (const communityId of Object.keys(communityState.communities))
          refreshCommunityMembers(communityId);
      }
      return;
    }

    const memberEvent = "communityMemberChanged" in event ? event.communityMemberChanged : null;
    const communityIds = memberEvent
      ? [memberEvent.community]
      : Object.keys(communityState.communities);

    for (const communityId of communityIds) {
      const community = communityState.communities[communityId];
      if (!community) continue;
      const memberIdx = community.members.findIndex((member) => member.pseudonymKey === key);
      if (memberIdx < 0) {
        if (memberEvent) refreshForUnlistedMember(communityId, key);
        continue;
      }
      applyCommunityPresence(communityId, memberIdx, snapshot);
    }
  });
}

export function subscribeProfilePresenceEvents(publicKey: string): Promise<UnlistenFn> {
  return subscribePresenceEvents((event) => {
    const observed = subject(event);
    if (observed === null) return;
    const { key, snapshot, isSelf } = observed;
    if (isSelf || key !== publicKey) return;
    applyToFriend(publicKey, snapshot);
  });
}
