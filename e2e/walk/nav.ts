// Plan E7.13: navigation shared by the walk's row files (rows.ts,
// rows-settings.ts, rows-community.ts): the window labels, the buddy list's
// menu bar, the Settings window and modals.

import type { Browser } from "webdriverio";
import {
  byText,
  gone,
  NET_WAIT_MS,
  present,
  press,
  recordTreeMemory,
  resolveIntent,
  shown,
  skinPipeline,
  switchTo,
  typeInto,
  WAIT_MS,
  waitForHandle,
  waitUntil,
  xpathString,
} from "./helpers.ts";

export const LOGIN = "login";
export const BUDDY = "buddy-list";
export const SETTINGS = "settings";

/**
 * The buddy list, settled on its layout: its skin's sheet linked, then
 * either the skin's tree (plan SK2: the pack's nodes, found by their
 * `data-skin-role` / `data-skin-action`, the same in every pack) or the
 * app's own bar. Deciding before the sheet links raced the tree replacing
 * the bar mid-step (the SK2 capture, 2026-11-21).
 */
export async function inBuddy(b: Browser): Promise<void> {
  await switchTo(b, BUDDY, NET_WAIT_MS);
  await waitUntil(
    async () =>
      (await b.execute(() => {
        const l = document.getElementById("rekindle-skin") as HTMLLinkElement | null;
        if (!l?.sheet) return false;
        // A tree with its nodes laid, authored or reflowed (ADR 0024; not
        // every pack lays a name field: Total Chaos and xSLIMFIRE have none),
        // or the app's own bar.
        return (
          !!document.querySelector(":is(.skin-tree, .skin-reflow) [data-skin-node]") ||
          !!document.querySelector(".identity-bar")
        );
      })) as boolean,
    NET_WAIT_MS,
    ""
  ).catch(async () => {
    throw new Error(
      `the buddy list showed neither its skin's tree nor its own bar: ${await skinPipeline(b)}`
    );
  });
  // Every skin-tree mount and kept place from here on, for a later failure.
  await recordTreeMemory(b);
}

/** Whether the buddy list is drawn as its skin's tree, authored or reflowed (call after `inBuddy`). */
export async function underTree(b: Browser): Promise<boolean> {
  return present(b, ":is(.skin-tree, .skin-reflow)");
}

/**
 * Go to the buddy list's pack popup (StealthX's MENU side tab opens its
 * MainMenuPopup rail, which holds its menu titles and view controls): the
 * one already open, else opened by pressing the pack's launcher as a user
 * does (it toggles its popup, shell popup.rs `close_if_open`, so an open one
 * is never pressed shut). Leaves `b` in the popup; false when the buddy list
 * shows no launcher. With `holds`, an open popup is used only when it serves
 * that selector: one that does not is a popup an earlier step left open
 * (Linux skc40: Classic's MainInfoViewPopup, open into Combat's test), a
 * failure named here, never a window to press the action in.
 */
export async function openPackPopup(b: Browser, holds?: string): Promise<boolean> {
  await switchTo(b, BUDDY);
  const before = await b.getWindowHandles();
  const open = before.find((h) => h.startsWith(`popup-${BUDDY}-`));
  if (open) {
    await b.switchToWindow(open);
    if (holds !== undefined && !(await present(b, holds))) {
      throw new Error(`the popup ${open}, left open, serves no ${holds}`);
    }
    return true;
  }
  let launcher: WebdriverIO.Element | undefined;
  for (const el of await b.$$('[data-skin-action^="launchPopup"]')) {
    if (await el.isDisplayed()) {
      launcher = el;
      break;
    }
  }
  if (!launcher) return false;
  await press(b, launcher);
  const popup = await waitForHandle(
    b,
    (h) => h.startsWith("popup-") && !before.includes(h),
    WAIT_MS
  );
  await b.switchToWindow(popup);
  if (holds === undefined) return true;
  // Judged once the popup has laid its skin tree, never on a window still
  // loading (Linux skc42: StealthX's MENU rail, read before it laid, was
  // closed as serving no File menu).
  await waitUntil(
    async () => present(b, ".app-frame[data-skin-popup] :is(.skin-tree, .skin-reflow)"),
    WAIT_MS,
    `the popup ${popup} laid no skin tree`
  );
  const serves = await waitUntil(async () => present(b, holds), 2_000, "").then(
    () => true,
    () => false
  );
  if (serves) return true;
  // The popup serves no such action (Linux skc41: Classic's info view, when
  // its buddy list served no menu title): closed by the same launcher, and
  // the step fails here, naming both windows.
  await switchTo(b, BUDDY);
  await press(b, launcher);
  const closed = await waitUntil(
    async () => !(await b.getWindowHandles()).includes(popup),
    WAIT_MS,
    "the popup stayed open"
  ).then(
    () => true,
    () => false
  );
  const left = !closed;
  throw new Error(
    `neither ${BUDDY} nor its popup ${popup} serves ${holds}${left ? " (and the popup stayed open)" : ""}`
  );
}

