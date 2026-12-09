import type { Peer } from "./fleet.ts";

/**
 * `peer` joins by `invite`. The join is reviewed (ADR 0019) and confirmed by
 * the invite's 64-hex fingerprint its review prints (cli/community.rs
 * `Join`: "the 64 hex digits the review prints"); no inviter screen shows
 * that fingerprint to compare against, so, as a CLI user does, the peer
 * confirms the fingerprint its own review names.
 */
export async function peerJoinCommunity(peer: Peer, invite: string): Promise<void> {
  const reviewed = await peer.review(["community", "join", "--invite", invite]);
  if (reviewed.ran)
    throw new Error(`${peer.displayName}: the join ran without the fingerprint review it must ask`);
  const fingerprint = /--confirm=([0-9a-f ]{64,79})$/.exec(
    reviewed.refusal?.error?.message ?? ""
  )?.[1];
  if (!fingerprint)
    throw new Error(
      `${peer.displayName}: the join asked for no fingerprint (${JSON.stringify(reviewed.refusal).slice(0, 200)})`
    );
  await peer.cli([`--confirm=${fingerprint}`, "community", "join", "--invite", invite]);
}

/** `peer` creates community `name` (reviewed: confirmed by its name, ADR 0019); its anchor key. */
export async function peerCreateCommunity(peer: Peer, name: string): Promise<string> {
  const made = (await peer.cli([`--confirm=${name}`, "community", "create", name])) as {
    anchor?: string;
  } | null;
  if (!made?.anchor)
    throw new Error(
      `${peer.displayName}: community create answered no anchor (${JSON.stringify(made).slice(0, 200)})`
    );
  return made.anchor;
}

/** A `uses`-use invite link to community `anchor` from `peer`. */
export async function peerInvite(peer: Peer, anchor: string, uses = 1): Promise<string> {
  // Reviewed (ADR 0019): confirmed by the subject its review names.
  const made = (await peerReviewed(peer, [
    "community",
    "invite",
    "create",
    "--community",
    anchor,
    "--max-uses",
    String(uses),
  ])) as { url?: string } | null;
  if (!made?.url)
    throw new Error(
      `${peer.displayName}: invite create answered no url (${JSON.stringify(made).slice(0, 200)})`
    );
  return made.url;
}

/** How many members `peer`'s view of community `anchor` counts. */
/** `peer`'s own pseudonym in community `anchor` (community info's `ourPseudonym`): what the CLI's member commands take. */
export async function peerOwnPseudonym(peer: Peer, anchor: string): Promise<string> {
  const info = (await peer.cli(["community", "info", "--community", anchor])) as {
    ourPseudonym?: string;
    our_pseudonym?: string;
  } | null;
  const key = info?.ourPseudonym ?? info?.our_pseudonym ?? "";
  if (!/^[0-9a-f]{64}$/i.test(key))
    throw new Error(
      `${peer.displayName}: community info served no pseudonym for ${anchor.slice(0, 16)}… (${JSON.stringify(info).slice(0, 200)})`
    );
  return key;
}

export async function peerMemberCount(peer: Peer, anchor: string): Promise<number> {
  const info = (await peer.cli(["community", "info", "--community", anchor])) as {
    member_count?: number;
    memberCount?: number;
  } | null;
  return info?.member_count ?? info?.memberCount ?? 0;
}

/**
 * `args` as `peer`, answering its review when it asks one (D3.4): the CLI
 * names the subject to confirm (`--confirm=<subject>`), as a CLI user reads
 * it from their own review. A command that asks none runs as is.
 */
export async function peerReviewed(peer: Peer, args: string[]): Promise<unknown> {
  // A command that asks no review has run once already: its answer, never a
  // second run (that duplicated posts and invites). Otherwise the flag the
  // CLI itself names; a refusal naming none is that refusal.
  const reviewed = await peer.review(args);
  if (reviewed.ran) return reviewed.value;
  const message = reviewed.refusal?.error?.message ?? "";
  const subject = /--confirm=(.+)$/.exec(message)?.[1]?.trim();
  if (subject) return peer.cli([`--confirm=${subject}`, ...args]);
  if (/pass --yes\b/.test(message)) return peer.cli(["--yes", ...args]);
  throw new Error(
    `${peer.displayName}: ${args.join(" ")} was refused: ${message || JSON.stringify(reviewed.refusal).slice(0, 300)}`
  );
}

