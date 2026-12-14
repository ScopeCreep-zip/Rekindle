import { type Component, For, Show } from "solid-js";
import type { GroupRingStatus } from "../../ipc/commands/types";

const GroupRingLegs: Component<{ status: GroupRingStatus | undefined }> = (props) => (
  <Show when={props.status}>
    {(status) => (
      <ul
        class="group-ring-legs"
        data-call-id={status().callId}
        aria-label="Ring status"
        aria-live="polite"
      >
        <For each={status().legs}>
          {(leg) => (
            <li>
              <span>{leg.displayName}</span>
              <span data-ring-state={leg.state}>
                {leg.state === "confirmed"
                  ? "Ringing"
                  : leg.state === "notReached"
                    ? "Not reached"
                    : leg.state === "withdrawn"
                      ? "Ended"
                      : "Calling…"}
              </span>
            </li>
          )}
        </For>
      </ul>
    )}
  </Show>
);

export default GroupRingLegs;
