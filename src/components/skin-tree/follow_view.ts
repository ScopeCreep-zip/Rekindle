// A skin tree's view and the Host (plan SK2-N4): a window that lays views
// reports each one it shows, and a pack popup with none follows the view
// its launcher shows (shown_view.ts), on open and as it changes. Split
// from SkinTreeWindow.tsx by topic (600-line ceiling).

import { createEffect, on, untrack } from "solid-js";
import { commands } from "../../ipc/commands";
import type { ShellNode, SkinAction, ViewKey } from "../../ipc/commands/dto_skin_tree";
import { skinSignals } from "../../stores/skin-signals.store";
import { addToast } from "../../stores/toast.store";
import { errorMessage } from "../../utils/error";
import { engineViewOf, shownView, tabPaging } from "./shown_view";
import { holdsViews } from "./signalEffects";

/** `launches`: whether the tree's window launches popups (a pack popup
 *  launches none, so it reports no view). */
export function followShownView(
  launches: boolean,
  root: () => ShellNode[],
  view: () => ViewKey,
  setView: (v: ViewKey) => void,
  treeOp: (node: string, action: SkinAction) => boolean
): void {
  // The view this tree shows, for the popups it launches.
  createEffect(
    on(view, (v) => {
      if (!launches || !holdsViews(root())) return;
      commands.skinViewShown(engineViewOf(v)).catch((e) => addToast(errorMessage(e), "error"));
    })
  );
  // A launched popup's launcher's view, as the Host serves it: on the
  // popup's first signals and whenever its launcher shows another view.
  // The Host sends null for a window no other window launched, which
  // follows no launcher.
  createEffect(
    on(
      () => skinSignals()?.launcherView,
      (launcher) => {
        if (launcher === undefined || launcher === null) return;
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
