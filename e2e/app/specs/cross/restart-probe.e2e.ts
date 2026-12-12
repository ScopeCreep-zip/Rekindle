// TEST-ONLY PROBE (#119's two-machine restart proof; never a pull request).
// Alice is the desktop app on the Mac and stays up the whole run. The Linux
// side drives Rae, a fleet rekindled on its own HOME (fleet.ts), and
// restarts her three times in a row on that HOME: clean, SIGKILL, clean.
// Rae's node starts through the same start_detached → own_route_registry
// recover path as the app. After each restart Alice sends a DM and Rae
// answers. What #119 is about, asserted per exchange: Rae received Alice's
// message, and Alice saw Rae's reply, each timed. Delivered is its own
// check (delivered-N), reported per exchange; a miss fails the run at the
// verdict step without stopping the later restarts. Read is recorded only.
//
// Batons are short ASCII tokens relayed by the two agents:
//   alice-friend-code  Mac → Linux  (Alice's friend code)
//   rae-ready          Linux → Mac  (Rae has sent her request)
//   rae-got-N          Linux → Mac  (ms until Rae had Alice's DM N, or "never")
//   alice-ok-N         Mac → Linux  (Alice is done with exchange N; N = 0..3)
//   rae-down-N         Linux → Mac  (Rae is going down for restart N)
//   rae-up-N           Linux → Mac  (Rae is attached again after restart N)
// Run: wdio run e2e/app/wdio.cross-restart-probe.conf.ts, with
// REKINDLE_CROSS_ROLE, REKINDLE_CROSS_BATONS and
// REKINDLE_CROSS_BATON_TIMEOUT_MS as for the cross run.

import { existsSync, readdirSync, readFileSync } from "node:fs";
import { readFile } from "node:fs/promises";
import path from "node:path";
import { browser } from "@wdio/globals";
import {
  NET_WAIT_MS,
  resolveIntent,
  sleep,
  typeAndSend,
  waitUntil,
} from "../../../walk/helpers.ts";
import { batonTimeout, isAlice, step, user } from "../../cross.ts";
import { crossEnvironment } from "../../cross-env.ts";
import { type Peer, peerRequestFriend, peerSendDm, startFleet, stopFleet } from "../../fleet.ts";
import {
  acceptRequest,
  createIdentity,
  friendCode,
  friendRow,
  openChat,
  pendingRequest,
  seesMessage,
} from "../../journeys.ts";
import { machineState } from "../../machine.ts";

const { directory } = crossEnvironment();
const RAE = "Rae";
const REQUEST = "Rae restart probe";
const toRae = (n: number): string => `alice to Rae ${n}`;
const toAlice = (n: number): string => `Rae to alice ${n}`;

function publish(name: string, value: string): void {
  if (!/^[\x21-\x7e]+$/.test(value)) throw new Error(`baton "${name}" must be one ASCII token`);
  console.log(`[cross-baton] ${name}=${value}`);
}

async function waitFor(name: string): Promise<string> {
  const file = path.join(directory, name);
  const deadline = Date.now() + batonTimeout;
  for (;;) {
    const value = (await readFile(file, "utf8").catch(() => "")).trim();
    if (value) return value;
    if (Date.now() >= deadline)
      throw new Error(`Timed out after ${batonTimeout} ms waiting for baton "${name}" at ${file}`);
    await sleep(250);
  }
}

// ---- Alice (Mac): her own row's states and Rae's reply, timed ----

/** ms from now until `text`'s own row shows a status matching `want`. */
async function ownRowReaches(text: string, want: RegExp): Promise<number> {
  const t0 = Date.now();
  let last = "";
  await waitUntil(
    async () => {
      last = (await browser.execute((t: string) => {
        const rows = Array.from(document.querySelectorAll(".chat-message")).filter((m) =>
          (m.textContent ?? "").includes(t)
        );
        if (rows.length !== 1) return `${rows.length} rows`;
        return rows[0].querySelector(".message-status")?.getAttribute("class") ?? "no status";
      }, text)) as string;
      return want.test(last);
    },
    NET_WAIT_MS,
    ""
  ).catch(() => {
    throw new Error(`"${text}" never reached ${want} (last: ${last})`);
  });
  return Date.now() - t0;
}

/** Exchange N's Delivered on Alice's row: ms from her send, or why not. */
const delivered = new Map<number, number | string>();

async function aliceExchange(n: number): Promise<string> {
  const sent = Date.now();
  await typeAndSend(browser, ".message-input-field", toRae(n));
  await resolveIntent(browser, { passphrase: user.passphrase, appearMs: 1500 });
  const since = () => Date.now() - sent;
  const why = (e: unknown) => (e instanceof Error ? e.message : String(e));
  // Each is watched from the send, side by side, so one never delays another.
  const [dlv, read, reply] = await Promise.allSettled([
    ownRowReaches(toRae(n), /message-status-(delivered|read)\b/).then(since),
    ownRowReaches(toRae(n), /message-status-read\b/).then(since),
    seesMessage(browser, user, toAlice(n)).then(since),
  ]);
  delivered.set(n, dlv.status === "fulfilled" ? dlv.value : `never (${why(dlv.reason)})`);
  const got = await waitFor(`rae-got-${n}`);
  // Rae waits for this before her next restart, whatever happened here.
  publish(`alice-ok-${n}`, String(n));
  const line =
    `exchange ${n}, from Alice's send: Rae had it ${got === "never" ? "never" : `${got}ms into her wait`}, ` +
    `Rae's reply seen ${reply.status === "fulfilled" ? `${reply.value}ms` : `never (${why(reply.reason)})`}, ` +
    `Delivered ${typeof delivered.get(n) === "number" ? `${delivered.get(n)}ms` : delivered.get(n)}, ` +
    `Read ${read.status === "fulfilled" ? `${read.value}ms` : "never"}`;
  console.log(`[restart-probe] ${line}`);
  if (got === "never") throw new Error(`Rae never received "${toRae(n)}": ${line}`);
  if (reply.status !== "fulfilled") throw new Error(`Alice never saw "${toAlice(n)}": ${line}`);
  return line;
}

