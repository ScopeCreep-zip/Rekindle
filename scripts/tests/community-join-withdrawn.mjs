import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { test } from "node:test";

const members = new URL("../../src/handlers/community/dispatcher_members.ts", import.meta.url);
const governance = new URL("./dispatcher_governance.ts", members);
const communityStore = new URL("../../stores/community.store.ts", members);
const deviceStore = new URL("../../stores/device_reenrol.store.ts", members);

// Load the reducers and Solid stores directly. Stub unrelated window effects
// so no Tauri webview is required.
const stubs = {
  "../../actions/community/events_threads": "export function handleLoadChannelThreads() {}",
  "../../actions/community/invites": "export function handleListCommunityInvites() {}",
  "../../actions/community/lifecycle": `
    export function handleLoadAutoModRules() {}
    export function handleLoadExpressions() {}
    export function handleResolveCommunityImageDataUrls() {}
  `,
  "../../ipc/commands": "export const commands = {};",
  "../../stores/toast.store": "export function addToast() {}",
  "../../utils/transformers": `
    export function transformChannel() {}
    export function transformMember() {}
  `,
  "./community_reread": "export function withCommunity(_id, apply) { apply(); }",
  "./members_refresh": `
    export function refreshCommunityMembers() {}
    export function refreshForUnlistedMember() {}
  `,
};

const resolver = registerHooks({
  resolve(specifier, context, next) {
    if (context.parentURL === members.href || context.parentURL === governance.href) {
      if (Object.hasOwn(stubs, specifier)) {
        return {
          url: `data:text/javascript,${encodeURIComponent(stubs[specifier])}`,
          shortCircuit: true,
        };
      }
    }
    if (
      (context.parentURL === members.href ||
        context.parentURL === governance.href ||
        context.parentURL === deviceStore.href) &&
      specifier.startsWith(".")
    ) {
      return next(new URL(`${specifier}.ts`, context.parentURL).href, context);
    }
    return next(specifier, context);
  },
});

const { reduceSubscriptionMembership } = await import(members.href);
const { communityState, setCommunityState } = await import(communityStore.href);
resolver.deregister();

test("the Host withdrawal ends the open window's key wait even if another key status arrives", () => {
  const community = "community-anchor";
  const status = { state: "pending", have: null, need: 1, sinceMs: 1000 };
  const keyEvent = { governance: { keyStatus: { community, status } } };
  const reasonText =
    "The inviter refused this join. This invite has already been used. Ask for a new invite.";

  setCommunityState("communities", community, { id: community });
  reduceSubscriptionMembership(keyEvent);
  assert.deepEqual(communityState.communities[community].keyStatus, status);

  reduceSubscriptionMembership({
    membership: { joinWithdrawn: { community, reason: "INVITE_USED_UP", reasonText } },
  });
  assert.deepEqual(communityState.communities[community].withdrawn, { reasonText });
  assert.equal(communityState.communities[community].keyStatus, null);

  reduceSubscriptionMembership(keyEvent);
  assert.equal(communityState.communities[community].keyStatus, null);
});
