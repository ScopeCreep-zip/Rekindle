import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { after, before, test } from "node:test";
import { createServer } from "vite";

const id = "withdrawn-community";
const reasonText = "This invite has already been used. Ask for a new invite.";
const membersReason = "Members are unavailable because the join was refused.";
const messagesReason = "Messages are unavailable because the join was refused.";
const channel = "general";
const stubRoot = "https://community-hydrate.test/";
const stubs = {
  "../actions/community.actions": `
    export function handleLoadAutoModRules() {}
    export function handleResolveCommunityImageDataUrls() {}
  `,
  "../ipc/avatar": "export async function fetchAvatarUrl() { return null; }",
  "./channels": "export function handleLoadUnreadCounts() {}",
  toasts: `
    export const toasts = [];
    export function addToast(message, type) { toasts.push({ message, type }); }
  `,
  commands: `
    let failure;
    let snapshot;
    let history;
    export function nextHistory(value) { history = value; }
    export function nextSnapshot(value) { snapshot = value; }
    export function resetFailure() { failure = undefined; }
    export function failReads(message) { failure = message; }
    function withdrawn(reason) {
      if (failure) throw new Error(failure);
      return { withdrawn: reason };
    }
    export const commands = {
      getIdentity: async () => null,
      getFriends: async () => [],
      getCommunityDetails: async () => snapshot ? await snapshot : [{
        id: ${JSON.stringify(id)},
        name: "Withdrawn community",
        channels: [],
        withdrawn: {
          reasonText: ${JSON.stringify(reasonText)},
          op: "11".repeat(32),
          controls: { community: {}, channel: {}, actions: {} },
          postingDisabledReason: ${JSON.stringify("Posting is disabled because the join was refused.")},
        },
      }],
      getCommunityMembers: async (community) => community === "readmitted-community" && Array.isArray(snapshot) && !snapshot[0]?.withdrawn ? [] : withdrawn(${JSON.stringify(membersReason)}),
      getChannelMessages: async () => history ?? withdrawn(${JSON.stringify(messagesReason)}),
      listExpressions: async () => [],
      listAutoModRules: async () => [],
    };
  `,
};

const resolver = registerHooks({
  resolve(specifier, context, next) {
    if (specifier.startsWith(stubRoot)) {
      const key = decodeURIComponent(specifier.slice(stubRoot.length));
      return {
        url: `data:text/javascript,${encodeURIComponent(stubs[key])}`,
        shortCircuit: true,
      };
    }
    return next(specifier, context);
  },
});

let vite;
let hydrateState;
let communityState;
let selectCommunity;
let loadMessages;
let toasts;
let failReads;
let resetFailure;
let nextSnapshot;
let membership;
let nextHistory;

before(async () => {
  vite = await createServer({
    configFile: false,
    plugins: [
      {
        name: "test-hydrate-stubs",
        enforce: "pre",
        resolveId(source, importer) {
          const hydrate = importer?.endsWith("/src/stores/hydrate.ts");
          const action = /\/src\/actions\/community\/(lifecycle|messages)\.ts$/.test(
            importer ?? ""
          );
          const key = source.endsWith("/ipc/commands")
            ? "commands"
            : source.endsWith("/stores/toast.store")
              ? "toasts"
              : source;
          if ((hydrate || action || importer?.includes("/src/handlers/community/")) && Object.hasOwn(stubs, key)) {
            // Vite hands these imports to Node, where the hook serves the stub.
            return { id: `${stubRoot}${encodeURIComponent(key)}`, external: true };
          }
        },
      },
    ],
    optimizeDeps: { noDiscovery: true, include: [] },
    server: { middlewareMode: true, watch: null, ws: false },
  });
  ({ hydrateState } = await vite.ssrLoadModule("/src/stores/hydrate.ts"));
  ({ handleSelectCommunity: selectCommunity } = await vite.ssrLoadModule(
    "/src/actions/community/lifecycle.ts"
  ));
  ({ handleLoadChannelMessages: loadMessages } = await vite.ssrLoadModule(
    "/src/actions/community/messages.ts"
  ));
  ({ toasts } = await import(`${stubRoot}toasts`));
  ({ failReads, resetFailure, nextSnapshot, nextHistory } = await import(`${stubRoot}commands`));
  ({ reduceSubscriptionMembership: membership } = await vite.ssrLoadModule(
    "/src/handlers/community/dispatcher_members.ts"
  ));
  ({ communityState } = await vite.ssrLoadModule("/src/stores/community.store.ts"));
});

