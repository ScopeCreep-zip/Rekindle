// Defect 160: the Host keeps a withdrawn join as session state and hands it
// to a window live or in its standing snapshot. A community window that
// never read the community's row (the Host dropped it before the window's
// list read, or the withdrawal came before the window subscribed) still
// shows the community it was opened for, with one banner in the Host's
// words; the buddy list says the notice once, for the live event only.

import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { test } from "node:test";

const src = new URL("../../src/", import.meta.url);

// Load the reducers, the stores and the window's hydration directly. Stub
// only the Tauri IPC and the unrelated loaders, so no webview is required.
const stubs = {
  "actions/community/events_threads": "export function handleLoadChannelThreads() {}",
  "actions/community/invites": "export function handleListCommunityInvites() {}",
  "actions/community/lifecycle": `
    export function handleLoadAutoModRules() {}
    export function handleLoadExpressions() {}
    export function handleResolveCommunityImageDataUrls() {}
  `,
  "actions/community.actions": `
    export function handleLoadAutoModRules() {}
    export function handleResolveCommunityImageDataUrls() {}
  `,
  "ipc/avatar": "export async function fetchAvatarUrl() { return null; }",
  "ipc/commands": `
    let details = [];
    export const commands = {
      getIdentity: async () => null,
      getFriends: async () => [],
      getCommunityDetails: async () => details,
      getCommunityMembers: async () => [],
      listExpressions: async () => [],
    };
    export function setDetails(value) { details = value; }
  `,
  "stores/toast.store": `
    export const toasts = [];
    export function addToast(message, type) { toasts.push({ message, type }); }
  `,
  "handlers/community/community_reread": "export function withCommunity(_id, apply) { apply(); }",
  "handlers/community/members_refresh": `
    export function refreshCommunityMembers() {}
    export function refreshForUnlistedMember() {}
  `,
};
const stubbed = new Map(
  Object.entries(stubs).map(([path, code]) => [new URL(path, src).href, code])
);

const resolver = registerHooks({
  resolve(specifier, context, next) {
    if (!specifier.startsWith(".") || !context.parentURL?.startsWith(src.href)) {
      return next(specifier, context);
    }
    const target = new URL(specifier, context.parentURL);
    const stub = stubbed.get(target.href.replace(/\.ts$/, ""));
    if (stub !== undefined) {
      return { url: `data:text/javascript,${encodeURIComponent(stub)}`, shortCircuit: true };
    }
    if (target.pathname.endsWith(".ts")) return next(target.href, context);
    return next(`${target.href}.ts`, context);
  },
});

const { reduceSubscriptionMembership } = await import(
  new URL("handlers/community/dispatcher_members.ts", src).href
);
const { communityState, setCommunityState } = await import(
  new URL("stores/community.store.ts", src).href
);
// The window's view of a requested, withdrawn community. Loaded apart, so
// the buddy list's case still runs (and is judged) where it does not exist.
const requestedWithdrawal = await import(new URL("stores/community_withdrawal.ts", src).href).catch(
  (error) => error
);
function showRequestedWithdrawal(community) {
  if (requestedWithdrawal instanceof Error) throw requestedWithdrawal;
  return requestedWithdrawal.showRequestedWithdrawal(community);
}
const { hydrateState } = await import(new URL("stores/hydrate.ts", src).href);
const { setDetails } = await import(
  `data:text/javascript,${encodeURIComponent(stubs["ipc/commands"])}`
);
const { toasts } = await import(
  `data:text/javascript,${encodeURIComponent(stubs["stores/toast.store"])}`
);
const { postingDisabledReason } = await import(
  new URL("windows/community_window/postingDisabledReason.ts", src).href
);
resolver.deregister();

const reasonText = "This invite has already been used. Ask for a new invite.";
const refusal = "Posting is disabled because the join was refused.";

function withdrawal(community) {
  return {
    membership: {
      joinWithdrawn: {
        community,
        name: "Lan Night",
        reason: "INVITE_USED_UP",
        reasonText,
        op: "11".repeat(32),
        postingDisabledReason: refusal,
      },
    },
  };
}

/** A community as the Host held it at the withdrawal: one channel, two members. */
function heldView(community, channel) {
  return {
    view: {
      id: community,
      name: "Lan Night",
      description: null,
      channels: [{ id: channel, name: "general", channelType: "text", notificationLevel: "all" }],
      categories: [],
      roles: [],
      myRoleIds: [],
      myPermissions: "0",
      myChannelPermissions: {},
      myPseudonymKey: "a".repeat(64),
      mekGeneration: 1,
      onboardingComplete: true,
      weAreCreator: false,
      deviceStatus: "enrolled",
      deviceReEnrol: null,
      myDisplayName: "Ari",
      denied: {},
    },
    members: [
      { pseudonymKey: "a".repeat(64), displayName: "Ari", fingerprint: "aaaa aaaa", roleIds: [] },
      { pseudonymKey: "b".repeat(64), displayName: "Bea", fingerprint: "bbbb bbbb", roleIds: [] },
    ],
  };
}

