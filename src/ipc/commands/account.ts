import { hostInvoke } from "../invoke";
import type {
  BlockedUser,
  FriendCodeView,
  FriendInviteCreated,
  IdentityShown,
  IdentitySummary,
  IdentityView,
  OutgoingInvite,
  PendingRequest,
  SafetyNumberView,
} from "./dto";
import type { DmMessage } from "./dto_dm";
import type { FactorsView } from "./dto_factors";
import type { HistoryCursor, HistoryPage } from "./dto_history";
import type { FriendInfo } from "./types";

export const accountCommands = {
  // Identity: Host calls (plan E1.1). A blank name is no name: the Host
  // names the identity `User_` and its key's first characters.
  createIdentity: (passphrase: string, displayName?: string) =>
    hostInvoke<IdentityView>("create_identity", {
      passphrase,
      displayName: displayName?.trim() ? displayName.trim() : null,
    }),
  login: (publicKey: string, passphrase: string) =>
    hostInvoke<IdentityView>("login", { publicKey, passphrase }),
  getIdentity: () => hostInvoke<IdentityShown | null>("get_identity"),
  logout: () => hostInvoke<null>("logout"),
  listIdentities: () => hostInvoke<IdentitySummary[]>("list_identities"),
  /** Protected: the Host asks for the identity's passphrase in the review. */
  deleteIdentity: (publicKey: string) => hostInvoke<null>("delete_identity", { publicKey }),

  // What opens an identity besides its passphrase. Enrolling and revoking
  // are Protected: the Host asks for the passphrase in the review.
  /** Unlock by the keyring or the SSH agent; `null` when neither opens it. */
  unlockByFactor: (publicKey: string) =>
    hostInvoke<IdentityView | null>("unlock_by_factor", { publicKey }),
  listFactors: () => hostInvoke<FactorsView>("list_factors"),
  enrolSshKey: (fingerprint: string) => hostInvoke<null>("enrol_ssh_key", { fingerprint }),
  revokeSshKey: (fingerprint: string) => hostInvoke<null>("revoke_ssh_key", { fingerprint }),
  enrolKeyring: () => hostInvoke<null>("enrol_keyring"),
  revokeKeyring: () => hostInvoke<null>("revoke_keyring"),
  /** Drop the secret the keyring still holds, after its revoke committed. */
  forgetKeyring: () => hostInvoke<null>("forget_keyring"),

  // Direct messages and friends: Host calls (plan E2.1). The windows learn
  // their effects from the `Friend`/`ChannelMessage` events.
  /** Resolves with the stored message (`sendState: "sent"`); a failed send
   *  rejects, and its stored row reads `failed` in the history. */
  sendMessage: (to: string, body: string, replyTo: string | null = null) =>
    hostInvoke<DmMessage>("send_message", { to, body, replyTo }),
  /** Sends our failed message again by its client id; the Host re-frames
   *  the stored row, stores no new one, and publishes its new state. */
  outboxRetry: (clientId: string) => hostInvoke<null>("outbox_retry", { clientId }),
  outboxDiscard: (clientId: string) => hostInvoke<null>("outbox_discard", { clientId }),
  sendTyping: (peerId: string, typing: boolean) =>
    hostInvoke<null>("send_typing", { peerId, typing }),
  getMessageHistory: (peerId: string, limit: number, before?: HistoryCursor) =>
    hostInvoke<HistoryPage<DmMessage>>("get_message_history", {
      peerId,
      limit,
      before: before ?? null,
    }),

  addFriendFromCode: (code: string, message: string) =>
    hostInvoke<null>("add_friend_from_code", { code, message }),
  getFriendCode: () => hostInvoke<FriendCodeView>("get_friend_code"),
  /** Reviewed by the Host (Consequential): codes already shared stop
   *  working; resolves with the new code. */
  rotateFriendToken: () => hostInvoke<FriendCodeView>("rotate_friend_token"),
  removeFriend: (publicKey: string) => hostInvoke<null>("remove_friend", { publicKey }),
  acceptRequest: (publicKey: string) => hostInvoke<null>("accept_request", { publicKey }),
  rejectRequest: (publicKey: string) => hostInvoke<null>("reject_request", { publicKey }),
  getFriends: () => hostInvoke<FriendInfo[]>("get_friends"),
  getPendingRequests: () => hostInvoke<PendingRequest[]>("get_pending_requests"),
  createFriendGroup: (name: string) =>
    hostInvoke<{ groupId: number }>("create_friend_group", { name }),
  renameFriendGroup: (groupId: number, name: string) =>
    hostInvoke<null>("rename_friend_group", { groupId, name }),
  deleteFriendGroup: (groupId: number) => hostInvoke<null>("delete_friend_group", { groupId }),

  /** Set (or clear, with null) the local alias shown for one friend.
   *  Distinct from `setNickname`, which changes the user's own display
   *  name — this is the per-friend alias the buddy list renders. */
  setFriendNickname: (publicKey: string, nickname: string | null) =>
    hostInvoke<null>("set_friend_nickname", { publicKey, nickname }),
  moveFriendToGroup: (publicKey: string, groupId: number | null) =>
    hostInvoke<null>("move_friend_to_group", { publicKey, groupId }),
  generateInvite: () => hostInvoke<FriendInviteCreated>("generate_invite"),
  /** Reviewed with the inviter's key fingerprint before it runs. */
  addFriendFromInvite: (inviteString: string) =>
    hostInvoke<null>("add_friend_from_invite", { inviteString }),
  cancelInvite: (inviteId: string) => hostInvoke<null>("cancel_invite", { inviteId }),
  getOutgoingInvites: () => hostInvoke<OutgoingInvite[]>("get_outgoing_invites"),
  blockUser: (publicKey: string) => hostInvoke<null>("block_user", { publicKey }),
  unblockUser: (publicKey: string) => hostInvoke<null>("unblock_user", { publicKey }),
  getBlockedUsers: () => hostInvoke<BlockedUser[]>("get_blocked_users"),
  cancelRequest: (publicKey: string) => hostInvoke<null>("cancel_request", { publicKey }),
  retryHandshake: (publicKey: string) => hostInvoke<null>("retry_handshake", { publicKey }),
  /** TrustChanging: the review shows whose session it is; the friend
   *  compares safety numbers before accepting. */
  resetSignalSession: (peerPublicKey: string) =>
    hostInvoke<null>("reset_signal_session", { peerPublicKey }),

  // Safety numbers and verification (plan E2.3).
  getSafetyNumber: (publicKey: string) =>
    hostInvoke<SafetyNumberView>("get_safety_number", { publicKey }),
  /** TrustChanging: the review states the safety number the user compared. */
  markIdentityVerified: (publicKey: string) =>
    hostInvoke<null>("mark_identity_verified", { publicKey }),
  /** TrustChanging: the review states the safety number. */
  clearIdentityVerification: (publicKey: string) =>
    hostInvoke<null>("clear_identity_verification", { publicKey }),
};
