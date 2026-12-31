import { type Accessor, createEffect, createSignal, onCleanup } from "solid-js";
import { nodeNowMs } from "../ipc/node_time";

/** The node's time as a signal that ticks every `everyMs` while `active`
 *  holds, for a countdown or a timer on screen. It only redraws: what
 *  expires is the Host's to end. */
export function useNodeNow(active: Accessor<boolean>, everyMs = 1000): Accessor<number> {
  const [now, setNow] = createSignal(nodeNowMs());
  createEffect(() => {
    if (!active()) return;
    setNow(nodeNowMs());
    const ticker = setInterval(() => setNow(nodeNowMs()), everyMs);
    onCleanup(() => clearInterval(ticker));
  });
  return now;
}
