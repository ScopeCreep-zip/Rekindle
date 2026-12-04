// Plan E7.14: the Host's network readiness the journeys wait on, split from
// journeys.ts by topic. Read from the Host's own network state, never from
// text a window draws.

import type { Browser } from "webdriverio";
import { NET_WAIT_MS, waitUntil } from "../walk/helpers.ts";
import { inBuddy } from "../walk/nav.ts";

/**
 * The Host accepts writes: a DHT write may land. Read from the Host's own
 * network state (`get_network_status`: attached, public internet ready, and
 * its lifecycle's `canWrite`), never inferred from text a window draws (our
 * presence can read Away or Appear Offline while attached or detached).
 */
export async function whenConnected(b: Browser): Promise<void> {
  await inBuddy(b);
  let last = "";
  await waitUntil(
    async () => {
      const s = (await b.execute(async () => {
        const w = window as unknown as {
          __TAURI_INTERNALS__?: { invoke: (cmd: string) => Promise<unknown> };
        };
        return (await w.__TAURI_INTERNALS__!.invoke("get_network_status")) as {
          isAttached: boolean;
          publicInternetReady: boolean;
          canWrite: boolean;
        };
      })) as { isAttached: boolean; publicInternetReady: boolean; canWrite: boolean };
      last = JSON.stringify(s);
      return s.isAttached && s.publicInternetReady && s.canWrite;
    },
    NET_WAIT_MS,
    ""
  ).catch(() => {
    throw new Error(`the Host never accepted writes (network status: ${last})`);
  });
}

/**
 * The settled state a window's shot claims (lead, default-windows): the Host
 * accepts writes (as `whenConnected`) and our general route is available, so
 * the status field reads no "No Route" (`network.store.ts` networkLabel).
 * Read from `get_network_status`, never from the drawn words.
 */
export async function whenSettled(b: Browser): Promise<void> {
  await inBuddy(b);
  let last = "";
  await waitUntil(
    async () => {
      const s = (await b.execute(async () => {
        const w = window as unknown as {
          __TAURI_INTERNALS__?: { invoke: (cmd: string) => Promise<unknown> };
        };
        return (await w.__TAURI_INTERNALS__!.invoke("get_network_status")) as {
          isAttached: boolean;
          publicInternetReady: boolean;
          canWrite: boolean;
          generalRoute: string;
        };
      })) as {
        isAttached: boolean;
        publicInternetReady: boolean;
        canWrite: boolean;
        generalRoute: string;
      };
      last = JSON.stringify(s);
      return s.isAttached && s.publicInternetReady && s.canWrite && s.generalRoute === "available";
    },
    NET_WAIT_MS,
    ""
  ).catch(() => {
    throw new Error(`the Host never settled with a general route (network status: ${last})`);
  });
}
