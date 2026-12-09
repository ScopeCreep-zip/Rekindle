import { readFileSync } from "node:fs";
import { browser } from "@wdio/globals";
import { byText, NET_WAIT_MS, press, shown, switchTo, waitUntil } from "../walk/helpers.ts";
import { BUDDY, SETTINGS } from "../walk/nav.ts";
import { windowKind } from "./skin-art.ts";

/** The document window kinds used by the Host's skin stylesheet selectors. */
export function appWindowKinds(): string[] {
  const source = readFileSync(new URL("../../src/utils/window_kind.ts", import.meta.url), "utf8");
  const type = /export type WindowKind\s*=([^;]+);/.exec(source)?.[1] ?? "";
  const kinds = Array.from(type.matchAll(/"([^"]+)"/g), (m) => m[1]);
  if (!kinds.length) throw new Error("WindowKind declares no webview kinds");
  return kinds;
}

/** The same shell commands used to open these auxiliary windows from the app. */
function invoke(command: string, args: Record<string, unknown>): Promise<unknown> {
  return browser.execute(
    (cmd, parameters) =>
      (
        window as unknown as {
          __TAURI_INTERNALS__: { invoke(name: string, args: unknown): Promise<unknown> };
        }
      ).__TAURI_INTERNALS__.invoke(cmd, parameters),
    command,
    args
  );
}

/** Find a newly opened window by the kind its mounted webview reports. */
export async function reachWindow(kind: string, before: string[]): Promise<string> {
  let handle = "";
  await waitUntil(
    async () => {
      for (const candidate of await browser.getWindowHandles()) {
        if (before.includes(candidate)) continue;
        await browser.switchToWindow(candidate);
        if ((await windowKind()) === kind) {
          handle = candidate;
          return true;
        }
      }
      return false;
    },
    NET_WAIT_MS,
    `no mounted ${kind} window`
  );
  return handle;
}

export async function openAuxiliaryWindows(publicKey: string): Promise<void> {
  await switchTo(browser, BUDDY);
  let before = await browser.getWindowHandles();
  await invoke("open_profile_window", { publicKey });
  await reachWindow("profile", before);
  await shown(browser, ".profile-actions");

  await switchTo(browser, BUDDY);
  before = await browser.getWindowHandles();
  await invoke("open_community_window", { communityId: null, channel: null });
  await reachWindow("community-browser", before);

  await switchTo(browser, SETTINGS);
  before = await browser.getWindowHandles();
  await press(browser, await byText(browser, "button", "Edit a skin…"));
  await reachWindow("skin-editor", before);
  await shown(browser, ".skin-editor", NET_WAIT_MS);
}

/** Start the real outgoing call, inspect its dedicated window, then end it. */
export async function withCallWindow(
  publicKey: string,
  inspect: () => Promise<void>
): Promise<void> {
  await switchTo(browser, BUDDY);
  const before = await browser.getWindowHandles();
  const callId = await invoke("start_dm_call", { peerPublicKey: publicKey, video: false });
  if (typeof callId !== "string" || !callId) throw new Error("start_dm_call returned no call id");
  try {
    await invoke("open_call_window", { callId });
    await reachWindow("call", before);
    await shown(browser, ".active-call-panel-header", NET_WAIT_MS);
    await inspect();
  } finally {
    await switchTo(browser, BUDDY);
    await invoke("end_dm_call", { callId, reason: null });
  }
}

/** Read the native caption through the test driver's authenticated loopback route. */
export async function nativeCaptionFindings(): Promise<string[]> {
  const { port, headers: driverHeaders } = browser.options;
  if (!port) throw new Error("the WebDriver session has no port");
  const headers = new Headers(driverHeaders);
  headers.set("Content-Type", "application/json");
  const response = await fetch(`http://127.0.0.1:${port}/wdio/native-caption`, {
    method: "POST",
    headers,
    body: JSON.stringify({ label: await browser.getWindowHandle() }),
  });
  if (!response.ok) throw new Error(`native caption probe failed with HTTP ${response.status}`);
  const legacy: unknown = await response.json();
  if (typeof legacy !== "boolean") throw new Error("unexpected native caption probe result");
  return legacy ? ["native caption contains the legacy product name"] : [];
}
