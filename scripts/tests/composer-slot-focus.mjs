// Defect 157: a reflowed window's composer keeps its node and its focus
// while the window lays itself again for an unrelated update (a newer
// geometry snapshot or a resize at the same mode, a re-served but equal
// reflow), as when an incoming post arrived. The real ReflowLayout,
// SlotMount and flow memo, with slot nodes that register as the tree's do.
import assert from "node:assert/strict";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { JSDOM } from "jsdom";
import { build } from "vite";
import solid from "vite-plugin-solid";

const entry = "virtual:composer-slot";
const bundle = await build({
  root: fileURLToPath(new URL("../../", import.meta.url)),
  configFile: false,
  logLevel: "silent",
  plugins: [
    solid(),
    {
      name: "composer-slot-test",
      resolveId(id) {
        if (id === entry) return `\0${id}`;
      },
      load(id) {
        if (id !== `\0${entry}`) return;
        return `
          import { createComponent, createSignal, onCleanup } from "solid-js";
          import { render } from "solid-js/web";
          import ReflowLayout from "/src/components/skin-tree/ReflowLayout.tsx";
          import { SlotMount, SlotProvider, useSlotRegister } from "/src/components/skin-tree/slots.tsx";
          import { createFlow } from "/src/components/skin-tree/flow_memo.ts";

          const root = [
            { id: "Transcript", role: { kind: "slot", key: "chatArea" }, children: [] },
            { id: "Edit", role: { kind: "slot", key: "chatEdit" }, children: [] },
            { id: "Voice", role: { kind: "button" }, label: "Voice", children: [] },
          ];
          const served = () => ({
            nodes: [
              { id: "Transcript", section: "content", show: "mount" },
              { id: "Edit", section: "composer", show: "mount" },
              { id: "Voice", section: "actions", show: "text", label: "Voice" },
            ],
          });
          const [mode, setMode] = createSignal("reflowed", { equals: false });
          const [reflow, setReflow] = createSignal(served());
          const parent = () => new Map();

          const NodeView = (p) => {
            const register = useSlotRegister();
            const el = document.createElement("div");
            el.setAttribute("data-skin-node", p.node.id);
            if (p.node.role.kind === "slot") {
              register?.(p.node.role.key, el);
              onCleanup(() => register?.(p.node.role.key, undefined));
            }
            return el;
          };

          window.relay = () => setMode("reflowed");
          window.reserve = () => setReflow(served());
          window.dispose = render(() => createComponent(SlotProvider, {
            get children() {
              const flow = createFlow(mode, reflow, () => root, parent);
              return [
                createComponent(ReflowLayout, {
                  get flow() { return flow(); },
                  window: "community",
                  attrs: {},
                  node: (n) => createComponent(NodeView, { node: n }),
                }),
                createComponent(SlotMount, {
                  slot: "chatEdit",
                  get children() {
                    const field = document.createElement("textarea");
                    field.className = "message-input-field";
                    return field;
                  },
                }),
              ];
            },
          }), document.getElementById("root"));
        `;
      },
    },
  ],
  build: {
    write: false,
    minify: false,
    lib: { entry, formats: ["iife"], name: "composerSlot" },
    rollupOptions: { input: entry },
  },
});

function mount(t) {
  const { window } = new JSDOM('<div id="root"></div>', {
    runScripts: "outside-only",
    pretendToBeVisual: true,
  });
  window.eval(bundle[0].output.find((file) => file.isEntry).code);
  t.after(() => {
    window.dispose();
    window.close();
  });
  return window;
}

async function settled(window) {
  await new Promise((resolve) => window.requestAnimationFrame(() => resolve()));
  await Promise.resolve();
}

for (const [name, update] of [
  ["a re-lay at the same mode", (w) => w.relay()],
  ["a re-served but equal reflow", (w) => w.reserve()],
]) {
  test(`${name} keeps the composer's node and focus`, async (t) => {
    const window = mount(t);
    const { document } = window;
    await settled(window);
    const field = document.querySelector("textarea.message-input-field");
    assert.ok(field, "the composer is mounted");
    assert.ok(
      field.closest('[data-skin-node="Edit"]'),
      "the composer stands in the tree's chatEdit slot"
    );
    field.focus();
    assert.equal(document.activeElement, field);

    const moved = [];
    const observer = new window.MutationObserver((records) => {
      for (const r of records) {
        const touches = [...r.addedNodes, ...r.removedNodes].some(
          (n) => n === field || n.contains?.(field)
        );
        if (touches || (r.type === "attributes" && r.target.contains(field))) {
          moved.push(`${r.type} on ${r.target.nodeName}`);
        }
      }
    });
    observer.observe(document, { subtree: true, childList: true, attributes: true });
    update(window);
    await settled(window);
    observer.disconnect();

    assert.deepEqual(moved, [], "nothing moved, hid or changed the composer or its ancestors");
    assert.equal(
      document.querySelector("textarea.message-input-field"),
      field,
      "the same composer node"
    );
    assert.equal(document.activeElement, field, "the composer kept its focus");
  });
}
