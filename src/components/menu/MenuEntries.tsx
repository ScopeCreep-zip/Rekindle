/**
 * One renderer for every menu's items (plan item 14; menu audit §4): the
 * Host's tree (`dto_skin_menu.ts`) as Kobalte menu parts, so a checkbox is a
 * `menuitemcheckbox` and a radio option a `menuitemradio` with
 * `aria-checked` and a drawn mark, a cascade a real submenu that opens by
 * pointer and keyboard, and a refused item stays listed, disabled, with the
 * Host's words. It sits inside any Kobalte menu root (a menu bar's menu, a
 * dropdown, a context menu): the item parts are the same components there.
 */
import { DropdownMenu as M } from "@kobalte/core/dropdown-menu";
import { createSignal, Index, type JSX, Match, Show, Switch } from "solid-js";
import type {
  MenuActionNode,
  MenuCheckboxNode,
  MenuNode,
  MenuRadioGroupNode,
  MenuSubmenuNode,
} from "../../ipc/commands/dto_skin_menu";
import { cascadeKey, closesOnSelect } from "./menu_keys";
import { CASCADE_FIT } from "./menu_place";

/** The menu's class names: a menu bar's dropdown (`menu-dropdown`) or a
 *  context menu (`context-menu`); both draw from the same menu roles. */
export interface MenuLook {
  panel: string;
  item: string;
}

export const BAR_LOOK: MenuLook = { panel: "menu-dropdown", item: "menu-dropdown-item" };
export const CONTEXT_LOOK: MenuLook = { panel: "context-menu", item: "context-menu-item" };

interface EntriesProps<Run> {
  nodes: MenuNode<Run>[];
  run: (run: Run) => void;
  look: MenuLook;
}

const rowClass = (look: MenuLook, danger: boolean | undefined, extra = ""): string =>
  `${look.item} menu-row${danger ? ` ${look.item}-danger` : ""}${extra}`;

/** The Host's refusal, read after the label (the item stays listed). */
const Reason = (props: { text: string | null | undefined }): JSX.Element => (
  <Show when={props.text}>{(text) => <span class="menu-row-reason">{text()}</span>}</Show>
);

/** The mark column: every row keeps it, so labels align whether checked or not. */
const Mark = (props: { kind: "check" | "radio" }): JSX.Element => (
  <span class="menu-row-mark" aria-hidden="true">
    <M.ItemIndicator class={`menu-mark menu-mark-${props.kind}`} />
  </span>
);

function Action<Run>(props: {
  node: MenuActionNode<Run>;
  run: (run: Run) => void;
  look: MenuLook;
}): JSX.Element {
  return (
    <M.Item
      class={rowClass(props.look, props.node.danger)}
      disabled={!!props.node.refusal}
      closeOnSelect={closesOnSelect("action")}
      data-menu-id={props.node.id}
      onSelect={() => props.run(props.node.run)}
    >
      <span class="menu-row-mark" aria-hidden="true" />
      <span class="menu-row-label">{props.node.label}</span>
      <Reason text={props.node.refusal} />
    </M.Item>
  );
}

function Checkbox<Run>(props: {
  node: MenuCheckboxNode<Run>;
  run: (run: Run) => void;
  look: MenuLook;
}): JSX.Element {
  return (
    <M.CheckboxItem
      class={rowClass(props.look, props.node.danger)}
      checked={props.node.checked}
      disabled={!!props.node.refusal}
      closeOnSelect={closesOnSelect("checkbox")}
      data-menu-id={props.node.id}
      onChange={() => props.run(props.node.run)}
    >
      <Mark kind="check" />
      <span class="menu-row-label">{props.node.label}</span>
      <Reason text={props.node.refusal} />
    </M.CheckboxItem>
  );
}

function Radios<Run>(props: {
  node: MenuRadioGroupNode<Run>;
  run: (run: Run) => void;
  look: MenuLook;
}): JSX.Element {
  // Controlled by the Host's selection: the mark moves when it answers. ""
  // matches no option, so a group the Host marks nothing in shows none.
  const choose = (value: string): void => {
    const option = props.node.options.find((o) => o.value === value);
    if (option) props.run(option.run);
  };
  return (
    <M.RadioGroup
      class="menu-radio-group"
      aria-label={props.node.label}
      data-menu-id={props.node.id}
      value={props.node.selected ?? ""}
      onChange={choose}
    >
      <Index each={props.node.options}>
        {(option) => (
          <M.RadioItem
            class={rowClass(props.look, option().danger)}
            value={option().value}
            disabled={!!(props.node.refusal ?? option().refusal)}
            closeOnSelect={closesOnSelect("radioGroup")}
            data-menu-id={option().id}
          >
            <Mark kind="radio" />
            <span class="menu-row-label">{option().label}</span>
            <Reason text={option().refusal ?? props.node.refusal} />
          </M.RadioItem>
        )}
      </Index>
    </M.RadioGroup>
  );
}

function Cascade<Run>(props: {
  node: MenuSubmenuNode<Run>;
  run: (run: Run) => void;
  look: MenuLook;
}): JSX.Element {
  const [open, setOpen] = createSignal(false);
  let opener: HTMLElement | undefined;
  // Escape and the arrow back close this cascade only, focus on its item
  // (menu_keys.ts); stopped here, before Kobalte's document listener closes
  // every open menu.
  const keys = (el: HTMLElement): void =>
    el.addEventListener("keydown", (e) => {
      if (cascadeKey(e.key, getComputedStyle(el).direction === "rtl") !== "close") return;
      e.preventDefault();
      e.stopPropagation();
      setOpen(false);
      opener?.focus({ preventScroll: true });
    });
  return (
    <M.Sub open={open()} onOpenChange={setOpen} {...CASCADE_FIT}>
      <M.SubTrigger
        ref={(el: HTMLElement) => {
          opener = el;
        }}
        class={rowClass(props.look, props.node.danger, " menu-cascade")}
        disabled={!!props.node.refusal}
        data-menu-id={props.node.id}
      >
        <span class="menu-row-mark" aria-hidden="true" />
        <span class="menu-row-label">{props.node.label}</span>
        <Reason text={props.node.refusal} />
        <span class="menu-row-arrow" aria-hidden="true" />
      </M.SubTrigger>
      <M.Portal>
        <M.SubContent ref={keys} class={`${props.look.panel} menu-panel`}>
          <MenuEntries nodes={props.node.items} run={props.run} look={props.look} />
        </M.SubContent>
      </M.Portal>
    </M.Sub>
  );
}

/** A menu's items, in order. */
export function MenuEntries<Run>(props: EntriesProps<Run>): JSX.Element {
  return (
    <Index each={props.nodes}>
      {(node) => (
        <Switch>
          <Match when={node().kind === "separator"}>
            <M.Separator class={`${props.look.panel}-separator`} />
          </Match>
          <Match when={node().kind === "checkbox" && (node() as MenuCheckboxNode<Run>)}>
            {(n) => <Checkbox node={n()} run={props.run} look={props.look} />}
          </Match>
          <Match when={node().kind === "radioGroup" && (node() as MenuRadioGroupNode<Run>)}>
            {(n) => <Radios node={n()} run={props.run} look={props.look} />}
          </Match>
          <Match when={node().kind === "submenu" && (node() as MenuSubmenuNode<Run>)}>
            {(n) => <Cascade node={n()} run={props.run} look={props.look} />}
          </Match>
          <Match when={node().kind === "action" && (node() as MenuActionNode<Run>)}>
            {(n) => <Action node={n()} run={props.run} look={props.look} />}
          </Match>
        </Switch>
      )}
    </Index>
  );
}
