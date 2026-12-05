// Run with node --experimental-transform-types --test scripts/tests/channels-header.mjs.
// Linux #83 (states, finding 4): "CHANNELS" showed twice in the community
// view: the sidebar's section title (CommunitySidebar) and again over the
// uncategorised channels (ChannelList). The sidebar's title names the whole
// list; channels outside a category stand under it with no header of their
// own (as Discord lays them), and each category keeps its own header.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const read = (path) =>
  readFileSync(new URL(`../../src/${path}`, import.meta.url), "utf8").replace(
    /\{\/\*[\s\S]*?\*\/\}|\/\*[\s\S]*?\*\/|\/\/.*$/gm,
    ""
  );
/** The visible words "Channels" a file draws as a header (JSX text). */
const headers = (src) => [...src.matchAll(/>\s*Channels\s*</g)].length;

test("the community sidebar draws one Channels header", () => {
  const sidebar = headers(read("windows/community_window/CommunitySidebar.tsx"));
  const list = headers(read("components/community/ChannelList.tsx"));
  assert.deepEqual({ sidebar, list }, { sidebar: 1, list: 0 });
});