/** The engine menu a buddy-list menu title opens (design §2.2 `MenuRegistry`). */
const ENGINE_MENU: Record<string, string> = { Rekindle: "file", Tools: "tool", Help: "help" };

/** A cascade to open before choosing a leaf of the Host's menu. */
const CASCADE: Partial<Record<string, string>> = {
  "Rekindle:Add Friend…": "Friends",
  "Rekindle:New Chat…": "Friends",
  "Rekindle:New Group…": "Friends",
  "Rekindle:Create Community…": "Communities",
  "Rekindle:Join Community…": "Communities",
  "Rekindle:Privacy": "Account",
  "Rekindle:About": "Account",
  "Tools:Notifications": "Preferences",
  "Tools:Audio": "Preferences",
  "Tools:Skins": "Skin",
};

/**
 * Open a buddy-list menu and choose one of its items: the pack's own menu
 * title (`data-skin-action="menu:<engine menu>"`, its items the Host's
 * registry) under a skin's tree, else the app's menu bar (Kobalte Menubar).
 * A pack whose buddy list serves no such title keeps its menus in its
 * popup (StealthX's MENU rail): the popup is opened as a user opens it
 * (`openPackPopup`), the title pressed there, and `b` is back in the buddy
 * list after the choice.
 */
export async function menu(b: Browser, trigger: string, item: string): Promise<void> {
  let pressed: string;
  let inPopup = false;
  const skinned = await underTree(b);
  if (skinned) {
    const engine = ENGINE_MENU[trigger];
    if (!engine) throw new Error(`no engine menu for the "${trigger}" menu`);
    const sel = `[data-skin-action="menu:${engine}"]`;
    // The buddy list's own title when it serves one, never a popup's.
    if (!(await present(b, sel))) inPopup = await openPackPopup(b, sel);
    const title = await shown(b, sel).catch(async (e: unknown) => {
      // What the pack serves for that menu and why none is displayed.
      const seen = (await b.execute((s: string) => {
        const layout =
          document
            .querySelector(".app-frame[data-skin-frame], .app-frame[data-skin-popup]")
            ?.getAttribute("data-skin-layout") ?? "none";
        const nodes = Array.from(document.querySelectorAll<HTMLElement>(s)).map((n) => {
          const r = n.getBoundingClientRect();
          const cs = getComputedStyle(n);
          const hid = n.closest("[hidden]") as HTMLElement | null;
          return `${n.dataset.skinNode} ${Math.round(r.width)}x${Math.round(r.height)} display=${cs.display} visibility=${cs.visibility}${hid ? ` under hidden ${hid.dataset.skinNode ?? hid.className}` : ""}`;
        });
        return `layout ${layout}; ${nodes.length ? nodes.join("; ") : "no node serves it"}`;
      }, sel)) as string;
      throw new Error(
        `${e instanceof Error ? e.message : String(e)}; ${inPopup ? "in the pack popup; " : ""}${seen}`
      );
    });
    pressed = `${await title.getAttribute("data-skin-node")} (${await title.getAttribute("class")}, ${await title.getAttribute("aria-label")})`;
    await press(b, title);
  } else {
    pressed = `the app's "${trigger}" menu`;
    await press(b, await byText(b, ".menu-bar-item", trigger));
  }
  await shown(b, ".menu-dropdown");
  const cascade = skinned ? CASCADE[`${trigger}:${item}`] : undefined;
  if (cascade) await press(b, await byText(b, ".menu-submenu-trigger", cascade));
  const choice = await byText(b, ".menu-dropdown-item", item).catch(async (e: unknown) => {
    // What opened instead: every open dropdown's items, and the title pressed.
    const open = (await b.execute(() =>
      Array.from(document.querySelectorAll(".menu-dropdown")).map((d) =>
        Array.from(d.querySelectorAll(".menu-dropdown-item")).map((i) =>
          (i.textContent ?? "").trim()
        )
      )
    )) as string[][];
    throw new Error(
      `${e instanceof Error ? e.message : String(e)}; pressed ${pressed}; open menus ${JSON.stringify(open)}`
    );
  });
  await press(b, choice);
  // Back to the buddy list, the menu's window, unless the choice closed it
  // (Quit, Log Off).
  if (inPopup && (await b.getWindowHandles()).includes(BUDDY)) await switchTo(b, BUDDY);
}

