import { batch, type Component, createSignal, Show } from "solid-js";
import type { DeviceReEnrolNotice } from "../../ipc/channels/community_governance_events";
import { commands } from "../../ipc/commands";
import { isCommandError } from "../../ipc/commands/dto";
import { communityState, setCommunityState } from "../../stores/community.store";
import { applyDeviceReEnrolRead, deviceReEnrolMark } from "../../stores/device_reenrol.store";
import { errorMessage } from "../../utils/error";

/** The Host's device notice in the main pane or the control in Settings. */
const CommunityDeviceStatus: Component<{ communityId: string; notice?: DeviceReEnrolNotice }> = (
  props
) => {
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);
  // Both places can be open in one window: each names its own elements.
  const place = (): string => (props.notice ? "notice" : "settings");
  const statusId = (): string => `community-device-status-${place()}`;
  const control = () => {
    const row = communityState.communities[props.communityId];
    return row?.withdrawn ? null : row?.deviceReEnrol;
  };
  const actionAvailable = (): boolean =>
    props.notice ? props.notice.actionAvailable : control()?.disabledReason === null;

  async function enrol(): Promise<void> {
    if (!actionAvailable() || busy()) return;
    setBusy(true);
    setError(null);
    const mark = deviceReEnrolMark(props.communityId);
    try {
      await commands.communityDeviceEnrol(props.communityId);
      const detail = (await commands.getCommunityDetails()).find((d) => d.id === props.communityId);
      if (detail)
        batch(() => {
          setCommunityState("communities", props.communityId, "deviceStatus", detail.deviceStatus);
          applyDeviceReEnrolRead(props.communityId, mark, detail.deviceReEnrol);
        });
    } catch (e) {
      if (!(isCommandError(e) && e.type === "cancelled")) setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Show when={control()}>
      {(c) => {
        const text = (): string =>
          props.notice ? props.notice.text : (c().disabledReason ?? c().statusText);
        const disabled = (): boolean => busy() || !actionAvailable();
        return (
          <div class="community-device-status">
            <span
              class="community-device-notice"
              classList={{
                "community-device-needs-reenrol":
                  (props.notice ? props.notice.tone : c().notice?.tone) === "danger",
              }}
              data-device-status={communityState.communities[props.communityId]?.deviceStatus}
              role="status"
              id={statusId()}
            >
              {text()}
            </span>
            <button
              type="button"
              class="form-btn-secondary community-device-enrol"
              disabled={disabled()}
              aria-disabled={disabled()}
              aria-busy={busy()}
              aria-describedby={actionAvailable() ? undefined : statusId()}
              title={actionAvailable() ? undefined : text()}
              onClick={() => void enrol()}
            >
              {c().label}
            </button>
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
