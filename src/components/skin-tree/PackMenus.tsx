import { Menubar } from "@kobalte/core/menubar";
import { type Component, createContext, type JSX, Show, useContext } from "solid-js";
import type { MenuNode } from "../../ipc/commands/dto_skin_menu";
import type { EngineMenu, SkinAction } from "../../ipc/commands/dto_skin_tree";
import { returnFocusToTrigger } from "../../utils/dialog_focus";
import { BAR_LOOK, MenuEntries } from "../menu/MenuEntries";
import { MENU_FIT } from "../menu/menu_place";
import { RowMenu } from "../menu/RowMenu";

/** Whether a menu sits inside the pack's menu bar (one Kobalte `Menubar`,
 *  so hover moves between open menus). */
export const InBar = createContext(false);

/** The pack's `MenuBar` node: the menus' container. */
export const PackMenuBar: Component<{ attrs: Record<string, unknown>; children: JSX.Element }> = (
  props
) => (
  <Menubar class="skin-menubar" {...props.attrs}>
    <InBar.Provider value={true}>{props.children}</InBar.Provider>
  </Menubar>
);

/** The served items of one engine menu (the Host's `MenuRegistry`), each
 *  run through the window's dispatcher. */
const BarItems: Component<{
  items: MenuNode[];
  run: (action: SkinAction) => void;
  onCloseAutoFocus: (e: Event) => void;
}> = (props) => (
  <Menubar.Portal>
    <Menubar.Content class="menu-dropdown menu-panel" onCloseAutoFocus={props.onCloseAutoFocus}>
      <MenuEntries nodes={props.items} run={props.run} look={BAR_LOOK} />
    </Menubar.Content>
  </Menubar.Portal>
);

interface MenuProps {
  attrs: Record<string, unknown>;
  menu: EngineMenu;
  /**
   * The Host's accessible name for this menu (s54combat
   * `ShellNode.menuNames`); the words drawn, if any, are the node's own
   * label (NodeLabelView), served separately.
   */
  name: string | undefined;
  items: MenuNode[];
  run: (action: SkinAction) => void;
  children: JSX.Element;
}

const Menu: Component<MenuProps> = (props) => {
  // Closing the menu puts focus back on its title, its ring a keyboard user's only.
  const back = returnFocusToTrigger();
  return (
    <Menubar.Menu {...MENU_FIT}>
      <Menubar.Trigger
        ref={back.trigger}
        class="skin-menu"
        {...props.attrs}
        aria-label={props.name}
      >
        {props.children}
      </Menubar.Trigger>
      <BarItems items={props.items} run={props.run} onCloseAutoFocus={back.onCloseAutoFocus} />
    </Menubar.Menu>
  );
};

/** A menu title the pack opens with a press (`Menu<Name>`); one laid
 *  outside a menu bar is its own one-menu bar. */
export const PackMenu: Component<MenuProps> = (props) => (
  <Show
    when={useContext(InBar)}
    fallback={
      <Menubar class="skin-menubar skin-menubar-lone">
        <Menu {...props} />
      </Menubar>
    }
  >
    <Menu {...props} />
  </Show>
);

/** A node the pack opens a menu on with a right-click (`ContextMenu<Name>`,
 *  XGlow's right-click `MenuTool`): the node itself is the trigger. */
export const PackContextMenu: Component<Omit<MenuProps, "menu">> = (props) => (
  // The menu's own name; the trigger keeps its primary action's. RowMenu
  // puts focus back on the node when the menu closes.
  <RowMenu attrs={props.attrs} nodes={props.items} run={props.run} label={props.name}>
    {props.children}
  </RowMenu>
);
