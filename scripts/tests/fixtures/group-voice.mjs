import { createComponent, flush } from "solid-js";
import { render } from "@solidjs/web";
import SkinTreeWindow from "../../../src/components/skin-tree/SkinTreeWindow.tsx";
import { startEventStream, subscribeSkinSignals } from "../../../src/ipc/channels/subscriptions.ts";
import { setSkinSignals } from "../../../src/stores/skin-signals.store.ts";
export async function subscribe() {
  await subscribeSkinSignals(setSkinSignals);
  await startEventStream();
}
export function mount(shell) {
  const dispose = render(() => createComponent(SkinTreeWindow, {
    shell, views: () => null, communities: () => null,
  }), document.body);
  flush();
  return dispose;
}
export { flush };
