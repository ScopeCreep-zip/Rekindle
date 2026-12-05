import { type Component, createSignal, Show } from "solid-js";
import { commands } from "../../ipc/commands";
import { isCommandError } from "../../ipc/commands/dto";
import { communityState, setCommunityState } from "../../stores/community.store";
import { applyDeviceReEnrolRead, deviceReEnrolMark } from "../../stores/device_reenrol.store";
import { getRecordEntry } from "../../stores/record-entry";
import { errorMessage } from "../../utils/error";

/**
 * This device's standing in the community (plan E3.2, ADR 0022 rule 4,
 * S7d-keys.10): the Host's re-enrol control (`deviceReEnrol`), shown in the
 * community's main pane and in Community Settings. The Host supplies
 * its label and the explanation, with a disabled reason taking precedence.
 * The button is never hidden: it is disabled whenever the Host gives a
 * reason (an enrolled device; a re-enrolment already waiting for catch-up),
 * and the reason is shown beside it. A press enrols through the Host's
 * review (`CommunityDeviceEnrol`, TrustChanging), then reads the Host's
 * view again; a press the Host refuses shows the Host's message.
 *
 * `notice`: the main pane's placement; otherwise the Settings row.
 */
const CommunityDeviceStatus: Component<{ communityId: string; notice?: boolean }> = (props) => {
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);
  // Both places can be open in one window: each names its own elements.
  const place = (): string => (props.notice ? "notice" : "settings");
  const statusId = (): string => `community-device-status-${place()}`;
  const reasonId = (): string => `community-device-reason-${place()}`;
  const control = () => {
    const row = communityState.communities[props.communityId];
    return row?.withdrawn ? null : row?.deviceReEnrol;
  };

  async function enrol(): Promise<void> {
    if (control()?.disabledReason !== null || busy()) return;
    setBusy(true);
    setError(null);
    const mark = deviceReEnrolMark(props.communityId);
    try {
      await commands.communityDeviceEnrol(props.communityId);
      const detail = (await commands.getCommunityDetails()).find((d) => d.id === props.communityId);
      if (detail) {
        setCommunityState((draft) => {
          getRecordEntry(draft.communities, props.communityId).deviceStatus = detail.deviceStatus;
        });
        applyDeviceReEnrolRead(props.communityId, mark, detail.deviceReEnrol);
      }
    } catch (e) {
      if (!(isCommandError(e) && e.type === "cancelled")) setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Show when={control()}>
      {(c) => {
        const disabled = (): boolean => busy() || c().disabledReason !== null;
        // A reason that is the status text itself is described by that one element.
        const separateReason = () =>
          c().disabledReason !== null && c().disabledReason !== c().statusText;
        return (
          <div class="community-device-status">
            <span
              class={[
                "community-device-notice",
                c().disabledReason === null &&
                  communityState.communities[props.communityId]?.deviceStatus === "needsReenrol" &&
                  "community-device-needs-reenrol",
              ]}
              role="status"
              id={statusId()}
            >
              {c().statusText}
            </span>
            <button
              type="button"
              class="form-btn-secondary community-device-enrol"
              disabled={disabled()}
              aria-disabled={disabled() ? "true" : "false"}
              aria-busy={busy() ? "true" : "false"}
              aria-describedby={
                c().disabledReason === null
                  ? undefined
                  : separateReason()
                    ? `${statusId()} ${reasonId()}`
                    : statusId()
              }
              title={c().disabledReason ?? undefined}
              onClick={() => void enrol()}
            >
              {c().label}
            </button>
            <Show when={separateReason()}>
              <span class="community-device-notice" id={reasonId()}>
                {c().disabledReason}
              </span>
            </Show>
            <Show when={error()}>
              {(message) => (
                <span class="form-error" role="alert">
                  {message()}
                </span>
              )}
            </Show>
          </div>
        );
      }}
    </Show>
  );
};

export default CommunityDeviceStatus;
