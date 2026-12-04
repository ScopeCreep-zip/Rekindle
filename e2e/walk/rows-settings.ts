// Plan E7.13: the Settings rows (ST*; the Appearance skin rows are in
// rows-settings-skins.ts) of
// .claude/plans/standards-remediation/evidence/app-journeys-2026-11-17.md,
// walked by the identity rows.ts created. Selectors come from
// windows/SettingsWindow.tsx and windows/settings/*.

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
import {
  chooseSetting,
  closeSettings,
  flipPersisted,
  inBuddy,
  openSettings,
  optionBox,
  pickNextFile,
  settingOptions,
  settingShown,
  setValue,
  waitStored,
} from "./nav.ts";
import type { Row } from "./rows.ts";
import { SETTINGS_SKIN_ROWS } from "./rows-settings-skins.ts";

/** A 1x1 PNG (the avatar upload's input accepts png/jpeg/gif up to 256 KB). */
const PNG_1X1 =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

const TABS = [
  "Profile",
  "Application",
  "Appearance",
  "Notifications",
  "Audio",
  "Video",
  "Privacy",
  "Devices",
  "Mobile",
  "About",
];

function flipRow(id: string, tab: string, text: string): Row {
  return {
    id,
    title: `Settings > ${tab}: ${text}`,
    async run({ b, s, shot }) {
      await openSettings(b, tab);
      const note = await flipPersisted(b, tab, text, s.passphrase);
      await shot();
      await closeSettings(b);
      return note;
    },
  };
}

