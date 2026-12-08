import { createResource, createSignal } from "solid-js";
import { commands, type MediaDeviceChoice } from "../ipc/commands";
import { errorMessage } from "../utils/error";

/** Read and render the Host's local device preferences. */
export function useMediaDevicePreferences() {
  const [error, setError] = createSignal<string | null>(null);
  const [busy, setBusy] = createSignal(false);
  const [preferences, { mutate, refetch }] = createResource(async () => {
    try {
      return await commands.getMediaDevicePreferences();
    } catch (e) {
      setError(errorMessage(e));
      return undefined;
    }
  });

  async function select(choice: MediaDeviceChoice): Promise<void> {
    if (busy()) return;
    setBusy(true);
    setError(null);
    try {
      mutate(await commands.setMediaDevice(choice));
    } catch (e) {
      setError(errorMessage(e));
      // A live device can fail to open after the preference was saved.
      await refetch();
    } finally {
      setBusy(false);
    }
  }

  return { preferences, busy, error, setError, refetch, select };
}