export async function closeModal(b: Browser): Promise<void> {
  if (await present(b, ".modal-close-btn")) {
    await (await b.$(".modal-close-btn")).click();
    await gone(b, ".modal-container");
  }
}

/** Read the Host revision once its tab is selected and owns the rail's tab stop. */
async function settingsTab(b: Browser): Promise<{ tab: string; revision: number } | null> {
  return b.execute(() => {
    const rail = document.querySelector<HTMLElement>(".settings-rail");
    const revision = rail?.dataset.settingsTabRevision;
    const active = rail?.querySelector('.form-tab-active[aria-selected="true"][tabindex="0"]');
    return revision !== undefined && active?.checkVisibility({ visibilityProperty: true })
      ? { tab: active.textContent?.trim() ?? "", revision: Number(revision) }
      : null;
  });
}

/** Open Settings from Menu > Rekindle > Profile, then choose `tab` in its rail. */
export async function openSettings(b: Browser, tab: string): Promise<void> {
  const alreadyOpen = (await b.getWindowHandles()).includes(SETTINGS);
  let previousRevision = -1;
  if (alreadyOpen) {
    await switchTo(b, SETTINGS);
    await waitUntil(
      async () => {
        const previous = await settingsTab(b);
        if (!previous) return false;
        previousRevision = previous.revision;
        return true;
      },
      WAIT_MS,
      "the open Settings window never showed its current tab"
    );
  }
  await inBuddy(b);
  await menu(b, "Rekindle", "Profile");
  await switchTo(b, SETTINGS);
  // A Profile already on screen does not acknowledge the new menu action.
  let menuRevision = -1;
  await waitUntil(
    async () => {
      const current = await settingsTab(b);
      if (current?.tab !== "Profile" || current.revision <= previousRevision) return false;
      menuRevision = current.revision;
      return true;
    },
    WAIT_MS,
    "the menu's Profile never reached Settings"
  );
  // Settings has sometimes opened blank (its tab rail never drawn; lead,
  // 2026-11-26). If the tab is not found, its page's state is logged before
  // the failure, so the rare open that fails carries its own evidence.
  const tabEl = await byText(b, ".form-tab", tab).catch(async (e: unknown) => {
    const page = await b
      .execute(() => ({
        ready: document.readyState,
        bodyChars: document.body?.innerHTML.length ?? -1,
        tabs: document.querySelectorAll(".form-tab").length,
        hasTauri: "__TAURI_INTERNALS__" in window,
        scripts: document.scripts.length,
        url: location.pathname + location.search,
      }))
      .catch((err: unknown) => ({ unreadable: String(err).slice(0, 120) }));
    console.log(`[settings-blank] tab ${tab} not found; Settings page: ${JSON.stringify(page)}`);
    throw e;
  });
  await tabEl.click();
  let active = "";
  await waitUntil(
    async () => {
      const current = await settingsTab(b);
      active = current?.tab ?? "";
      return current !== null && active === tab && current.revision > menuRevision;
    },
    WAIT_MS,
    ""
  ).catch(() => {
    throw new Error(`Settings tab ${tab} did not become active (active: ${active || "none"})`);
  });
  if (tab === "Appearance") {
    await waitUntil(
      async () =>
        (await settingsTab(b))?.tab === "Appearance" &&
        // Every skin is a radio, so present() checks all matches.
        (await present(b, '.skin-list input[type="radio"]')),
      NET_WAIT_MS,
      "Appearance never listed the skins"
    );
  }
  console.log(
    `[settings] ${alreadyOpen ? "existing" : "new"} window selected menu Profile, then ${tab}`
  );
}

/** One Settings tab as painted: its label, `aria-selected`, active class and underline colour. */
interface TabPaint {
  text: string;
  selected: string | null;
  active: boolean;
  underline: string;
}

const TRANSPARENT = "rgba(0, 0, 0, 0)";

/**
 * Finding V4: after a click the Settings tab rail must mark exactly the
 * clicked tab, in the accessibility tree (`role="tab"`, `aria-selected`,
 * WCAG 4.1.2), in the class and in what is painted (its underline's
 * computed colour); every other tab is unselected with no underline.
 */