export const SETTINGS_ROWS: Row[] = [
  {
    id: "ST1",
    title: "Switch tabs",
    async run({ b, shot }) {
      await openSettings(b, "Profile");
      for (const tab of TABS) {
        await (await byText(b, ".form-tab", tab)).click();
        await waitUntil(
          async () => (await (await b.$(".form-tab-active")).getText()).trim() === tab,
          WAIT_MS,
          `${tab} did not activate`
        );
      }
      await shot();
      await closeSettings(b);
      return `activated ${TABS.length} tabs in turn`;
    },
  },
  {
    id: "ST2",
    title: "Profile: upload avatar",
    async run({ b, s, shot }) {
      await openSettings(b, "Profile");
      const before = await (await shown(b, ".avatar-upload-section")).getHTML();
      await pickNextFile(b, "walk.png", "image/png", PNG_1X1);
      await (await b.$(".avatar-upload-btn")).click();
      await resolveIntent(b, { passphrase: s.passphrase, appearMs: 1500 });
      await waitUntil(
        async () => (await (await b.$(".avatar-upload-section")).getHTML()) !== before,
        NET_WAIT_MS,
        "avatar did not change"
      );
      await shot();
      await closeSettings(b);
      return "file chosen by stubbing the OS picker's input (WebDriver cannot drive the native dialog)";
    },
  },
  {
    id: "ST3",
    title: "Profile: save name (Enter)",
    async run({ b, s, shot }) {
      await openSettings(b, "Profile");
      const next = `${s.displayName}-st`;
      const input = await shown(
        b,
        '.settings-content input.form-input[type="text"]:not([placeholder])'
      );
      await input.click();
      await input.clearValue();
      await input.addValue(next);
      await b.keys("Enter");
      await resolveIntent(b, { passphrase: s.passphrase, appearMs: 1500 });
      await shot();
      await closeSettings(b);
      await waitUntil(
        async () => (await (await b.$(".identity-bar-name")).getText()).includes(next),
        NET_WAIT_MS,
        "buddy list did not show the new name"
      );
      s.displayName = next;
      return `buddy list shows ${next}`;
    },
  },
  {
    id: "ST4",
    title: "Profile: save status message (button)",
    async run({ b, s, shot }) {
      await openSettings(b, "Profile");
      const msg = "set from settings";
      const input = await shown(b, `input[placeholder="What's on your mind?"]`);
      await input.click();
      await input.clearValue();
      await input.addValue(msg);
      // The second Save on the tab (ProfileTab.tsx:94) is the status message's.
      const saves = await b.$$(".settings-content .form-field-row button.form-btn-primary");
      await saves[1].click();
      await resolveIntent(b, { passphrase: s.passphrase, appearMs: 1500 });
      await shot();
      await closeSettings(b);
      await waitUntil(
        async () => (await (await b.$(".identity-bar-status-msg")).getText()).includes(msg),
        NET_WAIT_MS,
        "buddy list did not show the message"
      );
      return "buddy list shows the message";
    },
  },
  {
    id: "ST5",
    title: "Application: auto-start",
    async run() {
      throw new Skip(
        "writes the OS login items (commands/settings.rs:62 apply_auto_start), outside the walk's temp root"
      );
    },
  },
  flipRow("ST6", "Application", "Start Minimized"),
  // E7.2 (`904f2ca7`) split detection (Application) from showing the game
  // to friends (Privacy, "Show friends the game I'm playing").
  flipRow("ST7", "Application", "Detect running games"),
  {
    id: "ST8",
    title: "Application: auto-away minutes",
    async run({ b, shot }) {
      await openSettings(b, "Application");
      await chooseSetting(b, "settings-auto-away-label", "15 minutes");
      await waitStored(b, "autoAwayMinutes", 15);
      await closeSettings(b);
      await openSettings(b, "Application");
      const v = await settingShown(b, "settings-auto-away-label");
      await shot();
      if (v !== "15 minutes") throw new Error(`auto-away read back ${v}`);
      await chooseSetting(b, "settings-auto-away-label", "Disabled");
      await waitStored(b, "autoAwayMinutes", 0);
      await closeSettings(b);
      return "15 minutes kept after reopen; set back to Disabled";
    },
  },
  ...SETTINGS_SKIN_ROWS,
  flipRow("ST14", "Notifications", "Enable Notifications"),
  flipRow("ST15", "Notifications", "Sound Effects"),
  flipRow("ST16", "Notifications", "Play ringtone on incoming calls"),
  {
    id: "ST17",
    title: "Notifications: volume slider",
    async run({ b, shot }) {
      await openSettings(b, "Notifications");
      await setValue(b, '.settings-content input[type="range"]', "0.35");
      await byText(b, "label.settings-option", "35%");
      await closeSettings(b);
      await openSettings(b, "Notifications");
      await byText(b, "label.settings-option", "35%", WAIT_MS);
      await shot();
      await closeSettings(b);
      return "35% kept after reopen";
    },
  },
  flipRow("ST18", "Notifications", "Suppress message notifications while in a call"),
  {
    id: "ST19",
    title: 'Notifications: "Notifications show"',
    async run({ b, shot }) {
      await openSettings(b, "Notifications");
      // "Notifications show" (NotificationsTab.tsx), a Settings select (ST1).
      const sel = "settings-notification-content-label";
      const nameOnly = "Name only (sender or channel, no text)";
      await chooseSetting(b, sel, nameOnly);
      await waitStored(b, "notificationContent", "nameOnly");
      await closeSettings(b);
      await openSettings(b, "Notifications");
      const v = await settingShown(b, sel);
      await shot();
      if (v !== nameOnly) throw new Error(`read back ${v}`);
      await chooseSetting(b, sel, "Name and message");
      await waitStored(b, "notificationContent", "nameAndMessage");
      await closeSettings(b);
      return "Name only kept after reopen; set back";
    },
  },
  flipRow("ST20", "Notifications", "Suppress all notifications"),
  flipRow("ST21", "Notifications", "Generate previews"),
  {
    id: "ST22",
    title: "Quiet hours: enable, start, end",
    async run({ b, s, shot }) {
      await openSettings(b, "Notifications");
      const box = await optionBox(b, "Enable quiet hours");
      // Enabled once the stored hours have loaded (NotificationsTab.tsx).
      await box.waitForEnabled({ timeout: WAIT_MS, timeoutMsg: "quiet-hours box stayed disabled" });
      if (!(await box.isSelected())) await box.click();
      await resolveIntent(b, { passphrase: s.passphrase, appearMs: 1500 });
      const nums = 'input.form-input[type="number"]';
      // Read the page itself, not a driver element: `waitUntil` turns a
      // thrown lookup into `false`, so the old wait said "stayed disabled"
      // for any failure, while walk 8's ST22.png shows the box ticked and
      // the field enabled. A timeout now names what the page held.
      let seen = "not read";
      await waitUntil(
        async () => {
          seen = await b.execute((sel: string) => {
            const box = Array.from(document.querySelectorAll("label.settings-option"))
              .find((l) => l.textContent?.includes("Enable quiet hours"))
              ?.querySelector<HTMLInputElement>("input[type=checkbox]");
            const field = document.querySelector<HTMLInputElement>(sel);
            const boxState = box
              ? `${box.disabled ? "disabled," : ""}${box.checked ? "ticked" : "clear"}`
              : "missing";
            const fieldState = field ? (field.disabled ? "disabled" : "enabled") : "missing";
            return `box=${boxState} start=${fieldState}`;
          }, nums);
          return seen.endsWith("start=enabled");
        },
        WAIT_MS,
        "start hour not enabled"
      ).catch((e: Error) => {
        throw new Error(`${e.message} (${seen})`);
      });
      const [start, end] = await b.$$(nums);
      for (const [el, v] of [
        [start, "22"],
        [end, "7"],
      ] as const) {
        await b.execute(
          (n: HTMLInputElement, x: string) => {
            n.value = x;
            n.dispatchEvent(new Event("change", { bubbles: true }));
          },
          el as unknown as HTMLInputElement,
          v
        );
        await resolveIntent(b, { passphrase: s.passphrase, appearMs: 1500 });
      }
      await closeSettings(b);
      await openSettings(b, "Notifications");
      // The unloaded defaults (off, 22-7) are what the row writes, so read
      // back only once the stored values have loaded (the box is enabled
      // then, NotificationsTab.tsx `qhLoaded`).
      const box2 = await optionBox(b, "Enable quiet hours");
      await box2.waitForEnabled({
        timeout: WAIT_MS,
        timeoutMsg: "quiet-hours box stayed disabled on reopen",
      });
      const [s2, e2] = await b.$$(nums);
      const got = `${await s2.getValue()}-${await e2.getValue()}`;
      const on = await box2.isSelected();
      await shot();
      await closeSettings(b);
      if (!on || got !== "22-7") throw new Error(`read back enabled=${on} hours=${got}`);
      return "enabled 22-7, kept after reopen (timezone left at its default)";
    },
  },
  {
    id: "ST23",
    title: "Audio: input device",
    async run() {
      throw new Skip("[MIC]: opening an input device needs the microphone");
    },
  },
  {
    id: "ST24",
    title: "Audio: input channels",
    async run({ b, shot }) {
      await openSettings(b, "Audio");
      await sleepFor(1500);
      if (!(await present(b, ".settings-content label.settings-option input[type=checkbox]"))) {
        await shot();
        await closeSettings(b);
        throw new Skip(
          "no input channel boxes: the default input reports one channel or none (AudioTab.tsx:95)"
        );
      }
      // A device lists one box per channel (AudioTab.tsx:95-104): a
      // 2-channel Linux mic shows "Input 1" and "Input 2", so pick the
      // channel this row means by its name.
      const box = await optionBox(b, "Input 1");
      const before = await box.isSelected();
      await box.click();
      await waitUntil(
        async () => (await box.isSelected()) !== before,
        WAIT_MS,
        "input channel did not flip"
      );
      await shot();
      await box.click();
      await closeSettings(b);
      return "flipped Input 1 and back";
    },
  },
  {
    id: "ST25",
    title: "Audio: output device",
    async run({ b, shot }) {
      await openSettings(b, "Audio");
      await sleepFor(1500);
      // The output device is a Settings select (AudioTab.tsx, plan ST1).
      const out = "settings-output-device-label";
      const values = await settingOptions(b, out);
      await shot();
      if (values.length < 2) {
        await closeSettings(b);
        throw new Skip(`output select lists ${values.length} option(s); nothing to change to`);
      }
      const before = await settingShown(b, out);
      const next = values.find((v) => v !== before) ?? "";
      await chooseSetting(b, out, next);
      await closeSettings(b);
      await openSettings(b, "Audio");
      await sleepFor(1500);
      const got = await settingShown(b, out);
      await closeSettings(b);
      if (got !== next) throw new Error(`output read back "${got}", chose "${next}"`);
      return `output ${before || "(default)"} -> ${next}, kept after reopen`;
    },
  },
  {
    id: "ST26",
    title: "Video: camera select",
    async run() {
      throw new Skip("[CAM]");
    },
  },
  {
    id: "ST27",
    title: "Video: refresh cameras",
    async run() {
      throw new Skip("[CAM]: getUserMedia");
    },
  },
  flipRow("ST28", "Privacy", "Read receipts"),
  {
    id: "ST29",
    title: "Privacy: unblock user",
    async run({ b, shot }) {
      await openSettings(b, "Privacy");
      await byText(b, ".settings-hint", "No blocked users.");
      await shot();
      await closeSettings(b);
      throw new Skip("no blocked user without a peer; the list shows No blocked users.");
    },
  },
  flipRow("ST30", "Privacy", "Auto-volunteer"),
  {
    id: "ST31",
    title: "Relay: revoke",
    async run() {
      throw new Skip(
        "[PEER]: revoke lists only friends this identity relays for (RelaySettingsSection.tsx:68)"
      );
    },
  },
  {
    id: "ST33",
    title: "Devices: list",
    async run({ b, shot }) {
      await openSettings(b, "Devices");
      await byText(b, ".settings-hint", "No paired devices yet.", NET_WAIT_MS);
      await shot();
      await closeSettings(b);
      return "No paired devices yet.";
    },
  },
  {
    id: "ST34",
    title: "Add device: generate QR (and ST35 copy URI)",
    async run({ b, s, shot }) {
      await openSettings(b, "Devices");
      await (await byText(b, ".settings-button-row .form-btn-primary", "Add a device")).click();
      await (await shown(b, ".add-device-stage .sec-btn-commit")).click();
      await resolveIntent(b, { passphrase: s.passphrase, appearMs: 3000 });
      await shown(b, '[aria-label="Pairing QR code"]', NET_WAIT_MS);
      const code = await (await shown(b, ".sec-pairing-code")).getText();
      await shot();
      await closeSettings(b);
      return `QR shown with a ${code.trim().split(/\s+/).length}-word code`;
    },
  },
  {
    id: "ST41",
    title: "About: check for updates",
    async run({ b, shot }) {
      await openSettings(b, "About");
      await (await byText(b, ".update-check-row button", "Check for Updates")).click();
      const status = await shown(b, ".update-status, .update-status-available", NET_WAIT_MS);
      const text = await status.getText();
      await shot();
      await closeSettings(b);
      await inBuddy(b);
      return text;
    },
  },
];

function sleepFor(ms: number): Promise<void> {
  return new Promise((r) => setTimeout(r, ms));
}
