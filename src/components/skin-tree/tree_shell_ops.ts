import { handleOpenDocs, openSettingsTab } from "../../actions/app_menu.actions";
import { registerShellRunner } from "../../actions/skin.actions";
import type { SkinAction } from "../../ipc/commands/dto_skin_tree";

/** The Host's shell operations that apply to the nodes of this tree. */
export function registerTreeShellOps(
  treeOp: (node: string, action: SkinAction) => boolean,
  editName: () => void
): () => void {
  return registerShellRunner((op, node) => {
    switch (op.kind) {
      case "setState":
      case "showTile":
      case "hideTile":
      case "groupPage":
        // A page is handled once set, views or not (false is for a press).
        return treeOp(node, op as SkinAction) || op.kind === "groupPage";
      case "showView":
        if (treeOp(node, { kind: "showView", arg: op.arg })) return true;
        if (op.arg === "options") {
          openSettingsTab("application");
          return true;
        }
        if (op.arg === "help") {
          handleOpenDocs();
          return true;
        }
        return false;
      case "editName":
        editName();
        return true;
      default:
        return false;
    }
  });
}
