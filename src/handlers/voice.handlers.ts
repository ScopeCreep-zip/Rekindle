// Buddy-list voice presence subscription.
//
// `initVoiceEventListener` moved to `src/actions/voice.actions.ts`: it is
// session-scoped, not app-start wiring — `handleJoinVoice` starts it and
// `handleLeaveVoice` tears it down, and it owns the unlisten handle they
// both touch. Splitting the handle from its two callers was the only
// thing standing in the way of an acyclic tier order.

import { subscribeVoiceEvents, type UnlistenFn } from "../ipc/channels";
import { friendsState, setFriendsState } from "../stores/friends.store";
import { getRecordEntry } from "../stores/record-entry";

export function subscribeBuddyListVoiceEvents(): Promise<UnlistenFn> {
  return subscribeVoiceEvents((event) => {
    if ("joined" in event) {
      const { pseudonym } = event.joined;
      if (friendsState.friends[pseudonym]) {
        setFriendsState((draft) => {
          getRecordEntry(draft.friends, pseudonym).voiceChannel = "active";
        });
      }
    } else if ("left" in event) {
      const { pseudonym } = event.left;
      if (friendsState.friends[pseudonym]) {
        setFriendsState((draft) => {
          getRecordEntry(draft.friends, pseudonym).voiceChannel = null;
        });
      }
    }
  });
}
