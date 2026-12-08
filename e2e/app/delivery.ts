// Plan E7.14: what a sender's own DM row and a buddy list show, read in
// the page, for the friend-dm and friend-removal specs (peers and cross).

import { expect } from "@wdio/globals";
import type { Browser } from "webdriverio";
import { type User, acceptRequest, friendCode, friendRow, friendsView, pendingRequest, requestFriend } from "./journeys.ts";
import { NET_WAIT_MS, waitUntil } from "../walk/helpers.ts";
import { inBuddy } from "../walk/nav.ts";

/**
 * The sender's own row for `text` (plan E6.11: the Host's committed row, no
 * optimistic copy): exactly one in `b`'s open chat, and its clock reaches
 * Delivered (or Read) once the peer's receipt lands.
 */
export async function ownRowDelivered(b: Browser, text: string): Promise<void> {
  let seen = "";
  // Every state the row takes, in order, recorded in the page by a
  // MutationObserver (a poll misses a brief state): a timeout says what the
  // row did ("reached delivered, then reverted to sent"), not only where it
  // ended.
  const key = text.slice(0, 40);
  await b.execute((t: string) => {
    const w = window as unknown as { __ownStates?: Record<string, string[]> };
    w.__ownStates ??= {};
    const log: string[] = [];
    w.__ownStates[t] = log;
    const note = (): void => {
      const row = Array.from(document.querySelectorAll(".chat-message")).find((m) => (m.textContent ?? "").includes(t));
      const cls = row?.querySelector(".message-status")?.getAttribute("class") ?? "";
      const state = row ? (/message-status-([a-z_]+)/.exec(cls)?.[1] ?? "no status") : "absent";
      if (log[log.length - 1] !== state) log.push(state);
    };
    note();
    new MutationObserver(note).observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ["class"] });
  }, key);
  await waitUntil(
    async () => {
      seen = (await b.execute((t: string) => {
        const rows = Array.from(document.querySelectorAll(".chat-message")).filter((m) => (m.textContent ?? "").includes(t));
        if (rows.length !== 1) return `${rows.length} rows`;
        // Seen, not only in the DOM: opaque and with a box.
        const r = rows[0].getBoundingClientRect();
        if (getComputedStyle(rows[0]).opacity !== "1" || r.width === 0 || r.height === 0) return "invisible";
        return rows[0].querySelector(".message-status")?.getAttribute("class") ?? "no status";
      }, text.slice(0, 40))) as string;
      return /message-status-(delivered|read)\b/.test(seen);
    },
    NET_WAIT_MS,
    "",
  ).catch(async () => {
    const states = (await b.execute(
      (t: string) => (window as unknown as { __ownStates?: Record<string, string[]> }).__ownStates?.[t] ?? [],
      key,
    )) as string[];
    const reached = states.findIndex((x) => x === "delivered" || x === "read");
    const what =
      reached >= 0
        ? `reached ${states[reached]}, then reverted to ${states[states.length - 1]}`
        : `never reached delivered (last: ${states[states.length - 1] ?? "absent"})`;
    throw new Error(`the sender's own "${text.slice(0, 24)}" ${what}; states in order: ${states.join(" → ")}`);
  });
  expect(seen).toMatch(/message-status-(delivered|read)/);
}

/**
 * The sender's own row for `text` in `b`'s open chat is shown failed (the
 * Host settled it `failed`, plan E2.5: a removal fails what is queued to the
 * friend it ends), and never as delivered or read.
 */
export async function ownRowFailed(b: Browser, text: string): Promise<void> {
  let seen = "";
  await waitUntil(
    async () => {
      seen = (await b.execute((t: string) => {
        const rows = Array.from(document.querySelectorAll(".chat-message")).filter((m) => (m.textContent ?? "").includes(t));
        if (rows.length !== 1) return `${rows.length} rows`;
        return rows[0].querySelector(".message-status")?.getAttribute("class") ?? "no status";
      }, text.slice(0, 40))) as string;
      return /message-status-failed\b/.test(seen);
    },
    NET_WAIT_MS,
    "",
  ).catch(() => {
    throw new Error(`the sender's own "${text.slice(0, 24)}" was never shown failed (last: ${seen})`);
  });
}

/**
 * `b`'s Friends list no longer lists `name`, in any group, within `timeout`
 * (the Friends view first: a tree left on Communities draws no friend rows).
 */
export async function notListed(b: Browser, name: string, timeout = NET_WAIT_MS): Promise<void> {
  await inBuddy(b);
  await friendsView(b);
  await waitUntil(
    async () =>
      !(await b.execute(
        (n: string) => Array.from(document.querySelectorAll(".buddy-item .buddy-name")).some((el) => (el.textContent ?? "").includes(n)),
        name,
      )),
    timeout,
    `${name} is still listed`,
  );
}

/**
 * `from` asks `to` by `to`'s current friend code, `to` accepts, and each
 * lists the other as a friend.
 */
export async function befriendByCode(a: Browser, from: User, b: Browser, to: User, hello: string): Promise<void> {
  await requestFriend(a, from, await friendCode(b), hello);
  await pendingRequest(b, hello);
  await acceptRequest(b, to, hello);
  await friendRow(b, from.displayName);
  await friendRow(a, to.displayName);
}
