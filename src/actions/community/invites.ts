import { commands } from "../../ipc/commands";
import type { InviteCreated, InviteDto } from "../../ipc/commands/dto";
import { communityState, setCommunityState } from "../../stores/community.store";
import { getRecordEntry, setRecordEntry } from "../../stores/record-entry";
import { addToast } from "../../stores/toast.store";

export async function handleCreateCommunityInvite(
  communityId: string,
  maxUses: number,
  expiresInSeconds?: number
): Promise<InviteCreated | null> {
  try {
    const result = await commands.createCommunityInvite(communityId, maxUses, expiresInSeconds);
    // The Host's list is the one source of each invite's fields, its
    // fingerprint among them (plan E7.15): never built here.
    await handleListCommunityInvites(communityId);
    return result;
  } catch (err) {
    console.error("[Community] Failed to create invite:", err);
    addToast("Failed to create invite", "error");
    return null;
  }
}

export async function handleRevokeCommunityInvite(
  communityId: string,
  inviteId: string
): Promise<boolean> {
  try {
    await commands.revokeCommunityInvite(communityId, inviteId);
    // Optimistic store removal
    setCommunityState((draft) => {
      const prev = getRecordEntry(draft.communityInvites, communityId);
      setRecordEntry(
        draft.communityInvites,
        communityId,
        (prev ?? []).filter((inv) => inv.inviteId !== inviteId)
      );
    });
    return true;
  } catch (err) {
    console.error("[Community] Failed to revoke invite:", err);
    addToast("Failed to revoke invite", "error");
    return false;
  }
}

const inviteReads = new Map<string, symbol>();

export async function handleListCommunityInvites(
  communityId: string,
  refresh = false
): Promise<InviteDto[]> {
  if (
    refresh &&
    !inviteReads.has(communityId) &&
    communityState.communityInvites[communityId] === undefined
  ) {
    return [];
  }
  const read = Symbol();
  inviteReads.set(communityId, read);
  try {
    const invites = await commands.listCommunityInvites(communityId);
    if (inviteReads.get(communityId) === read) {
      setCommunityState((draft) => {
        setRecordEntry(draft.communityInvites, communityId, invites);
      });
    }
    return invites;
  } catch (err) {
    console.error("[Community] Failed to list invites:", err);
    if (!refresh) addToast("Failed to load invites", "error");
    return [];
  } finally {
    if (inviteReads.get(communityId) === read) inviteReads.delete(communityId);
  }
}
