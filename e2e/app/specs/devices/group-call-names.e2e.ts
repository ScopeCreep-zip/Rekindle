// Contract VN2: a group call's members are named as the Host serves them
// (participants: { publicKey, displayName }), never by a slice of a key.
// Three real apps (wdio.devices-peers.conf.ts: alice, bob, carol), since a
// daemon places no call before E4.1. Bob, friends with both, starts a group
// voice call to Alice and Carol through the Host (`start_group_call`, the
// command the Start Group Call panel sends; the call's own UI is what is
// tested here). Alice's incoming banner names Bob and sits inside her narrow
// buddy list without covering its chrome; she accepts, and her call grid
// names Bob, Carol by her spaced fingerprint (not Alice's friend, and a call
// with no group DM has no roster, so the Host's name order ends at the
// fingerprint; passing Bob's alias for her would leak it, addendum 2) and
// herself with "(you)" (the Host's isSelf), with no run of 8+ hex
// anywhere in the call's UI, and nothing in the window shows as a sliver
// (a text or status element visible at under 4 px tall). The banner is
// seen, not only laid out (hiding it changes its pixels, painted.ts), in
// Symbiosis and in Alloy: a pack's skin tree, whose nodes stack at 3 x its Z
// (Symbiosis's list at Z 30), once painted over it. Accepting a call
// opens the microphone: Linux only (no TCC prompt on the Mac).

import { expect, multiRemoteBrowser } from "@wdio/globals";
import type { Browser } from "webdriverio";
import {
  byText,
  gone,
  NET_WAIT_MS,
  press,
  resolveIntent,
  shown,
  switchTo,
  waitUntil,
} from "../../../walk/helpers.ts";
import { BUDDY, openSettings } from "../../../walk/nav.ts";
import {
  acceptRequest,
  createGroup,
  createIdentity,
  friendCode,
  friendRow,
  newUser,
  openGroup,
  pendingRequest,
  requestFriend,
  type User,
} from "../../journeys.ts";
import { applySkin, skinShown } from "../../journeys_skins.ts";
import { painted } from "../../painted.ts";
import { shot } from "../../shots.ts";

