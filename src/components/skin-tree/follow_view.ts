// A skin tree's view and the Host (plan SK2-N4): a window that lays views
// reports each one it shows, and a pack popup with none follows the view
// its launcher shows (shown_view.ts), on open and as it changes. Split
// from SkinTreeWindow.tsx by topic (600-line ceiling).

import { createEffect, on, untrack } from "solid-js";
import { commands } from "../../ipc/commands";
import type { ShellNode, SkinAction, ViewKey } from "../../ipc/commands/dto_skin_tree";
import { skinSignals } from "../../stores/skin-signals.store";
import { engineViewOf, shownView, tabPaging } from "./shown_view";
import { holdsViews } from "./signalEffects";

export function followShownView(
  root: () => ShellNode[],
  view: () => ViewKey,
  setView: (v: ViewKey) => void,
  treeOp: (node: string, action: SkinAction) => boolean
): void {
  // The view this tree shows, for the popups it launches.
  createEffect(
    on(view, (v) => {
      if (!holdsViews(root())) return;
      commands.skinViewShown(engineViewOf(v)).catch((e) => console.warn("skin_view_shown:", e));
    })
  );
  // The launcher's view, when the Host serves one: on the popup's first
  // signals and whenever its launcher shows another view.
  createEffect(
    on(
      () => skinSignals()?.launcherView,
      (launcher) => {
        const own = untrack(view);
        const next = shownView(root(), own, launcher);
        if (next === own) return;
        setView(next);
        // Its tab's page too, as a press on that tab shows it.
        const page = tabPaging(root(), next);
        if (page) treeOp(page.node, page.run);
      }
    )
  );
}
