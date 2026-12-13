import type { SettingsTab, SettingsTabRequest } from "../ipc/commands/types";

export interface SettingsTabSelection {
  tab: SettingsTab;
  revision?: number;
}

/** One selection for the rail and panel. Keep local input responsive while
 * the Host orders it against menu requests, snapshots and earlier choices. */
export function settingsTabSelection(
  select: (tab: SettingsTab) => Promise<SettingsTabRequest>,
  show: (selection: SettingsTabSelection) => void
) {
  let confirmed: SettingsTabRequest | undefined;
  let pending = 0;
  let writes = Promise.resolve();

  function remember(request: SettingsTabRequest): boolean {
    if (confirmed && request.revision <= confirmed.revision) return false;
    confirmed = request;
    return true;
  }

  function receive(request: SettingsTabRequest): void {
    if (remember(request) && pending === 0) show(request);
  }

  return {
    receive,
    async refresh(read: () => Promise<SettingsTabRequest>) {
      receive(await read());
    },
    async choose(tab: SettingsTab) {
      pending++;
      show({ tab });
      // An earlier click or key press must reach the Host before a later one.
      const write = writes.then(() => select(tab));
      writes = write.then(
        () => undefined,
        () => undefined
      );
      try {
        remember(await write);
      } finally {
        pending--;
        if (pending === 0 && confirmed) show(confirmed);
      }
    },
  };
}
