// Plan E7.13: the Settings window's Appearance (skin) rows of
// .claude/plans/standards-remediation/evidence/app-journeys-2026-11-17.md,
// split from rows-settings.ts by topic; SETTINGS_ROWS walks them in place.
// Selectors come from windows/settings/*.

import { readFileSync } from "node:fs";
import type { Browser } from "webdriverio";
import {
  byText,
  NET_WAIT_MS,
  present,
  resolveIntent,
  Skip,
  shown,
  WAIT_MS,
  waitUntil,
} from "./helpers.ts";
import { closeSettings, openSettings, pickNextFile } from "./nav.ts";
import type { Row } from "./rows.ts";

const ONE_SKIN =
  "one skin listed (Symbiosis: shown and the login skin); a second needs an imported skin package (ST11/ST12)";

/**
 * The first listed skin that is not the one shown, by its name, and its
 * radio; null when only one skin is listed.
 */
async function otherSkin(
  b: Browser
): Promise<{ name: string; radio: Awaited<ReturnType<Browser["$"]>> } | null> {
  for (const row of await b.$$(".skin-row:not(.skin-row-shown)")) {
    const name = (await (await row.$(".skin-name")).getText()).trim();
    if (name) return { name, radio: await row.$("input[type=radio]") };
  }
  return null;
}

/**
 * What the Appearance tab shows when the trial prompt never does: the
 * shown skin, the checked radio and any refusal (AppearanceTab.tsx:164).
 */
async function skinProbe(b: Browser): Promise<string> {
  return b.execute(() => {
    const shownName = document.querySelector(".skin-row-shown .skin-name")?.textContent?.trim();
    const checked = (
      document.querySelector(".skin-row input[type=radio]:checked") as HTMLElement | null
    )
      ?.closest(".skin-row")
      ?.querySelector(".skin-name")
      ?.textContent?.trim();
    const refusal = document.querySelector(".skin-error")?.textContent?.trim();
    const review = !!document.querySelector(".intent-dialog-actions");
    return `shown=${shownName}; checked=${checked}; refusal=${refusal ?? "none"}; review open=${review}`;
  });
}

const ONYX = new URL("../../crates/rekindle-skin/builtin/onyx.rkskin", import.meta.url);

type Radio = Awaited<ReturnType<Browser["$"]>>;

/** The name of the skin every window shows now. */
async function shownSkin(b: Browser): Promise<string> {
  return (await (await b.$(".skin-row-shown .skin-name")).getText()).trim();
}

/** Whether a row offers Remove, i.e. holds an imported (library) skin. */
async function offersRemove(row: Radio): Promise<boolean> {
  for (const action of await row.$$(".skin-action")) {
    if ((await action.getText()).trim() === "Remove") return true;
  }
  return false;
}

/** The radio of the built-in skin named `name`. */
async function rowRadio(b: Browser, name: string): Promise<Radio> {
  for (const row of await b.$$(".skin-row")) {
    if (
      (await (await row.$(".skin-name")).getText()).trim() === name &&
      !(await offersRemove(row))
    ) {
      return row.$("input[type=radio]");
    }
  }
  throw new Error(`no built-in skin named ${name}`);
}

/** The "Use as login skin" button of the built-in named `name`, if shown. */
async function loginButton(b: Browser, name: string): Promise<Radio | null> {
  for (const row of await b.$$(".skin-row")) {
    if ((await (await row.$(".skin-name")).getText()).trim() !== name || (await offersRemove(row)))
      continue;
    for (const action of await row.$$(".skin-action")) {
      if ((await action.getText()).trim() === "Use as login skin") return action;
    }
  }
  return null;
}

/** The radio of the imported skin, or null when none is listed. */
async function importedRadio(b: Browser): Promise<Radio | null> {
  for (const row of await b.$$(".skin-row")) {
    if (await offersRemove(row)) return row.$("input[type=radio]");
  }
  return null;
}