/** `peer` creates role `name` with permission bits `permissions` in community `anchor`; its role id. */
export async function peerCreateRole(
  peer: Peer,
  anchor: string,
  name: string,
  permissions: number
): Promise<string> {
  const made = (await peerReviewed(peer, [
    "community",
    "role",
    "create",
    "--community",
    anchor,
    "--name",
    name,
    "--permissions",
    String(permissions),
  ])) as Record<string, unknown> | null;
  const id = (made?.roleId ?? made?.role_id ?? made?.id) as string | undefined;
  if (!id)
    throw new Error(
      `${peer.displayName}: role create answered no id (${JSON.stringify(made).slice(0, 200)})`
    );
  return id;
}

/** The CLI's member commands take the member's 64-hex pseudonym (the
 *  daemon refuses a display name: "invalid member pseudonym"). */
function memberKey(member: string): string {
  if (!/^[0-9a-f]{64}$/i.test(member))
    throw new Error(`--member takes a member's 64-hex pseudonym, not "${member}"`);
  return member;
}

/** `peer` gives member `member` (its 64-hex pseudonym) role `roleId` in community `anchor`. */
export async function peerAssignRole(
  peer: Peer,
  anchor: string,
  member: string,
  roleId: string
): Promise<void> {
  await peerReviewed(peer, [
    "community",
    "role",
    "assign",
    "--community",
    anchor,
    "--member",
    memberKey(member),
    "--role-id",
    roleId,
  ]);
}

/** `peer` bans member `member` (its 64-hex pseudonym) from community `anchor`. */
export async function peerBan(peer: Peer, anchor: string, member: string): Promise<void> {
  await peerReviewed(peer, [
    "community",
    "ban",
    "--community",
    anchor,
    "--member",
    memberKey(member),
  ]);
}

/** `peer` takes role `roleId` back from member `member` in community `anchor`. */
export async function peerUnassignRole(
  peer: Peer,
  anchor: string,
  member: string,
  roleId: string
): Promise<void> {
  await peerReviewed(peer, [
    "community",
    "role",
    "unassign",
    "--community",
    anchor,
    "--member",
    memberKey(member),
    "--role-id",
    roleId,
  ]);
}

/** `peer` sends `text` to group `groupId` as a reply to the message whose client id is `replyTo` (CLI `--reply-to`, plan G-replies). */
export async function peerReplyGroup(
  peer: Peer,
  groupId: string,
  text: string,
  replyTo: string
): Promise<void> {
  await peer.cli(["group", "send", groupId, text, "--reply-to", replyTo]);
}

/** `peer` kicks member `member` (its 64-hex pseudonym) from community `anchor`. */
export async function peerKick(peer: Peer, anchor: string, member: string): Promise<void> {
  await peerReviewed(peer, [
    "community",
    "kick",
    "--community",
    anchor,
    "--member",
    memberKey(member),
  ]);
}

/** `peer` posts `text` in channel `channel` of community `community` (names or keys). */
export async function peerPostChannel(
  peer: Peer,
  community: string,
  channel: string,
  text: string
): Promise<void> {
  await peer.cli(["channel", "send", "-c", community, "-C", channel, "-m", text]);
}

/** `peer`'s id for channel `name` in community `community` (`channel list`): the 32-hex id the voice and channel commands take. */
export async function peerChannelId(peer: Peer, community: string, name: string): Promise<string> {
  const channels = (await peer.cli(["channel", "list", "-c", community])) as
    | { id: string; name: string }[]
    | null;
  const id = (channels ?? []).find((c) => c.name === name)?.id;
  if (!id)
    throw new Error(
      `${peer.displayName}: no channel named ${name} in ${community} (${JSON.stringify((channels ?? []).map((c) => c.name))})`
    );
  return voiceChannelId(id);
}

/** `id` if it is a channel id (32 hex), else a refusal naming what was passed: the voice commands take ids, never names. */
function voiceChannelId(id: string): string {
  if (!/^[0-9a-f]{32}$/i.test(id))
    throw new Error(
      `a voice channel is named by its 32-hex id, not "${id}" (resolve it with peerChannelId)`
    );
  return id;
}

/** `peer` joins voice channel `channelId` (32 hex) of `community` by CLI, and stays joined. */
export async function peerVoiceJoin(
  peer: Peer,
  community: string,
  channelId: string
): Promise<void> {
  await peer.cli([
    "voice",
    "join",
    "--community",
    community,
    "--channel",
    voiceChannelId(channelId),
  ]);
}

/** `peer` leaves the voice channel it is in. */
export async function peerVoiceLeave(peer: Peer): Promise<void> {
  await peer.cli(["voice", "leave"]);
}
