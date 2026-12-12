// The pack's state triggers in a skin window (design §2.5): run on their
// events (a signal turning on, a view being shown), in document order,
// until the view they show settles (signalEffects `runTriggers`).

import { createEffect, on, untrack } from "solid-js";
import type { SkinSignalSet } from "../../ipc/commands/dto_skin_run";
import type { ShellNode, SkinShell, ViewKey } from "../../ipc/commands/dto_skin_tree";
import { skinSignals } from "../../stores/skin-signals.store";
import { type Fired, runTriggers } from "./signalEffects";
import { initialFire } from "./tree_memory";

export function useStateTriggers(opts: {
  root: () => ShellNode[];
  view: () => ViewKey;
  /** The root resumed a kept place (tree_memory `restorePlace`). */
  resumed: boolean;
  apply: (f: Fired) => void;
  window: SkinShell["window"];
}): void {
  let before: { set: SkinSignalSet | null; view: ViewKey } | null = null;
  let unsettledReported = false;
  createEffect(
    on([skinSignals, opts.view], ([set]) => {
      if (!set) return;
      untrack(() => {
        // A resumed root's first fire keeps its place (tree_memory
        // initialFire); a view the run shows fires its own Show triggers.
        const resumedFirst = opts.resumed && !before;
        const ran = runTriggers(opts.root(), before, set, opts.view, opts.apply, (f) =>
          initialFire(f, resumedFirst)
        );
        before = { set: ran.set, view: ran.view };
        // The import refuses a pack whose Show triggers cycle
        // (rekindle-skin skin_tree::view_settle); reaching the pass limit
        // anyway is a skin fault, reported once.
        if (!ran.settled && !unsettledReported) {
          unsettledReported = true;
          console.error(
            `[skin] ${opts.window} view triggers did not settle (backstop: the import refuses a Show-trigger cycle)`
          );
        }
      });
    })
  );
}
