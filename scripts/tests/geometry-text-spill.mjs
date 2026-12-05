// Run with node --experimental-transform-types --test scripts/tests/geometry-text-spill.mjs.
// crit49 (skins-a11y x11): a pack tab whose button art is outdented around
// its text node (the Communities tab: 68 px wide, its art 4 px past each
// side) scrolls to 72 px, and the text check read that as "text that neither
// fits nor ellipsizes" though the words sit fitted inside the Host label's
// clipping span. The check measures the words a box shows, not its art.
import assert from "node:assert/strict";
import { test } from "node:test";

/** A fake element: its box, its style, its children (elements or text). */
function el(box, style = {}, children = []) {
  const node = {
    nodeType: 1,
    box,
    style: {
      overflowX: "visible",
      overflowY: "visible",
      borderLeftWidth: "0",
      borderRightWidth: "0",
      display: "block",
      textOverflow: "clip",
      ...style,
    },
    children,
    parentElement: null,
    matches: () => false,
    getAttribute: () => null,
    tagName: "DIV",
    className: "",
    get textContent() {
      return children.map((c) => c.textContent).join("");
    },
    getBoundingClientRect() {
      return {
        left: box[0],
        right: box[0] + box[1],
        top: 0,
        bottom: 20,
        width: box[1],
        height: 20,
      };
    },
  };
  for (const c of children) c.parentElement = node;
  return node;
}
/** A fake text node laid from x0 to x1. */
const text = (words, x0, x1) => ({
  nodeType: 3,
  textContent: words,
  parentElement: null,
  rects: [{ left: x0, right: x1, width: x1 - x0, height: 12 }],
});

function texts(n) {
  return n.nodeType === 3 ? [n] : n.children.flatMap(texts);
}
globalThis.window = globalThis;
globalThis.NodeFilter = { SHOW_TEXT: 4 };
globalThis.getComputedStyle = (n) => n.style;
globalThis.document = {
  createTreeWalker(root) {
    const all = texts(root);
    let i = 0;
    return { nextNode: () => all[i++] ?? null };
  },
  createRange() {
    let n;
    return { selectNodeContents: (t) => (n = t), getClientRects: () => n.rects };
  },
};
const { geometryLib } = await import("../../e2e/app/geometry-page.ts");
const { textOverflows } = await import("../../e2e/app/geometry-page-text.ts");
geometryLib();

/** textOverflows over exactly `el` as its one candidate. */
function overflows(node, scrollWidth) {
  node.scrollWidth = scrollWidth;
  node.clientWidth = node.box[1];
  const geo = globalThis.__geo;
  const candidates = geo.candidates;
  geo.candidates = () => [{ el: node }];
  try {
    return textOverflows(node, []);
  } finally {
    geo.candidates = candidates;
  }
}

test("a tab whose outdented art scrolls past it, with its words fitted in a clipping label, fits", () => {
  const art = el([-4, 76]);
  const label = el([0, 68], { display: "flex" }, [
    el([5, 58], { overflowX: "hidden", overflowY: "hidden", textOverflow: "ellipsis" }, [
      text("Communities", 5, 63),
    ]),
  ]);
  const tab = el([0, 68], {}, [art, label]);
  assert.deepEqual(overflows(tab, 72), []);
});

test("words a label span clips are cut at that span, not counted past it", () => {
  const span = el([0, 68], { overflowX: "hidden", overflowY: "hidden", textOverflow: "ellipsis" }, [
    text("Communities", 0, 72),
  ]);
  const tab = el([0, 68], {}, [el([0, 68], { display: "flex" }, [span])]);
  assert.deepEqual(overflows(tab, 72), []);
});

test("words laid past their box with no clip are still found", () => {
  const tab = el([0, 68], {}, [text("Communities", 0, 72)]);
  assert.equal(overflows(tab, 72).length, 1);
});

test("words in an unclipped child running past the box are still found", () => {
  const tab = el([0, 68], {}, [el([0, 72], {}, [text("Communities", 0, 72)])]);
  assert.equal(overflows(tab, 72).length, 1);
});
