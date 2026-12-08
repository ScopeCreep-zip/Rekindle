import { type Component, createResource, createUniqueId, For, Show, Suspense } from "solid-js";
import { useMediaDevicePreferences } from "../../hooks/useMediaDevicePreferences";
import { type AudioDeviceInfo, commands } from "../../ipc/commands";
import { errorMessage } from "../../utils/error";
import DeviceRadioGroup from "../common/DeviceRadioGroup";
import FormField from "../common/FormField";

const options = (devices: AudioDeviceInfo[]) =>
  devices.map((d) => ({ value: d.id, label: `${d.name}${d.isDefault ? " (default)" : ""}` }));

const AudioDeviceChoices: Component<{ showChannels?: boolean }> = (props) => {
  const id = createUniqueId();
  const media = useMediaDevicePreferences();
  const [devices] = createResource(async () => {
    try {
      return await commands.listAudioDevices();
    } catch (e) {
      media.setError(errorMessage(e));
      return undefined;
    }
  });

  const input = () => {
    const value = media.preferences()?.inputDevice;
    return devices()?.inputDevices.find((d) => (value === null ? d.isDefault : d.id === value));
  };

  async function toggleChannel(device: AudioDeviceInfo, index: number): Promise<void> {
    const prefs = media.preferences();
    if (!prefs) return;
    const all = Array.from({ length: device.channels }, (_, i) => i);
    const current = prefs.inputChannels[device.id] ?? all;
    const next = current.includes(index)
      ? current.filter((c) => c !== index)
      : [...current, index].sort((a, b) => a - b);
    if (next.length === 0) return;
    try {
      await commands.setInputChannels(device.id, next.length === all.length ? [] : next);
      await media.refetch();
    } catch (e) {
      media.setError(errorMessage(e));
    }
  }

  return (
    <>
      <Show when={media.error()}>
        {(text) => (
          <div class="settings-hint" role="alert">
            {text()}
          </div>
        )}
      </Show>
      {/* Its own boundary: mounted after the window rendered (the call panel's
          collapsed row), reading the resources would otherwise suspend the
          window's root boundary and blank the whole window. */}
      <Suspense
        fallback={
          <div class="settings-hint" role="status">
            Loading devices…
          </div>
        }
      >
        <Show when={devices()}>
          {(hardware) => (
            <Show when={media.preferences()}>
              {(prefs) => (
                <>
                  <DeviceRadioGroup
                    id={`settings-input-device-label-${id}`}
                    label="Input Device"
                    selected={prefs().inputDevice ?? ""}
                    devices={options(hardware().inputDevices)}
                    busy={media.busy()}
                    choose={(value) => void media.select({ input: { id: value || null } })}
                  />
                  <Show when={props.showChannels && input()}>
                    {(device) => (
                      <Show when={device().channels > 1}>
                        <FormField label="Input Channels">
                          <For each={Array.from({ length: device().channels }, (_, i) => i)}>
                            {(index) => (
                              <label class="settings-option">
                                <input
                                  type="checkbox"
                                  checked={
                                    prefs().inputChannels[device().id]?.includes(index) ?? true
                                  }
                                  onClick={(event) => {
                                    event.preventDefault();
                                    void toggleChannel(device(), index);
                                  }}
                                />
                                <span class="buddy-name">Input {index + 1}</span>
                              </label>
                            )}
                          </For>
                        </FormField>
                      </Show>
                    )}
                  </Show>
                  <DeviceRadioGroup
                    id={`settings-output-device-label-${id}`}
                    label="Output Device"
                    selected={prefs().outputDevice ?? ""}
                    devices={options(hardware().outputDevices)}
                    busy={media.busy()}
                    choose={(value) => void media.select({ output: { id: value || null } })}
                  />
                </>
              )}
            </Show>
          )}
        </Show>
      </Suspense>
    </>
  );
};

export default AudioDeviceChoices;