/** Exchange N's Delivered check, apart from the flow it follows. */
function deliveredCheck(n: number): string {
  const result = delivered.get(n);
  if (result === undefined) throw new Error(`exchange ${n} never ran`);
  if (typeof result !== "number") throw new Error(`"${toRae(n)}" Delivered ${result}`);
  return `"${toRae(n)}" Delivered ${result}ms after Alice's send`;
}

// ---- Rae (Linux): a fleet daemon, restarted on her own HOME ----

let fleet: Peer[] = [];
const rae = (): Peer => fleet[0];

/** Rae's rekindled, from the node lock in her HOME (fleet.ts lockHolder). */
function raePid(): number | null {
  for (const h of readdirSync("/tmp").filter((d) => d.startsWith("rkf."))) {
    const lock = path.join("/tmp", h, ".local", "share", "com.rekindle.app", "node.lock");
    if (!existsSync(lock)) continue;
    const pid = Number.parseInt(readFileSync(lock, "utf8").trim(), 10);
    try {
      process.kill(pid, 0);
      return pid;
    } catch {
      /* a stale lock */
    }
  }
  return null;
}

async function raeHas(text: string): Promise<number> {
  const t0 = Date.now();
  await waitUntil(
    async () =>
      JSON.stringify(
        await rae()
          .cli(["dm", "history", "--friend", "Alice"])
          .catch(() => null)
      ).includes(text),
    batonTimeout,
    `Rae never received "${text}"`
  );
  return Date.now() - t0;
}

async function raeExchange(n: number, since: number): Promise<string> {
  const got = await raeHas(toRae(n)).catch((e: unknown) => {
    publish(`rae-got-${n}`, "never");
    throw e;
  });
  publish(`rae-got-${n}`, String(got));
  await rae().cli(["dm", "read", "--friend", "Alice"]);
  await peerSendDm(rae(), "Alice", toAlice(n));
  await waitFor(`alice-ok-${n}`);
  return `exchange ${n}: Rae read Alice's DM ${got}ms into her wait (${Date.now() - since}ms since the step began), marked it read and replied`;
}

async function restartRae(n: number, kill: boolean): Promise<string> {
  publish(`rae-down-${n}`, String(n));
  const down = Date.now();
  if (kill) {
    const pid = raePid();
    if (!pid) throw new Error("no live rekindled for Rae");
    process.kill(pid, "SIGKILL");
    await waitUntil(
      async () => {
        try {
          process.kill(pid, 0);
          return false;
        } catch {
          return true;
        }
      },
      30_000,
      "Rae's rekindled outlived SIGKILL"
    );
  } else {
    await rae().pause();
  }
  const stopped = Date.now();
  await rae().resume();
  const up = Date.now();
  publish(`rae-up-${n}`, String(n));
  console.log(
    `[restart-probe] restart ${n} (${kill ? "SIGKILL" : "clean"}): stop took ${stopped - down}ms, start to attached ${up - stopped}ms, up at ${new Date(up).toISOString()}`
  );
  return raeExchange(n, up);
}

describe("#119 restart probe (test-only)", () => {
  after(async () => {
    if (!isAlice) await stopFleet(fleet);
  });

  step("identity", async () => {
    if (!isAlice) return "Linux drives Rae (a fleet peer); its own app stays idle";
    await createIdentity(browser, user);
    const focused = () => browser.execute(() => document.hasFocus());
    if (!(await focused())) {
      console.log(`[cross-attention] click the app's window on this machine ${machineState()}`);
      await waitUntil(focused, batonTimeout, "the app's window never took focus");
    }
    return `created ${user.displayName}`;
  });

  step("befriend", async () => {
    if (isAlice) {
      publish("alice-friend-code", await friendCode(browser));
      await waitFor("rae-ready");
      await pendingRequest(browser, REQUEST);
      await acceptRequest(browser, user, REQUEST);
      await friendRow(browser, RAE);
      await openChat(browser, RAE);
      return "accepted Rae's request and opened her chat";
    }
    fleet = await startFleet([RAE]);
    await peerRequestFriend(rae(), await waitFor("alice-friend-code"), REQUEST);
    publish("rae-ready", RAE);
    return "Rae sent her request";
  });

  step("exchange-0", async () => (isAlice ? aliceExchange(0) : raeExchange(0, Date.now())));
  step("delivered-0", async () => (isAlice ? deliveredCheck(0) : "Alice's check"));

  for (const [n, kill] of [
    [1, false],
    [2, true],
    [3, false],
  ] as const) {
    step(`restart-${n}-${kill ? "kill" : "clean"}`, async () => {
      if (!isAlice) return restartRae(n, kill);
      const t0 = Date.now();
      await waitFor(`rae-down-${n}`);
      await waitFor(`rae-up-${n}`);
      const waited = Date.now() - t0;
      return `rae-up-${n} after ${waited}ms; ${await aliceExchange(n)}`;
    });
    step(`delivered-${n}`, async () => (isAlice ? deliveredCheck(n) : "Alice's check"));
  }
});