/** Whether the shown skin is the imported one. */
async function importedShown(b: Browser): Promise<boolean> {
  const row = await b.$(".skin-row-shown");
  return (await row.isExisting()) && (await offersRemove(row));
}

/** The Appearance tab's skin rows (ST9, ST13, ST10, ST11, ST12), in walk order. */
export const SETTINGS_SKIN_ROWS: Row[] = [
  {
    id: "ST9",
    title: "Appearance: a built-in skin is chosen at once",
    async run({ b, s, shot }) {
      // Only a non-built-in skin goes on trial (plan E7.7.2 "Apply";
      // host/skin/mod.rs select); walk 22's probe after choosing the
      // built-in Xfire read "shown=Xfire; checked=Xfire; refusal=none".
      await openSettings(b, "Appearance");
      await shown(b, ".skin-row", NET_WAIT_MS);
      const first = await (await b.$(".skin-row-shown .skin-name")).getText();
      const other = await otherSkin(b);
      if (!other) {
        await shot();
        await closeSettings(b);
        throw new Skip(ONE_SKIN);
      }
      await other.radio.click();
      await resolveIntent(b, { passphrase: s.passphrase, appearMs: 1500 });
      await waitUntil(
        async () => (await shownSkin(b)) === other.name,
        WAIT_MS,
        `${other.name} not shown`
      );
      if (await present(b, ".skin-trial"))
        throw new Error(`a built-in went on trial (${await skinProbe(b)})`);
      await closeSettings(b);
      await openSettings(b, "Appearance");
      await waitUntil(
        async () => (await shownSkin(b)) === other.name,
        WAIT_MS,
        `${other.name} not kept after reopen`
      );
      await shot();
      await (await rowRadio(b, first)).click();
      await resolveIntent(b, { passphrase: s.passphrase, appearMs: 1500 });
      await waitUntil(
        async () => (await shownSkin(b)) === first,
        WAIT_MS,
        `${first} not shown again`
      );
      await closeSettings(b);
      return `${other.name} stored at once with no trial, kept after reopen; set back to ${first}`;
    },
  },
  {
    id: "ST13",
    title: "Appearance: an imported skin's trial (Revert, then Keep)",
    async run({ b, s, shot }) {
      await openSettings(b, "Appearance");
      await shown(b, ".skin-row", NET_WAIT_MS);
      const kept = await shownSkin(b);
      // A real package: the Onyx built-in's bytes, imported as a library
      // skin (pkg:<hash>), whose row offers Remove (AppearanceTab.tsx).
      await pickNextFile(
        b,
        "walk-onyx.rkskin",
        "application/zip",
        readFileSync(ONYX).toString("base64")
      );
      await (await byText(b, ".skin-import button", "Import skin")).click();
      if ((await resolveIntent(b, { passphrase: s.passphrase })) !== "committed")
        throw new Error("import showed no review");
      const trialOf = async (answer: string): Promise<void> => {
        await waitUntil(
          async () => (await importedRadio(b)) !== null,
          NET_WAIT_MS,
          "no imported skin listed"
        );
        const radio = await importedRadio(b);
        if (!radio) throw new Error("the imported skin left the list");
        await radio.click();
        await resolveIntent(b, { passphrase: s.passphrase, appearMs: 1500 });
        await shown(b, ".skin-trial", NET_WAIT_MS).catch(async (e: Error) => {
          throw new Error(`${e.message} after choosing the imported skin (${await skinProbe(b)})`);
        });
        await (await b.$(`.skin-trial ${answer}`)).click();
        await waitUntil(
          async () => !(await present(b, ".skin-trial")),
          NET_WAIT_MS,
          "trial prompt stayed after the answer"
        );
      };
      await trialOf(".sec-btn-secondary");
      await waitUntil(
        async () => (await shownSkin(b)) === kept,
        WAIT_MS,
        "Revert did not restore the skin"
      );
      await trialOf(".sec-btn-commit");
      await waitUntil(
        async () => await importedShown(b),
        WAIT_MS,
        "Keep did not keep the imported skin"
      );
      await shot();
      await (await rowRadio(b, kept)).click();
      await resolveIntent(b, { passphrase: s.passphrase, appearMs: 1500 });
      await waitUntil(
        async () => (await shownSkin(b)) === kept,
        WAIT_MS,
        `${kept} not shown again`
      );
      await closeSettings(b);
      return `Revert restored ${kept}; Keep kept the imported skin; set back to ${kept}`;
    },
  },
  {
    id: "ST10",
    title: "Appearance: set login skin",
    async run({ b, s, shot }) {
      await openSettings(b, "Appearance");
      await shown(b, ".skin-row", NET_WAIT_MS);
      if (!(await present(b, ".skin-action"))) {
        await shot();
        await closeSettings(b);
        throw new Skip(ONE_SKIN);
      }
      // The skin it means, by name: the first built-in that is not the
      // login skin now (an imported copy of a built-in shares its name,
      // ST13, so a row is a built-in by offering no Remove).
      const name = await b.execute(() => {
        const row = Array.from(document.querySelectorAll(".skin-row")).find((r) => {
          const acts = Array.from(r.querySelectorAll(".skin-action")).map((x) =>
            x.textContent?.trim()
          );
          return acts.includes("Use as login skin") && !acts.includes("Remove");
        });
        return row?.querySelector(".skin-name")?.textContent?.trim() ?? "";
      });
      if (!name) throw new Error("no built-in offers Use as login skin");
      const use = await loginButton(b, name);
      if (!use) throw new Error(`${name}: no Use as login skin button`);
      await use.click();
      await resolveIntent(b, { passphrase: s.passphrase, appearMs: 1500 });
      // The badge's row read in the page: webdriverio cannot walk up from an
      // element (`parentElement()` threw "Can't call $ on parent element",
      // walk 24), so the old read never matched.
      const badged = (): Promise<string> =>
        b.execute(
          () =>
            document
              .querySelector(".skin-badge")
              ?.closest(".skin-row")
              ?.querySelector(".skin-name")
              ?.textContent?.trim() ?? ""
        );
      await waitUntil(
        async () => (await badged()) === name,
        WAIT_MS,
        "Login skin badge did not move"
      ).catch(async (e: Error) => {
        throw new Error(
          `${e.message}: clicked ${name}; badge on "${await badged()}"; ${await skinProbe(b)}`
        );
      });
      await shot();
      await closeSettings(b);
      return `login skin badge on ${name}`;
    },
  },
  {
    id: "ST11",
    title: "Appearance: remove skin",
    async run() {
      throw new Skip(
        "Remove shows only for an imported skin (AppearanceTab.tsx:102); ST12 has no valid skin package to import"
      );
    },
  },
  {
    id: "ST12",
    title: "Appearance: import skin (a non-skin file is refused)",
    async run({ b, s, shot }) {
      await openSettings(b, "Appearance");
      await shown(b, ".skin-row", NET_WAIT_MS);
      await pickNextFile(b, "not-a-skin.zip", "application/zip", btoa("not a skin"));
      await (await byText(b, ".skin-import button", "Import skin")).click();
      // ImportSkin is TrustChanging (intent/kind.rs:438): the Host holds the
      // review first and checks the package after the commit
      // (host/skin_tests.rs:96, review then the helper's 400).
      if ((await resolveIntent(b, { passphrase: s.passphrase })) !== "committed")
        throw new Error("import showed no review");
      const err = await shown(b, ".skin-error", NET_WAIT_MS);
      const text = await err.getText();
      await shot();
      await closeSettings(b);
      // The helper's check must be what refused it (walk 6 read "helper
      // could not start" here before the walk built the helper).
      if (text.includes("could not start"))
        throw new Error(`the helper did not run: ${text.slice(0, 160)}`);
      return `refused: ${text.slice(0, 120)}`;
    },
  },
];
