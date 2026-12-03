import type { NetworkStatus } from "../ipc/commands";
import { commands } from "../ipc/commands";
import { asImageKind } from "../ipc/commands/system";
import type { SettingsState } from "../stores/settings.store";
import { setSettingsState } from "../stores/settings.store";
import { addToast } from "../stores/toast.store";
import { errorMessage } from "../utils/error";

export async function handleLoadSettings(): Promise<void> {
  try {
    const prefs = await commands.getPreferences();
    setSettingsState((draft) => {
      Object.assign(draft, {
        notifications: prefs.notificationsEnabled,
        soundEnabled: prefs.notificationSound,
        autoStart: prefs.autoStart,
        startMinimized: prefs.startMinimized,
        showGameActivity: prefs.gameDetectionEnabled,
        autoAwayMinutes: prefs.autoAwayMinutes,
        autoVolunteerRelayForNewFriends: prefs.autoVolunteerRelayForNewFriends ?? false,
        ringtoneEnabled: prefs.ringtoneEnabled ?? true,
        ringtoneVolume: prefs.ringtoneVolume ?? 0.4,
        inCallDndAutoEnable: prefs.inCallDndAutoEnable ?? true,
        notificationContent: prefs.notificationContent ?? "nameOnly",
      });
    });
  } catch (e) {
    // A refusal is shown in the Host's words, never swallowed.
    addToast(`Settings not read: ${String(e)}`, "error");
  }
}

export async function handleSaveSettings(settings: Partial<SettingsState>): Promise<void> {
  try {
    const currentPrefs = await commands.getPreferences();
    const updated = {
      ...currentPrefs,
      ...(settings.notifications !== undefined && {
        notificationsEnabled: settings.notifications,
      }),
      ...(settings.soundEnabled !== undefined && {
        notificationSound: settings.soundEnabled,
      }),
      ...(settings.autoStart !== undefined && {
        autoStart: settings.autoStart,
      }),
      ...(settings.startMinimized !== undefined && {
        startMinimized: settings.startMinimized,
      }),
      ...(settings.autoVolunteerRelayForNewFriends !== undefined && {
        autoVolunteerRelayForNewFriends: settings.autoVolunteerRelayForNewFriends,
      }),
      ...(settings.ringtoneEnabled !== undefined && {
        ringtoneEnabled: settings.ringtoneEnabled,
      }),
      ...(settings.ringtoneVolume !== undefined && {
        ringtoneVolume: settings.ringtoneVolume,
      }),
      ...(settings.inCallDndAutoEnable !== undefined && {
        inCallDndAutoEnable: settings.inCallDndAutoEnable,
      }),
      ...(settings.notificationContent !== undefined && {
        notificationContent: settings.notificationContent,
      }),
    };
    await commands.setPreferences(updated);
    setSettingsState((draft) => {
      Object.assign(draft, settings);
    });
  } catch (e) {
    addToast(`Settings not changed: ${String(e)}`, "error");
  }
}

/// Auto-away's threshold (0 off): the Host stores it and applies it at once
/// (an auto-away whose reason went ends), answering what it stored.
export async function handleSetAutoAway(minutes: number): Promise<void> {
  try {
    const prefs = await commands.setAutoAway(minutes);
    setSettingsState((draft) => {
      Object.assign(draft, { autoAwayMinutes: prefs.autoAwayMinutes });
    });
  } catch (e) {
    addToast(`Auto-away not changed: ${errorMessage(e)}`, "error");
  }
}

/// Turn game detection on or off: the Host starts or stops its scanner at
/// once and answers with what it stored, which the switch shows.
export async function handleSetGameDetection(enabled: boolean): Promise<void> {
  try {
    const prefs = await commands.setGameDetection(enabled);
    setSettingsState((draft) => {
      Object.assign(draft, { showGameActivity: prefs.gameDetectionEnabled });
    });
  } catch (e) {
    addToast(`Game detection not changed: ${String(e)}`, "error");
  }
}

/// Set our avatar from a picked file's bytes and MIME type. A format the
/// Host does not accept, or a refused upload, is shown; `true` on success.
export async function handleSetAvatar(avatarData: number[], mime: string): Promise<boolean> {
  const kind = asImageKind(mime);
  if (!kind) {
    addToast("That picture can't be used: choose a PNG, JPEG, or GIF.", "error");
    return false;
  }
  try {
    await commands.setAvatar(avatarData, kind);
    return true;
  } catch (e) {
    addToast(`Avatar not changed: ${String(e)}`, "error");
    return false;
  }
}

/// Whether an update is available; `null` when the check failed, which is
/// shown in the Host's words (never read as "up to date").
export async function handleCheckForUpdates(): Promise<boolean | null> {
  try {
    return await commands.checkForUpdates();
  } catch (e) {
    addToast(`Update check failed: ${String(e)}`, "error");
    return null;
  }
}

export async function handleGetNetworkStatus(): Promise<NetworkStatus | null> {
  try {
    return await commands.getNetworkStatus();
  } catch (e) {
    addToast(`Network status not read: ${String(e)}`, "error");
    return null;
  }
}

export async function handleGetGameStatus(): ReturnType<typeof commands.getGameStatus> {
  try {
    return await commands.getGameStatus();
  } catch (e) {
    addToast(`Game status not read: ${String(e)}`, "error");
    return null;
  }
}
