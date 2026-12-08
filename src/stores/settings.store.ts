import { createStore } from "solid-js/store";
import type { NotificationContent } from "../ipc/commands";

export interface SettingsState {
  notifications: boolean;
  soundEnabled: boolean;
  autoStart: boolean;
  startMinimized: boolean;
  showGameActivity: boolean;
  autoAwayMinutes: number;
  /** W11.3 — when ON, accepting a new friend request also volunteers
   *  a Strand Relay route for that friend (architecture §13). OFF by
   *  default; explicit consent gate per the vulnerable-user threat
   *  model. Per-friend, never network-wide. */
  autoVolunteerRelayForNewFriends: boolean;
  /** W12.2 — gates the synthesized ring on incoming calls and the
   *  ringback on outgoing calls. Independent from `soundEnabled`
   *  (which only covers message notification sounds) so the user can
   *  silence message dings while still hearing call rings, or vice
   *  versa. */
  ringtoneEnabled: boolean;
  /** Linear volume for ringtone / ringback / busy tone, [0, 1]. */
  ringtoneVolume: number;
  /** Suppress OS notifications + message-arrival sounds while a call
   *  is active so a noisy chat doesn't distract the participants.
   *  In-app modals still surface. */
  inCallDndAutoEnable: boolean;
  /** What an OS notification shows (the Host applies it). */
  notificationContent: NotificationContent;
}

const [settingsState, setSettingsState] = createStore<SettingsState>({
  notifications: true,
  soundEnabled: true,
  autoStart: false,
  startMinimized: true,
  showGameActivity: true,
  autoAwayMinutes: 10,
  autoVolunteerRelayForNewFriends: false,
  ringtoneEnabled: true,
  ringtoneVolume: 0.4,
  inCallDndAutoEnable: true,
  notificationContent: "nameOnly",
});

export { setSettingsState, settingsState };
