import assert from "node:assert/strict";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { JSDOM } from "jsdom";
import { build } from "vite";
import solid from "vite-plugin-solid";

const entry = "virtual:pack-menubar";
const bundle = await build({
  root: fileURLToPath(new URL("../../", import.meta.url)),
  configFile: false,
  logLevel: "silent",
  plugins: [
    solid(),
    {
      name: "pack-menubar-test",
      resolveId(id) {
        if (id === entry) return `\0${id}`;
      },
      load(id) {
        if (id !== `\0${entry}`) return;
        return `
          import { createComponent } from "solid-js";
          import { render } from "solid-js/web";
          import { PackMenuBar, PackMenu } from "/src/components/skin-tree/PackMenus.tsx";
          window.disposeMenu = render(() => createComponent(PackMenuBar, {
            attrs: {},
            get children() {
              return ["Rekindle", "Tools", "Help"].map((name) => createComponent(PackMenu, {
                attrs: {},
                name,
                items: [{ label: "Action", run: { kind: "minimize" } }],
                run() {},
                refusal() {},
                children: name,
              }));
            },
          }), document.getElementById("root"));
        `;
      },
    },
  ],
  build: {
    write: false,
    minify: false,
    lib: { entry, formats: ["iife"], name: "packMenubar" },
    rollupOptions: { input: entry },
  },
});

function mount(t) {
  const { window } = new JSDOM(
    '<div id="root"></div><div role="button" tabindex="0">Minimize</div>',
    { runScripts: "outside-only", pretendToBeVisual: true }
  );
  window.HTMLElement.prototype.scrollIntoView = () => {};
  window.eval(bundle[0].output.find((file) => file.isEntry).code);
  t.after(() => {
    window.disposeMenu();
    window.close();
  });
  const { document } = window;
  const bar = document.querySelector('[role="menubar"]');
  return {
    document,
    titles: [...bar.querySelectorAll('[role="menuitem"]')],
    minimize: document.querySelector('[role="button"]'),
    key(target, key) {
      return target.dispatchEvent(
        new window.KeyboardEvent("keydown", {
          key,
          bubbles: true,
          cancelable: true,
        })
      );
    },
  };
}

async function selectItem({ document, key }, title) {
  title.focus();
  key(title, "Enter");
  const item = document.querySelector('[role="menu"] [role="menuitem"]');
  assert.ok(item);
  item.focus();
  const restored = new Promise((resolve) =>
    title.addEventListener("focusin", resolve, { once: true })
  );
  key(item, "Enter");
  await restored;
  assert.equal(title.getAttribute("aria-expanded"), "false");
  assert.equal(document.activeElement, title);
}

test("Minimize keeps focus immediately after selecting a menu item", async (t) => {
  const menu = mount(t);
  const { document, titles, minimize } = menu;
  await selectItem(menu, titles[0]);
  const arrivals = [];
  document.addEventListener("focusin", (event) => arrivals.push(event.target.textContent));
  minimize.focus();
  assert.equal(document.activeElement, minimize);
  assert.deepEqual(arrivals, ["Minimize"]);
});

test("a closed pack menubar releases focus after the audit visits every title", async (t) => {
  const menu = mount(t);
  const { document, titles, minimize } = menu;
  await selectItem(menu, titles[0]);

  for (const title of titles) {
    title.scrollIntoView({ block: "nearest", inline: "nearest" });
    title.focus();
    title.setAttribute("data-geo-focus", "");
    document.defaultView.getComputedStyle(title);
    title.removeAttribute("data-geo-focus");
    assert.equal(document.activeElement, title);
  }
  minimize.focus();
  assert.equal(document.activeElement.textContent, "Minimize");
  assert.ok(titles.every((title) => title.getAttribute("aria-expanded") === "false"));
});

test("Tab can leave a closed pack menubar after arrow navigation", (t) => {
  const { document, titles, minimize, key } = mount(t);
  titles[0].focus();
  titles.slice(1).forEach((title, index) => {
    assert.equal(key(titles[index], "ArrowRight"), false);
    assert.equal(document.activeElement, title);
  });
  const last = titles.at(-1);
  const previous = titles.at(-2);
  assert.equal(key(last, "ArrowLeft"), false);
  assert.equal(document.activeElement, previous);
  assert.equal(key(previous, "ArrowRight"), false);
  assert.equal(document.activeElement, last);
  assert.equal(last.getAttribute("aria-expanded"), "false");
  assert.equal(key(last, "Tab"), true);
  // jsdom has no native Tab action. Apply the focus move the browser would make.
  assert.equal(last.tabIndex, 0);
  minimize.focus();
  assert.equal(document.activeElement, minimize);
});

test("ArrowDown opens the menu and Escape returns focus to its title", async (t) => {
  const { document, titles, key } = mount(t);
  const title = titles[1];
  title.focus();
  key(title, "ArrowDown");
  const item = document.querySelector('[role="menu"] [role="menuitem"]');
  assert.ok(item);
  item.focus();
  const restored = new Promise((resolve) =>
    title.addEventListener("focusin", resolve, { once: true })
  );
  key(item, "Escape");
  await restored;
  assert.equal(title.getAttribute("aria-expanded"), "false");
  assert.equal(document.activeElement, title);
});
