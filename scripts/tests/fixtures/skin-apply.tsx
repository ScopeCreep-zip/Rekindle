import { render } from "@solidjs/web";
import { Show } from "solid-js";
import SkinTreeWindow from "../../../src/components/skin-tree/SkinTreeWindow";
import { skinSheetLinked, skinShell, useSkin } from "../../../src/hooks/useSkin";
import { startEventStream } from "../../../src/ipc/channels";
import { communityState } from "../../../src/stores/community.store";
import { friendsState } from "../../../src/stores/friends.store";
import { hydrateState } from "../../../src/stores/hydrate";

/** @public Called by the Node harness through Vite's generated bundle. */
export function mount(root: HTMLElement) {
  const dispose = render(() => {
    useSkin();
    void startEventStream();
    return (
      <div class="app-frame" data-skin-frame="main">
        <Show keyed when={skinShell("main")}>
          {(shell) => <SkinTreeWindow shell={shell} views={() => null} communities={() => null} />}
        </Show>
      </div>
    );
  }, root);
  return { dispose, skinSheetLinked, hydrateState, friendsState, communityState };
}
