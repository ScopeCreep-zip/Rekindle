import { type Component, createSignal, onMount, Show } from "solid-js";
import DeviceRadioGroup from "../../components/common/DeviceRadioGroup";
import { useMediaDevicePreferences } from "../../hooks/useMediaDevicePreferences";
import { commands } from "../../ipc/commands";
import { errorMessage } from "../../utils/error";

/** One camera choice: the webview deviceId when the webview path lists
 *  it, and the label both paths resolve by. */
interface CameraOption {
  deviceId: string | null;
  label: string;
}

const VideoTab: Component = () => {
  const media = useMediaDevicePreferences();
  const [cameras, setCameras] = createSignal<CameraOption[]>([]);
  const [videoEnumError, setVideoEnumError] = createSignal<string | null>(null);
  const [native, setNative] = createSignal(false);

  // Where the backend owns the camera (native capture), the list comes
  // from the backend's device monitor and this window never opens the
  // camera: a second client of the device can change its capture format
  // under a running call (macOS AVCaptureDevice.activeFormat), and V4L2
  // allows one opener. The webview path needs one getUserMedia grant in
  // THIS window before labels populate; the temporary stream stops at once.
  async function refreshDevices(): Promise<void> {
    setVideoEnumError(null);
    // A failure is reported, not read as "no native capture": a missing
    // grant once made this window fall back silently (plan C7.28).
    const nativeAvailable = await commands.nativeVideoCaptureAvailable().catch((e: unknown) => {
      setVideoEnumError(`Could not check for native camera capture: ${errorMessage(e)}`);
      return null;
    });
    if (nativeAvailable === null) return;
    setNative(nativeAvailable);
    if (nativeAvailable) {
      try {
        const devices = await commands.listNativeVideoDevices();
        setCameras(
          devices
            .map((d) => d.displayName)
            .filter((label) => label)
            .map((label) => ({ deviceId: null, label }))
        );
      } catch (e) {
        const msg = errorMessage(e);
        setVideoEnumError(msg);
        void commands.reportMediaCaptureError("settings-enumerate", msg);
      }
      return;
    }
    try {
      const stream = await navigator.mediaDevices.getUserMedia({
        video: true,
        audio: false,
      });
      stream.getTracks().forEach((track) => {
        track.stop();
      });
    } catch (e) {
      const msg = e instanceof Error ? `${e.name}: ${e.message}` : errorMessage(e);
      setVideoEnumError(msg);
      void commands.reportMediaCaptureError("settings-enumerate", msg);
    }
    try {
      const devices = await navigator.mediaDevices.enumerateDevices();
      setCameras(
        devices
          .filter((d) => d.kind === "videoinput")
          .map((d) => ({
            deviceId: d.deviceId,
            label: d.label || `Camera ${d.deviceId.slice(0, 6)}`,
          }))
      );
    } catch (inner) {
      console.error("Failed to enumerate video devices:", inner);
    }
  }

  onMount(() => void refreshDevices());

  /** The option key: deviceId on the webview path, label on native. */
  const keyOf = (option: CameraOption): string =>
    option.deviceId === null ? `label:${option.label}` : `id:${option.deviceId}`;
  const choices = () => [...new Map(cameras().map((camera) => [keyOf(camera), camera])).values()];

  function choose(key: string): void {
    const camera = choices().find((c) => keyOf(c) === key);
    if (key !== "" && !camera) return;
    void media.select({
      camera: {
        id: camera?.deviceId ?? null,
        label: camera?.label ?? null,
      },
    });
  }

  const selectedKey = (id: string | null, label: string | null): string => {
    if (id === null && label === null) return "";
    const match =
      choices().find((c) => id !== null && c.deviceId === id) ??
      choices().find((c) => c.label === label);
    return match ? keyOf(match) : "saved";
  };

  return (
    <>
      <div class="settings-section-title">Camera</div>
      <Show when={media.error()}>
        {(text) => (
          <div class="settings-hint" role="alert">
            {text()}
          </div>
        )}
      </Show>
      <Show when={media.preferences()}>
        {(prefs) => (
          <DeviceRadioGroup
            id="settings-camera-label"
            label="Camera Device"
            selected={selectedKey(prefs().videoDeviceId, prefs().videoDeviceLabel)}
            selectedLabel={prefs().videoDeviceLabel ?? prefs().videoDeviceId ?? undefined}
            devices={choices().map((c) => ({ value: keyOf(c), label: c.label }))}
            busy={media.busy()}
            choose={choose}
          />
        )}
      </Show>
      <Show when={cameras().length === 0 || videoEnumError()}>
        <button type="button" class="form-button" onClick={() => void refreshDevices()}>
          Request camera access / refresh devices
        </button>
      </Show>
      <Show when={videoEnumError()}>
        <div class="settings-hint">
          Camera access failed: {videoEnumError()} — the device list stays empty until access
          succeeds (also logged to the app terminal).
        </div>
      </Show>
      <div class="settings-hint">
        <Show when={native()} fallback="Selection applies to the next outgoing video call.">
          A camera already on in a call switches to the selection.
        </Show>{" "}
        Screen sharing uses the OS picker.
      </div>
    </>
  );
};

export default VideoTab;