export async function expectOnlySelectedTab(b: Browser, tab: string): Promise<void> {
  let seen: TabPaint[] = [];
  const ok = async (): Promise<boolean> => {
    seen = await b.execute(() =>
      Array.from(document.querySelectorAll<HTMLElement>(".form-tabs .form-tab")).map((el) => ({
        text: (el.textContent ?? "").trim(),
        selected: el.getAttribute("aria-selected"),
        active: el.classList.contains("form-tab-active"),
        underline: getComputedStyle(el).borderBottomColor,
      }))
    );
    return (
      seen.length > 0 &&
      seen.every((t) =>
        t.text === tab
          ? t.selected === "true" && t.active && t.underline !== TRANSPARENT
          : t.selected === "false" && !t.active && t.underline === TRANSPARENT
      )
    );
  };
  const deadline = Date.now() + WAIT_MS;
  while (!(await ok())) {
    if (Date.now() > deadline)
      throw new Error(`Settings tab ${tab} is not the only one selected: ${JSON.stringify(seen)}`);
    await new Promise((r) => setTimeout(r, 250));
  }
}

export async function closeSettings(b: Browser): Promise<void> {
  await b.closeWindow();
  await inBuddy(b);
}

/** The checkbox of the `label.settings-option` whose text contains `text`. */
export async function optionBox(
  b: Browser,
  text: string
): Promise<Awaited<ReturnType<Browser["$"]>>> {
  const label = await byText(b, "label.settings-option, label.settings-toggle-row", text);
  return label.$("input[type=checkbox]");
}

/**
 * Flip a Settings checkbox, confirm the switch shows it, then close and
 * reopen Settings and confirm the stored value came back; flip it back the
 * same way. Returns the two observed states.
 */
export async function flipPersisted(
  b: Browser,
  tab: string,
  text: string,
  passphrase: string
): Promise<string> {
  const flip = async (): Promise<boolean> => {
    const box = await optionBox(b, text);
    // A box stays disabled until its stored value loads (NotificationsTab.tsx).
    await box.waitForEnabled({ timeout: WAIT_MS, timeoutMsg: `"${text}" stayed disabled` });
    const before = await box.isSelected();
    await box.click();
    await resolveIntent(b, { passphrase, appearMs: 1500 });
    await waitUntil(
      async () => (await (await optionBox(b, text)).isSelected()) !== before,
      WAIT_MS,
      `"${text}" did not flip`
    );
    await closeSettings(b);
    await openSettings(b, tab);
    // Read the stored value, not the box's initial one: every box is
    // disabled and unticked until its value loads (NotificationsTab.tsx,
    // PrivacyTab.tsx); ST21 and ST28 read an initial value back in walks 11-12.
    const reopened = await optionBox(b, text);
    await reopened.waitForEnabled({
      timeout: WAIT_MS,
      timeoutMsg: `"${text}" stayed disabled after reopening`,
    });
    const stored = await reopened.isSelected();
    if (stored === before)
      throw new Error(`"${text}" read back ${stored} after reopening Settings`);
    return stored;
  };
  const first = await flip();
  const second = await flip();
  return `"${text}": ${!first} -> ${first} (kept after reopen) -> ${second} (kept after reopen)`;
}

/** Set a `<select>` / `<input>` value the way a user's choice does: the value, then `input` and `change`. */
/** A Settings select's trigger (SettingsSelect.tsx, plan ST1), named by its label's id. */
function settingsSelect(labelId: string): string {
  return `.settings-select-trigger[aria-labelledby~="${labelId}"]`;
}

/**
 * Choose `option` (its exact label) in the Settings select named by
 * `labelId`: ST1 made Settings' selects a Kobalte Select, whose trigger opens
 * on pointerdown and whose open list is DOM, so it is pressed, not set.
 */
export async function chooseSetting(b: Browser, labelId: string, option: string): Promise<void> {
  await press(b, await shown(b, settingsSelect(labelId)));
  await shown(b, ".settings-select-content", NET_WAIT_MS);
  await press(
    b,
    await shown(
      b,
      `//*[contains(@class,"settings-select-item")][normalize-space(.)=${xpathString(option)}]`
    )
  );
  await gone(b, ".settings-select-content");
}

/** Every option label the Settings select named by `labelId` offers (opened, read, closed with Escape). */
export async function settingOptions(b: Browser, labelId: string): Promise<string[]> {
  await press(b, await shown(b, settingsSelect(labelId)));
  await shown(b, ".settings-select-content", NET_WAIT_MS);
  const labels = (await b.execute(() =>
    Array.from(document.querySelectorAll(".settings-select-content .settings-select-item")).map(
      (o) => (o.textContent ?? "").trim()
    )
  )) as string[];
  await b.keys("Escape");
  await gone(b, ".settings-select-content");
  return labels;
}