async function endCall(browser: Browser, callId: string): Promise<void> {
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

function groupCallButton(browser: Browser, state: keyof typeof groupCallAction) {
  return shown(
    browser,
    `button[data-chat-call="${state}"]:not([aria-disabled="true"]), ` +
      `[role="button"]:is(${groupCallAction[state]}):not([aria-disabled="true"])`,
    NET_WAIT_MS
  );
}

type RingCounts = { incoming: number; confirmed: number[]; notReached: number[] };

/** Observe the native channel's messages before the call UI handles them. */
async function observeRingEvents(browser: Browser): Promise<void> {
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

async function ringCounts(browser: Browser, callId: string): Promise<RingCounts> {
  const counts = (await browser.execute((id: string) => {
    const value = sessionStorage.getItem(`wdio.ring.events.${id}`);
    return value === null ? { incoming: 0, confirmed: [], notReached: [] } : JSON.parse(value);
  }, callId)) as RingCounts;
  counts.confirmed.sort((a, b) => a - b);
  counts.notReached.sort((a, b) => a - b);
  return counts;
}

async function nativeRingCounts(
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

async function setRingStatus(browser: Browser, status: "invisible" | "online"): Promise<void> {
  await browser.execute(async (value: string) => {
    const { invoke } = (
      window as unknown as {
        __TAURI_INTERNALS__: { invoke(cmd: string, args: unknown): Promise<unknown> };
      }
    ).__TAURI_INTERNALS__;
    await invoke("set_status", { status: value });
  }, status);
}

const app = (name: "alice" | "bob" | "carol"): Browser =>
  multiRemoteBrowser.getInstance(name) as unknown as Browser;

/** `b`'s identity as the Host serves it: its key, and the spaced fingerprint
 *  the Host names it by where no friend or roster name applies. */
async function identity(b: Browser): Promise<{ publicKey: string; fingerprint: string }> {
  return (await b.execute(async () => {
    const { invoke } = (
      window as unknown as {
        __TAURI_INTERNALS__: {
          invoke(cmd: string): Promise<{ value: { publicKey: string; fingerprint: string } }>;
        };
      }
    ).__TAURI_INTERNALS__;
    const { publicKey, fingerprint } = (await invoke("get_identity")).value;
    return { publicKey, fingerprint };
  })) as { publicKey: string; fingerprint: string };
}

/** Bob starts a group voice call to `keys` through the Host; its call id. */
async function startCall(b: Browser, keys: string[]): Promise<string> {
  return (await b.execute(async (k: string[]) => {
    const { invoke } = (
      window as unknown as {
        __TAURI_INTERNALS__: {
          invoke(cmd: string, args: unknown): Promise<{ value: string } | string>;
        };
      }
    ).__TAURI_INTERNALS__;
    const out = await invoke("start_group_call", {
      participantPubkeys: k,
      video: false,
      groupId: null,
    });
    return typeof out === "string" ? out : out.value;
  }, keys)) as string;
}

/** The banner as it paints: its computed stacking and what sits on top at its centre. */
async function bannerLayer(b: Browser): Promise<Record<string, string>> {
  return (await b.execute(() => {
    const el = document.querySelector<HTMLElement>(".group-call-incoming-banner")!;
    const st = getComputedStyle(el);
    const r = el.getBoundingClientRect();
    const top = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
    const name = (e: Element | null): string =>
      e
        ? `${e.tagName.toLowerCase()}${typeof e.className === "string" && e.className ? `.${e.className.split(/\s+/)[0]}` : ""}${e.getAttribute("data-skin-node") ? `[${e.getAttribute("data-skin-node")}]` : ""}`
        : "none";
    return {
      opacity: st.opacity,
      visibility: st.visibility,
      zIndex: st.zIndex,
      position: st.position,
      onTop: name(top),
      onTopIsBanner: String(top !== null && el.contains(top)),
    };
  })) as Record<string, string>;
}

/** Alice sees Bob's banner in the pack she shows: laid out, its layer logged, painted. */
async function bannerSeen(a: Browser, pack: string): Promise<{ painted: boolean; text: string }> {
  await switchTo(a, BUDDY);
  const banner = await shown(a, ".group-call-incoming-banner", NET_WAIT_MS);
  const text = (await banner.getText()).replace(/\s+/g, " ");
  console.log(`[group-call] ${pack}: banner layer ${JSON.stringify(await bannerLayer(a))}`);
  const paint = await painted(a, ".group-call-incoming-banner");
  console.log(`[group-call] ${pack}: banner painted ${JSON.stringify(paint)}`);
  return { painted: paint.changed >= paint.total / 2, text };
}

/** `from` and `to` become friends: `from` asks with `to`'s code, `to` accepts. */
async function befriend(from: Browser, fromUser: User, to: Browser, toUser: User): Promise<void> {
  const hello = `${fromUser.displayName} to ${toUser.displayName} ${Date.now()}`;
  await requestFriend(from, fromUser, await friendCode(to), hello);
  await pendingRequest(to, hello);
  await acceptRequest(to, toUser, hello);
  await friendRow(from, toUser.displayName);
}

describe("a group call names its members as the Host serves them (VN2)", function () {
  this.timeout(1_800_000);
  const alice: User = { ...newUser("gc-alice"), displayName: "Alice" };
  const bob: User = { ...newUser("gc-bob"), displayName: "Bob" };
  const carol: User = { ...newUser("gc-carol"), displayName: "Carol" };

  it("Alice's incoming banner and call grid name Bob, Carol's fingerprint and herself, never by a key slice", async () => {
    const a = app("alice");
    const b = app("bob");
    const c = app("carol");
    await Promise.all([createIdentity(a, alice), createIdentity(b, bob), createIdentity(c, carol)]);
    await befriend(b, bob, a, alice);
    await befriend(b, bob, c, carol);
    const [{ publicKey: aliceKey }, { publicKey: carolKey, fingerprint: carolName }] =
      await Promise.all([identity(a), identity(c)]);

    // Bob calls Alice and Carol; Alice, in Symbiosis (the default pack), sees
    // his banner and declines; Bob ends the call.
    await switchTo(b, BUDDY);
    const first = await startCall(b, [aliceKey, carolKey]);
    const inSymbiosis = await bannerSeen(a, "Symbiosis");
    await shot("group-call-incoming-symbiosis");
    await press(a, await byText(a, ".group-call-incoming-banner button", "Decline"));
    await b.execute(async (id: string) => {
      const { invoke } = (
        window as unknown as {
          __TAURI_INTERNALS__: { invoke(cmd: string, args: unknown): Promise<unknown> };
        }
      ).__TAURI_INTERNALS__;
      await invoke("end_group_call", { callId: id, reason: null });
    }, first);
    await gone(a, ".group-call-incoming-banner", NET_WAIT_MS);

    // Alice moves to Alloy; Bob calls again; she sees his banner there too.
    await openSettings(a, "Appearance");
    const alloy = await applySkin(a, alice, "Alloy");
    await switchTo(a, BUDDY);
    await skinShown(a, alloy);
    await switchTo(b, BUDDY);
    const second = await startCall(b, [aliceKey, carolKey]);
    const inAlloy = await bannerSeen(a, "Alloy");
    const bannerText = inAlloy.text;
    console.log(`[group-call] Alice's banner: ${bannerText}`);
    const place = (await a.execute(() => {
      const box = document.querySelector(".group-call-incoming-banner")!.getBoundingClientRect();
      const chrome = Array.from(
        document.querySelectorAll(
          '.titlebar, .menu-bar, [data-skin-action="minimize"], [data-skin-action="maximize"], [data-skin-action="close"], [data-skin-action^="menu:"]'
        )
      ).filter((e) => (e as HTMLElement).offsetParent !== null);
      const chromeBottom = Math.max(0, ...chrome.map((e) => e.getBoundingClientRect().bottom));
      const meta = document.querySelector(".group-call-banner-meta")?.getBoundingClientRect();
      return {
        inWindow:
          box.left >= 0 &&
          box.top >= 0 &&
          box.right <= window.innerWidth &&
          box.bottom <= window.innerHeight,
        belowChrome: box.top >= chromeBottom,
        metaClear: meta ? box.bottom - meta.bottom >= 8 : false,
        box: [box.left, box.top, box.right, box.bottom].map(Math.round),
        chromeBottom: Math.round(chromeBottom),
        window: [window.innerWidth, window.innerHeight],
      };
    })) as {
      inWindow: boolean;
      belowChrome: boolean;
      metaClear: boolean;
      box: number[];
      chromeBottom: number;
      window: number[];
    };
    console.log(`[group-call] banner ${JSON.stringify(place)}`);
    await shot("group-call-incoming-alloy");

    // She accepts: her call grid names each member. Every sample counts, from
    // the first tile drawn: each tile's name is one the Host served (Bob,
    // Carol's fingerprint, herself with "(you)"), never empty or anything else.
    const served = new Set(["Bob", carolName, "Alice (you)"]);
    const offSamples: string[][] = [];
    let samples = 0;
    const sample = async (): Promise<string[]> => {
      const now = (await a.execute(() =>
        Array.from(document.querySelectorAll(".group-call-tile-name")).map((n) =>
          (n.textContent ?? "").replace(/\s+/g, " ").trim()
        )
      )) as string[];
      samples += 1;
      if (now.some((n) => !served.has(n)) && offSamples.length < 10) offSamples.push(now);
      return now;
    };
    await press(a, await byText(a, ".group-call-incoming-banner button", "Accept"));
    let names: string[] = [];
    await waitUntil(
      async () => {
        names = await sample();
        return names.includes("Bob") && names.includes(carolName) && names.includes("Alice (you)");
      },
      NET_WAIT_MS,
      ""
    ).catch(() => {
      throw new Error(
        `Alice's call grid never named Bob, Carol (${carolName}) and Alice (you) (it shows ${JSON.stringify(names)})`
      );
    });
    // And it stays so: 5 s more of samples.
    for (const until = Date.now() + 5_000; Date.now() < until; ) {
      names = await sample();
      await new Promise((r) => setTimeout(r, 250));
    }
    console.log(
      `[group-call] ${samples} grid samples; off samples (a tile name empty or not served): ${JSON.stringify(offSamples)}`
    );
    const callText = (await a.execute(() =>
      Array.from(document.querySelectorAll(".group-call-incoming-banner, .group-call-panel"))
        .map((el) => el.textContent ?? "")
        .join(" ")
    )) as string;
    const hexRuns = callText.toLowerCase().match(/[0-9a-f]{8,}/g) ?? [];
    console.log(
      `[group-call] Alice's grid: ${JSON.stringify(names)}; hex runs in the call's UI: ${hexRuns.length}`
    );
    const slivers = (await a.execute(() => {
      const visible = (el: Element): DOMRect | null => {
        let box = el.getBoundingClientRect();
        if (box.width === 0 || box.height === 0) return null;
        for (let p = el.parentElement; p; p = p.parentElement) {
          const st = getComputedStyle(p);
          if (st.overflowX === "visible" && st.overflowY === "visible") continue;
          const r = p.getBoundingClientRect();
          const top = Math.max(box.top, r.top);
          const bottom = Math.min(box.bottom, r.bottom);
          const left = Math.max(box.left, r.left);
          const right = Math.min(box.right, r.right);
          if (bottom <= top || right <= left) return null;
          box = new DOMRect(left, top, right - left, bottom - top);
        }
        return box;
      };
      const shows = (el: Element): boolean =>
        /status-dot|dot/.test(typeof el.className === "string" ? el.className : "") ||
        Array.from(el.childNodes).some(
          (n) => n.nodeType === Node.TEXT_NODE && (n.textContent ?? "").trim() !== ""
        );
      const chain = (el: Element): string[] => {
        const out: string[] = [];
        for (let p: Element | null = el; p && out.length < 6; p = p.parentElement) {
          const r = p.getBoundingClientRect();
          const cls =
            typeof p.className === "string" ? p.className.split(/\s+/).slice(0, 2).join(".") : "";
          out.push(
            `${p.tagName.toLowerCase()}${cls ? `.${cls}` : ""}[${Math.round(r.top)}-${Math.round(r.bottom)}]`
          );
        }
        return out;
      };
      const found: { el: string[]; visible: number[] }[] = [];
      // Visually hidden for screen readers only, by its computed style (a
      // zero clip, an inset(50%|100%) clip-path, or the 1 px absolute
      // overflow-hidden box), on it or an ancestor: never drawn, so no
      // sliver. Any other element under 4 px still counts.
      const srOnly = (el: Element): boolean => {
        for (let e: Element | null = el; e; e = e.parentElement) {
          const st = getComputedStyle(e);
          if (/rect\(0(px)?,? 0(px)?,? 0(px)?,? 0(px)?\)/.test(st.clip)) return true;
          if (/inset\((50|100)%/.test(st.clipPath)) return true;
          const r = e.getBoundingClientRect();
          if (
            st.position === "absolute" &&
            st.overflow === "hidden" &&
            r.width <= 1 &&
            r.height <= 1
          )
            return true;
        }
        return false;
      };
      for (const el of Array.from(document.body.querySelectorAll("*"))) {
        if (getComputedStyle(el).visibility === "hidden" || !shows(el) || srOnly(el)) continue;
        const v = visible(el);
        if (v && v.height > 0 && v.height < 4)
          found.push({
            el: chain(el),
            visible: [v.left, v.top, v.right, v.bottom].map(Math.round),
          });
      }
      return found;
    })) as { el: string[]; visible: number[] }[];
    console.log(`[group-call] slivers (visible under 4 px tall): ${JSON.stringify(slivers)}`);
    await shot("group-call-grid");

    expect({
      caller: bannerText.includes("Bob"),
      names: names.includes("Bob") && names.includes(carolName) && names.includes("Alice (you)"),
      offSamples,
      hexRuns,
      bannerInWindow: place.inWindow,
      bannerBelowChrome: place.belowChrome,
      bannerTextClear: place.metaClear,
      bannerPaintedSymbiosis: inSymbiosis.painted,
      bannerPaintedAlloy: inAlloy.painted,
      slivers,
    }).toEqual({
      caller: true,
      names: true,
      offSamples: [],
      hexRuns: [],
      bannerInWindow: true,
      bannerBelowChrome: true,
      bannerTextClear: true,
      bannerPaintedSymbiosis: true,
      bannerPaintedAlloy: true,
      slivers: [],
    });
    await endCall(a, second);
    await endCall(b, second);
  });

  it("a held group rings each invitee once and confirms both caller legs", async () => {
    const a = app("alice");
    const b = app("bob");
    const c = app("carol");
    const group = `Verified ring ${Date.now()}`;
    await createGroup(b, bob, group, [alice.displayName, carol.displayName]);
    for (const [browser, user] of [
      [a, alice],
      [c, carol],
    ] as const) {
      await switchTo(browser, BUDDY);
      await press(
        browser,
        await shown(browser, `[aria-label="Accept invite to ${group}"]`, NET_WAIT_MS)
      );
      await resolveIntent(browser, { passphrase: user.passphrase, appearMs: NET_WAIT_MS });
      await gone(browser, ".group-call-incoming-banner", NET_WAIT_MS);
      await observeRingEvents(browser);
    }
    await openGroup(b, group);
    await observeRingEvents(b);
    await Promise.all([setRingStatus(a, "invisible"), setRingStatus(c, "invisible")]);
    await press(b, await groupCallButton(b, "start"));
    await press(b, await byText(b, ".modal-footer button.form-btn-primary", "Call", NET_WAIT_MS));
    const originWindow = await b.getWindowHandle();
    const pending = await shown(b, ".group-ring-legs", NET_WAIT_MS);
    const pendingId = await pending.getAttribute("data-call-id");
    if (!pendingId) throw new Error("the pending ring has no call");
    await switchTo(b, `call-${pendingId.slice(0, 12)}`, NET_WAIT_MS);
    await shown(b, ".group-ring-legs", NET_WAIT_MS);
    await b.switchToWindow(originWindow);
    await Promise.all([setRingStatus(a, "online"), setRingStatus(c, "online")]);
    await Promise.all([
      shown(a, ".group-call-incoming-banner", NET_WAIT_MS),
      shown(c, ".group-call-incoming-banner", NET_WAIT_MS),
      waitUntil(
        async () => (await b.$$('.group-ring-legs [data-ring-state="confirmed"]')).length === 2,
        NET_WAIT_MS,
        "both caller legs confirm"
      ),
    ]);
    const id = await (await b.$(".group-ring-legs")).getAttribute("data-call-id");
    expect(id).toMatch(/^[a-f0-9]{32}$/);
    if (id === null) throw new Error("the group ring status has no call");
    for (const browser of [a, c]) {
      const incoming = await browser.$(".group-call-incoming-banner");
      expect(await incoming.getAttribute("data-call-id")).toEqual(id);
    }
    await shot("verified-ring-confirmed-and-incoming");
    const groupWindow = await b.getWindowHandle();
    await switchTo(b, `call-${id.slice(0, 12)}`, NET_WAIT_MS);
    const callWindow = await b.getWindowHandle();
    await waitUntil(
      async () => (await b.$$('.group-ring-legs [data-ring-state="confirmed"]')).length === 2,
      NET_WAIT_MS,
      "both legs confirm in the call window"
    );
    expect(await (await b.$(".group-ring-legs")).getAttribute("data-call-id")).toEqual(id);
    expect((await nativeRingCounts(b, callWindow, id)).confirmed).toEqual([0, 1]);
    await shot("verified-ring-call-window", ["bob"]);
    await b.switchToWindow(groupWindow);
    await b.refresh();
    const cancel = await groupCallButton(b, "cancel");
    await observeRingEvents(b);
    expect((await nativeRingCounts(b, groupWindow, id)).confirmed).toEqual([0, 1]);
    await press(b, cancel);
    await waitUntil(
      async () => !(await b.getWindowHandles()).includes(callWindow),
      NET_WAIT_MS,
      "ending the verified ring closes its dedicated window"
    );
    expect((await nativeRingCounts(b, callWindow, id)).confirmed).toEqual([0, 1]);
    expect((await nativeRingCounts(b, groupWindow, id)).confirmed).toEqual([0, 1]);
    for (const browser of [a, c]) {
      await gone(browser, ".group-call-incoming-banner", NET_WAIT_MS);
      const { incoming: presentations } = await ringCounts(browser, id);
      expect(presentations).toEqual(1);
    }
    expect((await ringCounts(b, id)).confirmed).toEqual([0, 1]);

    const bobKey = (await identity(b)).publicKey;
    const mute = async (durationMs: number): Promise<void> => {
      await c.execute(
        async (peerPublicKey: string, duration: number) => {
          const { invoke } = (
            window as unknown as {
              __TAURI_INTERNALS__: { invoke(cmd: string, args: unknown): Promise<unknown> };
            }
          ).__TAURI_INTERNALS__;
          await invoke("mute_caller_temp", { peerPublicKey, durationMs: duration });
        },
        bobKey,
        durationMs
      );
    };
    await mute(60_000);
    await press(b, await groupCallButton(b, "start"));
    await press(b, await byText(b, ".modal-footer button.form-btn-primary", "Call", NET_WAIT_MS));
    await waitUntil(
      async () => (await b.$$('.group-ring-legs [data-ring-state="notReached"]')).length === 1,
      NET_WAIT_MS,
      "one unanswered leg reaches its deadline"
    );
    const missedId = await (await b.$(".group-ring-legs")).getAttribute("data-call-id");
    expect(missedId).toMatch(/^[a-f0-9]{32}$/);
    expect(missedId).not.toEqual(id);
    if (missedId === null) throw new Error("the unanswered ring status has no call");
    const missed = await ringCounts(b, missedId);
    expect(missed.notReached).toHaveLength(1);
    expect(missed.confirmed).toHaveLength(1);
    expect(missed.confirmed[0]).not.toEqual(missed.notReached[0]);
    expect((await nativeRingCounts(b, groupWindow, missedId)).notReached).toEqual(
      missed.notReached
    );
    expect(
      (await nativeRingCounts(b, `call-${missedId.slice(0, 12)}`, missedId)).confirmed
    ).toEqual(missed.confirmed);
    expect(
      (await nativeRingCounts(b, `call-${missedId.slice(0, 12)}`, missedId)).notReached
    ).toEqual(missed.notReached);
    expect(
      await (await b.$('.group-ring-legs [data-ring-state="notReached"]')).getText()
    ).toContain("Not reached");
    await shot("verified-ring-not-reached", ["bob"]);
    await endCall(b, missedId);
    await mute(0);
    expect((await ringCounts(b, id)).confirmed).toEqual([0, 1]);
  });
});