function reset() {
  setCommunityState("communities", {});
  for (const id of Object.keys(communityState.communities)) {
    setCommunityState("communities", id, undefined);
  }
  for (const id of Object.keys(communityState.withdrawals ?? {})) {
    setCommunityState("withdrawals", id, undefined);
  }
  toasts.length = 0;
  setDetails([]);
}

/** What the window shows for `community`: its rail rows naming it, and the
 *  banners (`state.ts` `joinWithdrawn`, one `removal-banner` in
 *  CommunityWindow.tsx) with their text. */
function shown(community) {
  const row = communityState.communities[community];
  const rows = Object.values(communityState.communities).filter((c) => c.id === community);
  const banners = row?.withdrawn?.reasonText ? [row.withdrawn.reasonText] : [];
  return { row, rows: rows.length, banners };
}

test("a withdrawal into an empty window, then hydration with an empty list, shows one banner in the Host's words", async () => {
  reset();
  const community = "VLD0:anchor-removed-before-the-list-read";
  // The window opened for `community`; the Host had already dropped it, so
  // its list read finds nothing. The withdrawal reaches the empty store.
  reduceSubscriptionMembership(withdrawal(community), false, true);
  assert.ok(showRequestedWithdrawal(community), "the requested community is shown");
  await hydrateState();
  const view = shown(community);
  assert.equal(view.rows, 1, "the community stays in the window's rail");
  assert.equal(view.row.name, "Lan Night", "under the Host's name");
  assert.deepEqual(view.banners, [reasonText], "one banner, in the Host's words");
  assert.equal(postingDisabledReason(view.row, undefined, undefined), refusal);
  assert.equal(toasts.length, 0, "a community window says no notice");
});

test("a withdrawal before subscription reaches the window as standing; the buddy list toasts once, live only", () => {
  reset();
  const community = "VLD0:anchor-withdrawn-before-subscribing";
  // The buddy list: it held the row; its standing snapshot restates the
  // withdrawal (drops the row, says nothing), then the live event says it once.
  setCommunityState("communities", "VLD0:other", { id: "VLD0:other", name: "Other" });
  setCommunityState("communities", community, { id: community, name: "Lan Night" });
  reduceSubscriptionMembership(withdrawal(community), true, true);
  assert.equal(communityState.communities[community], undefined, "the buddy list drops it");
  assert.equal(toasts.length, 0, "no notice for a standing restatement");
  reduceSubscriptionMembership(withdrawal(community), true, false);
  assert.deepEqual(
    toasts.map((t) => t.message),
    [reasonText],
    "exactly one notice, for the live event"
  );
  reduceSubscriptionMembership(withdrawal(community), true, true);
  assert.equal(toasts.length, 1, "a later restatement says nothing again");

  // A community window opened for it subscribed after the withdrawal: its
  // standing snapshot restates it, and the window shows it in place.
  setCommunityState("communities", community, undefined);
  reduceSubscriptionMembership(withdrawal(community), false, true);
  assert.ok(showRequestedWithdrawal(community));
  assert.deepEqual(shown(community).banners, [reasonText]);
  assert.equal(toasts.length, 1, "the window says no notice");
});

test("a withdrawal carrying the Host's held view lays the community out as it was, composer closed", async () => {
  reset();
  const community = "VLD0:anchor-held-before-the-list-read";
  const channel = "c0".repeat(16);
  const event = withdrawal(community);
  event.membership.joinWithdrawn.held = heldView(community, channel);
  // The refusal landed before this window read its community list: the
  // withdrawal reaches the empty store, then the list read finds nothing.
  reduceSubscriptionMembership(event, false, true);
  assert.ok(showRequestedWithdrawal(community));
  await hydrateState();
  const row = communityState.communities[community];
  assert.deepEqual(
    row.channels.map((c) => c.id),
    [channel],
    "its channels as the Host held them"
  );
  assert.equal(row.members.length, 2, "its members as the Host held them");
  assert.equal(row.membersState, "known");
  assert.deepEqual(shown(community).banners, [reasonText], "one banner, in the Host's words");
  assert.equal(
    postingDisabledReason(row, row.channels[0], undefined),
    refusal,
    "the composer is closed by the withdrawal"
  );
});

test("the late order: a row read with no members takes the held channels and members when the withdrawal lands", async () => {
  reset();
  const community = "VLD0:anchor-read-before-the-refusal";
  const channel = "c0".repeat(16);
  const held = heldView(community, channel);
  // The window read the community's row before the refusal; its members
  // were not listed yet.
  setDetails([{ ...held.view, channels: [] }]);
  await hydrateState();
  setDetails([]);
  assert.equal(communityState.communities[community].members.length, 0);
  const event = withdrawal(community);
  event.membership.joinWithdrawn.held = held;
  reduceSubscriptionMembership(event, false, false);
  const row = communityState.communities[community];
  assert.equal(row.members.length, 2, "the members as the Host held them, not 0");
  assert.deepEqual(
    row.channels.map((c) => c.id),
    [channel],
    "the channels as the Host held them"
  );
  assert.equal(
    postingDisabledReason(row, row.channels[0], undefined),
    refusal,
    "the composer is closed by the withdrawal"
  );
});