/** The option the Settings select named by `labelId` shows as chosen. */
export async function settingShown(b: Browser, labelId: string): Promise<string> {
  return (
    await (await shown(b, `${settingsSelect(labelId)} .settings-select-value`)).getText()
  ).trim();
}

export async function setValue(b: Browser, selector: string, value: string): Promise<void> {
  const el = await shown(b, selector);
  await b.execute(
    (node: HTMLInputElement, v: string) => {
      node.value = v;
      node.dispatchEvent(new Event("input", { bubbles: true }));
      node.dispatchEvent(new Event("change", { bubbles: true }));
    },
    el as unknown as HTMLInputElement,
    value
  );
}

/**
 * The next `<input type=file>.click()` in this window receives `file` as if
 * the user picked it in the OS dialog, which WebDriver cannot drive: the
 * page's own change handler then runs on it.
 */
export async function pickNextFile(
  b: Browser,
  name: string,
  mime: string,
  base64: string
): Promise<void> {
  await b.execute(
    (n: string, m: string, data: string) => {
      const proto = HTMLInputElement.prototype;
      const original = proto.click;
      proto.click = function (this: HTMLInputElement) {
        if (this.type !== "file") return original.call(this);
        proto.click = original;
        const bytes = Uint8Array.from(atob(data), (c) => c.charCodeAt(0));
        const dt = new DataTransfer();
        dt.items.add(new File([bytes], n, { type: m }));
        this.files = dt.files;
        this.dispatchEvent(new Event("change", { bubbles: true }));
      };
    },
    name,
    mime,
    base64
  );
}

/**
 * Wait until the stored preference `key` reads `value`. A `<select>` shows
 * the choice at once, but `handleSaveSettings` (settings.actions.ts:30)
 * first awaits `get_preferences` and only then sends `set_preferences`:
 * closing Settings before that kills the save (ST8). The read is started
 * by one script and collected by later ones (async scripts timed out).
 */
export async function waitStored(b: Browser, key: string, value: unknown): Promise<void> {
  await waitUntil(
    async () => {
      const got = await b.execute((k: string) => {
        const w = window as unknown as {
          __walkPref?: unknown;
          __TAURI_INTERNALS__: { invoke(cmd: string): Promise<Record<string, unknown>> };
        };
        const prev = w.__walkPref;
        w.__TAURI_INTERNALS__.invoke("get_preferences").then((p) => {
          w.__walkPref = p[k];
        });
        return prev;
      }, key);
      return got === value;
    },
    WAIT_MS,
    `stored ${key} never read ${String(value)}`
  );
}

/** Open the Add Friend modal from the buddy list (left open when already shown). */
export async function openAddFriend(b: Browser): Promise<void> {
  if (!(await present(b, ".form-tabs-equal")) && (await underTree(b))) {
    // The pack's Add Friends button follows the Host's AddFriend
    // capability; the first menu's "Add Friend…" is always there.
    await menu(b, "Rekindle", "Add Friend…");
    await shown(b, ".form-tabs-equal");
  } else if (!(await present(b, ".form-tabs-equal"))) {
    // The bar shows Add Friend on the Friends tab only (BottomActionBar.tsx:
    // 34-44); the community rows leave the Communities tab active (B57's
    // failure in walk 3).
    await (await shown(b, '.buddy-tab[title^="Friends"]')).click();
    await (await shown(b, '[aria-label="Add Friend"]')).click();
    await shown(b, ".form-tabs-equal");
  }
}

/** Submit an invite in the open Join Community modal (JoinCommunityModal.tsx). */
export async function submitJoin(b: Browser, link: string, passphrase: string): Promise<void> {
  await typeInto(await shown(b, 'input[placeholder="rekindle://invite/..."]'), link);
  await (await b.$('.modal-container button[type="submit"]')).click();
  await resolveIntent(b, { passphrase, appearMs: 3000 });
  // A refused join keeps the modal open with the Host's reason in
  // `.form-error` (SimpleInputModal.tsx:47-49, lifecycle.ts:60-68): report it.
  let refused = "";
  await waitUntil(
    async () => {
      const err = await b.$(".modal-container .form-error");
      if ((await err.isExisting()) && (await err.isDisplayed())) refused = await err.getText();
      return refused !== "" || !(await present(b, 'input[placeholder="rekindle://invite/..."]'));
    },
    NET_WAIT_MS,
    'input[placeholder="rekindle://invite/..."] still displayed after the join, with no error'
  );
  if (refused) throw new Error(`join refused: ${refused}`);
}
