// The view a skin tree shows when its launcher's view is known (plan
// SK2-N4): a pack popup with no views of its own (StealthX's MainMenuPopup
// rail, whose tabs page the buddy list's views) draws the view its launcher
// shows, so its rail's tab for that view is the selected one from the
// popup's first frame, as the main window's is. The Host owns the view: the
// launcher reports each view it shows (`skin_view_shown`), and the Host
// serves a popup its launcher's view in the popup's signals
// (`SkinSignalSet.launcherView`).

import type { EngineView, ShellNode, SkinAction, ViewKey } from "../../ipc/commands/dto_skin_tree";
import { holdsViews, viewOf } from "./signalEffects";

/** The views a tree with no views of its own serves: its tabs' views, in document order. */
function servedViews(root: ShellNode[]): ViewKey[] {
  const out: ViewKey[] = [];
  const walk = (list: ShellNode[]): void => {
    for (const n of list) {
      if (n.role.kind === "tab" && !out.includes(n.role.key)) out.push(n.role.key);
      walk(n.children ?? []);
    }
  };
  walk(root);
  return out;
}

/**
 * The view `root` shows, from the view it shows now (`own`) and its
 * launcher's (`launcher`, from the Host; null for a window with no
 * launcher, undefined before the Host's first signals). A tree that lays
 * its own views keeps its own. A tree with none takes its launcher's view,
 * even one its tabs do not page (no tab is then selected, as none matches
 * what the launcher shows); a launcher view no tree can show (Home,
 * Options) falls back to the tree's first served view. With no launcher
 * view the tree keeps its own.
 */
export function shownView(
  root: ShellNode[],
  own: ViewKey,
  launcher: EngineView | null | undefined
): ViewKey {
  if (holdsViews(root) || launcher === null || launcher === undefined) return own;
  return viewOf(launcher) ?? servedViews(root)[0] ?? own;
}

/**
 * The page its tab for `view` shows when pressed (StealthX's rail tabs page
 * control group 1, its own `ButtonArea` among them), as the node and the
 * `GroupPage` it runs, so a followed view shows that page as a press would.
 */
export function tabPaging(
  root: ShellNode[],
  view: ViewKey
): { node: string; run: SkinAction } | undefined {
  for (const n of root) {
    if (n.role.kind === "tab" && n.role.key === view) {
      const t = (n.triggers ?? []).find((x) => x.run.kind === "groupPage");
      if (t) return { node: n.id, run: t.run };
    }
    const inner = tabPaging(n.children ?? [], view);
    if (inner) return inner;
  }
  return undefined;
}

/** The engine view a tree's view is, as the launcher reports it to the Host. */
export function engineViewOf(view: ViewKey): EngineView {
  return view === "pictures" ? "screenshots" : view;
}
