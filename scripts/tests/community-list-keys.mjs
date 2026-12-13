// Run with node --test scripts/tests/community-list-keys.mjs.
// Linux #83 (skins-a11y, axe scrollable-region-focusable on `.community-list`
// in every pack): the community sidebar's list scrolled, but its rows were
// click-only divs, so a keyboard could neither reach the scroller nor pick
// a community (WCAG 2.1.1). Its rows are a roving list like the channel
// list (plan E7.3, wiring guide §13f): one row in the tab order, arrows
// between rows, Enter opens the row.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const src = readFileSync(
  new URL("../../src/components/community/CommunityList.tsx", import.meta.url),
  "utf8"
).replace(/\{\/\*[\s\S]*?\*\/\}|\/\*[\s\S]*?\*\/|\/\/.*$/gm, "");

test("the community list is a roving list over its rows", () => {
  assert.match(src, /class="community-list"[^>]*ref=\{rovingList\("\.community-item"/);
});

test("Enter on a community row opens it", () => {
  assert.match(
    src,
    /e\.key === "Enter" && e\.target === e\.currentTarget\) props\.onSelect\(community\.id\)/
  );
});

// Linux #83 (skins-a11y, every pack): a channel whose long name wrapped to
// 186 px sat in a channel list the sidebar had shrunk to 171 px, so its own
// scroller cut the selected row's ring. The sidebar is the one scroller for
// its channels: the channel list keeps its rows' height.
test("the community sidebar scrolls its channels; the channel list does not shrink", () => {
  const css = readFileSync(
    new URL("../../src/styles/theme/14-sidebar-sections-servers-events.css", import.meta.url),
    "utf8"
  ).replace(/\/\*[\s\S]*?\*\//g, "");
  const rule = (sel) => {
    const at = css.indexOf(`${sel} {`);
    assert.ok(at >= 0, `no rule for ${sel}`);
    return css.slice(at, css.indexOf("}", at));
  };
  assert.match(rule(".community-sidebar"), /overflow-y:\s*auto/);
  assert.match(rule(".community-sidebar .channel-list"), /flex:\s*0 0 auto/);
  assert.match(rule(".community-sidebar .channel-list"), /overflow-y:\s*visible/);
});
