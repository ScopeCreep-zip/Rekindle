import type { JSX } from "@solidjs/web";
import { Portal } from "@solidjs/web";
import {
  type Component,
  children,
  createContext,
  createEffect,
  createSignal,
  onCleanup,
  Show,
  useContext,
} from "solid-js";
import type { SlotKey } from "../../ipc/commands/dto_skin_tree";
import { fitChatArea } from "./chat_area";

/**
 * The places a skin tree lays for the shell's own content (plan SK17-2, the
 * chat window as a skin tree): the pack's ChatWindow tiles `TypingMessage`,
 * `ChatArea`, `ChatEdit`, its send button and its InfoView button. The Host
 * serves a node for each it lays (`NodeRole` `slot`); the shell mounts its
 * part there.
 */
export type { SlotKey };

interface SlotTargets {
  target: (key: SlotKey) => HTMLElement | undefined;
  register: (key: SlotKey, el: HTMLElement) => () => void;
}

// Trees outside chat and community windows can render without a slot provider.
const SlotContext = createContext<SlotTargets | null>(null);

/**
 * The slot elements of the tree inside it: the tree's slot nodes register
 * themselves, and every `SlotMount` below reads them.
 */
export const SlotProvider: Component<{ children: JSX.Element }> = (props) => {
  const [targets, setTargets] = createSignal<Partial<Record<SlotKey, HTMLElement>>>({});
  const value: SlotTargets = {
    target: (key) => targets()[key],
    register(key, el) {
      setTargets((targets) => ({ ...targets, [key]: el }));
      // A replacement tree can register its element before the old tree's
      // cleanup runs. Only the registration that owns the slot can clear it.
      return () =>
        setTargets((targets) => (targets[key] === el ? { ...targets, [key]: undefined } : targets));
    },
  };
  return <SlotContext value={value}>{props.children}</SlotContext>;
};

/** A slot node's element is the target for the corresponding shell content. */
export const SlotTarget: Component<{
  slot: SlotKey;
  attrs: Record<string, unknown>;
  children: JSX.Element;
}> = (props) => {
  const register = useContext(SlotContext)?.register;
  const key = props.slot;
  const [element, setElement] = createSignal<HTMLElement>();
  if (key === "chatArea") {
    createEffect(element, (el) => {
      if (!el) return;
      let live = true;
      let stop: (() => void) | undefined;
      queueMicrotask(() => {
        if (live) stop = fitChatArea(el);
      });
      return () => {
        live = false;
        stop?.();
      };
    });
  }
  let unregister: (() => void) | undefined;
  onCleanup(() => unregister?.());
  return (
    <div
      {...props.attrs}
      ref={(el) => {
        unregister = register?.(key, el);
        if (key === "chatArea") setElement(el);
      }}
    >
      {props.children}
    </div>
  );
};

/**
 * The shell's part for slot `key`: inside the tree's slot node when the
 * window's tree lays one, else where it stands (a window without a tree, or
 * a pack that lays no such slot). A portal keeps the part's own reactive
 * owner, so its state and handlers are the chat's wherever it is drawn.
 *
 * The part is created once (`children` resolves it): the fallback and the
 * portal draw the same nodes, so a part drawn in place before the tree's
 * slot registers keeps its state (a draft typed in the composer) when it
 * moves into the slot. The portal's container (`skin-slot-mount`) takes the
 * slot's whole box as a flex column, so a part that grows (`flex: 1`)
 * fills the slot, and one window mounts each slot once.
 */
export const SlotMount: Component<{ slot: SlotKey; children: JSX.Element }> = (props) => {
  const slots = useContext(SlotContext);
  const target = (): HTMLElement | undefined => slots?.target(props.slot);
  const part = children(() => props.children);
  return (
    <Show when={target()} fallback={part()}>
      {(el) => (
        <Portal mount={el()}>
          <div class="skin-slot-mount">{part()}</div>
        </Portal>
      )}
    </Show>
  );
};