after(async () => {
  resolver.deregister();
  await vite?.close();
});

test("a community window hydrates the withdrawn join's banner reason", async () => {
  await hydrateState();
  assert.equal(communityState.communities[id]?.withdrawn?.reasonText, reasonText);
});

test("withdrawn member and message results keep Host words without error toasts", async () => {
  selectCommunity(id);
  await loadMessages(channel, 50);
  await new Promise(setImmediate);
  assert.deepEqual(toasts, []);
  assert.deepEqual(communityState.communities[id].membersState, { withdrawn: membersReason });
  assert.equal(communityState.withdrawnChannelMessages[channel], messagesReason);
});

test("failed member and message reads still toast", async () => {
  toasts.length = 0;
  failReads("The read failed.");
  selectCommunity(id);
  await loadMessages(channel, 50);
  await new Promise(setImmediate);
  assert.deepEqual(toasts.map(({ message }) => message).sort(), [
    "Failed to load members",
    "Failed to load messages",
  ]);
});


test("withdrawal arriving before a live hydration reply stays visible", async () => {
  resetFailure();
  const community = "pending-community";
  let resolve;
  nextSnapshot(new Promise((done) => { resolve = done; }));
  const hydration = hydrateState();
  await new Promise(setImmediate);
  membership({ membership: { joinWithdrawn: {
    community, reasonText, op: "11".repeat(32), postingDisabledReason: reasonText,
    controls: { community: {}, channel: {}, actions: {} },
  } } });
  resolve([{ id: community, name: "Pending", channels: [] }]);
  await hydration;
  assert.equal(communityState.communities[community]?.withdrawn?.reasonText, reasonText);
});

test("readmission replaces the retained row and rejects older hydration", async () => {
  const community = "readmitted-community";
  nextSnapshot([{ id: community, name: "Withdrawn", channels: [], withdrawn: { reasonText } }]);
  await hydrateState();
  const live = [{ id: community, name: "Readmitted", channels: [] }];
  let resolve;
  nextSnapshot(new Promise((done) => { resolve = done; }));
  const hydration = hydrateState();
  await new Promise(setImmediate);
  nextSnapshot(live);
  membership({ membership: { selfJoined: { community } } });
  await new Promise(setImmediate);
  assert.equal(communityState.communities[community]?.withdrawn, null);
  assert.equal(communityState.communities[community]?.name, "Readmitted");
  assert.equal(communityState.communities[community]?.membersState, "known");
  resolve([{ ...live[0], name: "Stale", withdrawn: { reasonText } }]);
  await hydration;
  assert.equal(communityState.communities[community]?.withdrawn, null);
  assert.equal(communityState.communities[community]?.name, "Readmitted");
});

test("late live history preserves a newer withdrawal reply", async () => {
  let resolve;
  nextHistory(new Promise((done) => { resolve = done; }));
  const late = loadMessages(channel, 50);
  nextHistory({ withdrawn: messagesReason });
  await loadMessages(channel, 50);
  resolve([]);
  await late;
  assert.equal(communityState.withdrawnChannelMessages[channel], messagesReason);
});

test("late withdrawn history preserves a newer live reply", async () => {
  let resolve;
  nextHistory(new Promise((done) => { resolve = done; }));
  const late = loadMessages(channel, 50);
  nextHistory([]);
  await loadMessages(channel, 50);
  resolve({ withdrawn: messagesReason });
  await late;
  assert.equal(communityState.withdrawnChannelMessages[channel], undefined);
});
