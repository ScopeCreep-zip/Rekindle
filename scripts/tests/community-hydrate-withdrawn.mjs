import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { after, before, beforeEach, test } from "node:test";
import { createServer } from "vite";

const id = "withdrawn-community";
const reasonText = "This invite has already been used. Ask for a new invite.";
const dataset = {};
const stubRoot = "https://community-hydrate.test/";
const stubs = {
  "../actions/community.actions": `
    export function handleLoadAutoModRules() {}
    export function handleResolveCommunityImageDataUrls() {}
  `,
  "../ipc/avatar": "export async function fetchAvatarUrl() { return null; }",
  "../ipc/commands": `
    // Leave the fire-and-forget member and expression reads pending.
    const pending = new Promise(() => {});
    export const commands = {
      getIdentity: async () => null,
      getFriends: async () => [],
      getCommunityDetails: async () => [{
        id: ${JSON.stringify(id)},
        name: "Withdrawn community",
        channels: [],
        withdrawn: {
          reasonText: ${JSON.stringify(reasonText)},
          op: "11".repeat(32),
          postingDisabledReason: "Posting is disabled because the join was refused.",
        },
      }],
      getCommunityMembers: () => pending,
      listExpressions: () => pending,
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
let setCommunityState;

before(async () => {
  globalThis.document = { documentElement: { dataset } };
  vite = await createServer({
    configFile: false,
    plugins: [
      {
        name: "test-hydrate-stubs",
        enforce: "pre",
        resolveId(source, importer) {
          if (importer?.endsWith("/src/stores/hydrate.ts") && Object.hasOwn(stubs, source)) {
            // Vite hands these imports to Node, where the hook serves the stub.
            return { id: `${stubRoot}${encodeURIComponent(source)}`, external: true };
          }
        },
      },
    ],
    optimizeDeps: { noDiscovery: true, include: [] },
    server: { middlewareMode: true, watch: null, ws: false },
  });
  ({ hydrateState } = await vite.ssrLoadModule("/src/stores/hydrate.ts"));
  ({ communityState, setCommunityState } = await vite.ssrLoadModule(
    "/src/stores/community.store.ts"
  ));
});

beforeEach(() => {
  setCommunityState((draft) => {
    draft.communities = {};
  });
});

after(async () => {
  delete globalThis.document;
  resolver.deregister();
  await vite?.close();
});

test("a community window hydrates the withdrawn join's banner reason", async () => {
  dataset.window = "community";
  await hydrateState();
  assert.equal(communityState.communities[id]?.withdrawn?.reasonText, reasonText);
});

test("the buddy list omits the withdrawn join", async () => {
  dataset.window = "buddy-list";
  await hydrateState();
  assert.equal(Object.hasOwn(communityState.communities, id), false, "Withdrawn row is present");
});
