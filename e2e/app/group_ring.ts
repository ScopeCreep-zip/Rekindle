// A held group ring as the real app shows it (defect 156, ADR 0026): the
// served group call control, and the ring events each window was handed,
// counted where the native channel delivers them. Shared by the device and
// cross-device group call specs.

import type { Browser } from "webdriverio";
import { NET_WAIT_MS, shown } from "../walk/helpers.ts";

export async function endCall(browser: Browser, callId: string): Promise<void> {
  await browser.execute(async (id: string) => {
    const { invoke } = (
      window as unknown as {
        __TAURI_INTERNALS__: { invoke(cmd: string, args: unknown): Promise<unknown> };
      }
    ).__TAURI_INTERNALS__;
    await invoke("end_group_call", { callId: id, reason: null });
  }, callId);
}

const groupCallAction = {
  start: '[data-skin-action="hostVoiceChat"], [data-skin-action="hostGroupVoiceChat"]',
  cancel: '[data-skin-action="cancelVoiceChat"], [data-skin-action="endVoiceChat"]',
} as const;

export function groupCallButton(browser: Browser, state: keyof typeof groupCallAction) {
  return shown(
    browser,
    `button[data-chat-call="${state}"]:not([aria-disabled="true"]), ` +
      `[role="button"]:is(${groupCallAction[state]}):not([aria-disabled="true"])`,
    NET_WAIT_MS
  );
}

type RingCounts = { incoming: number; confirmed: number[]; notReached: number[] };

/** Observe the native channel's messages before the call UI handles them. */
export async function observeRingEvents(browser: Browser): Promise<void> {
  await browser.execute(() => {
    type RingEvent = { callId: string; legOrdinal?: number };
    type Message = {
      message?: {
        channel?: string;
        payload?: { call?: Record<string, RingEvent | undefined> };
      };
    };
    const page = window as unknown as {
      ringObserverInstalled?: boolean;
      __TAURI_INTERNALS__: { callbacks: Map<number, (data: Message) => unknown> };
    };
    if (page.ringObserverInstalled) return;
    page.ringObserverInstalled = true;
    const callbacks = page.__TAURI_INTERNALS__.callbacks;
    const register = callbacks.set.bind(callbacks);
    const observe = (receive: (data: Message) => unknown) => (data: Message) => {
      const envelope = data?.message;
      const call = envelope?.channel === "chat-event" ? envelope.payload?.call : undefined;
      const incoming = call?.incoming;
      const confirmed = call?.groupRingConfirmed;
      const missed = call?.groupRingNotReached;
      const callId = incoming?.callId ?? confirmed?.callId ?? missed?.callId;
      if (callId) {
        const key = `wdio.ring.events.${callId}`;
        const counts = JSON.parse(sessionStorage.getItem(key) ?? "null") ?? {
          incoming: 0,
          confirmed: [],
          notReached: [],
        };
        if (incoming) counts.incoming += 1;
        if (confirmed) counts.confirmed.push(confirmed.legOrdinal);
        if (missed) counts.notReached.push(missed.legOrdinal);
        sessionStorage.setItem(key, JSON.stringify(counts));
      }
      return receive(data);
    };
    for (const [id, receive] of callbacks) register(id, observe(receive));
    callbacks.set = (id, receive) => register(id, observe(receive));
  });
}

export async function ringCounts(browser: Browser, callId: string): Promise<RingCounts> {
  const counts = (await browser.execute((id: string) => {
    const value = sessionStorage.getItem(`wdio.ring.events.${id}`);
    return value === null ? { incoming: 0, confirmed: [], notReached: [] } : JSON.parse(value);
  }, callId)) as RingCounts;
  counts.confirmed.sort((a, b) => a - b);
  counts.notReached.sort((a, b) => a - b);
  return counts;
}

export async function nativeRingCounts(
  browser: Browser,
  label: string,
  call: string
): Promise<RingCounts> {
  const { port, headers: driverHeaders } = browser.options;
  if (!port) throw new Error("the WebDriver session has no port");
  const headers = new Headers(driverHeaders);
  headers.set("Content-Type", "application/json");
  const response = await fetch(`http://127.0.0.1:${port}/wdio/ring-events`, {
    method: "POST",
    headers,
    body: JSON.stringify({ label, call }),
  });
  if (!response.ok) throw new Error(`native ring count failed with HTTP ${response.status}`);
  const { Ok } = (await response.json()) as { Ok?: { data: RingCounts } };
  if (!Ok) throw new Error("native ring count unavailable");
  return Ok.data;
}
