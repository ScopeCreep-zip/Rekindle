import { type Component, createSignal, For, onCleanup, onMount, Show, Suspense } from "solid-js";
import { handleLoadSettings } from "../actions/settings.actions";
import SkinFrame from "../components/common/SkinFrame";
import PushRelaySettingsSection from "../components/settings/PushRelaySettingsSection";
import Titlebar from "../components/titlebar/Titlebar";
import { startEventStream, subscribeSettingsTab } from "../ipc/channels";
import { commands, type SettingsTab } from "../ipc/commands";
import { hydrateState } from "../stores/hydrate";
import { rovingList } from "../utils/roving_list";
import { setWindowKind } from "../utils/window_kind";
import AboutTab from "./settings/AboutTab";
import AppearanceTab from "./settings/AppearanceTab";
import ApplicationTab from "./settings/ApplicationTab";
import AudioTab from "./settings/AudioTab";
import DevicesTab from "./settings/DevicesTab";
import NotificationsTab from "./settings/NotificationsTab";
import PrivacyTab from "./settings/PrivacyTab";
import ProfileTab from "./settings/ProfileTab";
import VideoTab from "./settings/VideoTab";
import { type SettingsTabSelection, settingsTabSelection } from "./settings_tab_selection";

const TAB_LABELS: { id: SettingsTab; label: string }[] = [
  { id: "profile", label: "Profile" },
  { id: "application", label: "Application" },
  { id: "appearance", label: "Appearance" },
  { id: "notifications", label: "Notifications" },
  { id: "audio", label: "Audio" },
  { id: "video", label: "Video" },
  { id: "privacy", label: "Privacy" },
  { id: "devices", label: "Devices" },
  { id: "mobile", label: "Mobile" },
  { id: "about", label: "About" },
];

/** While mounted (a tab's resources still loading), the panel says it is busy. */
const PanelBusy: Component<{ set: (busy: boolean) => void }> = (props) => {
  onMount(() => props.set(true));
  onCleanup(() => props.set(false));
  return null;
};

const SettingsWindow: Component = () => {
  const [selected, setSelected] = createSignal<SettingsTabSelection>();
  const activeTab = () => selected()?.tab;
  const [panelBusy, setPanelBusy] = createSignal(false);
  let rail: HTMLDivElement | undefined;
  let disposed = false;

  const selection = settingsTabSelection(commands.selectSettingsTab, (next) => {
    if (disposed) return;
    const moveFocus = rail?.contains(document.activeElement);
    setSelected(next);
    if (moveFocus) rail?.querySelector<HTMLElement>(`#settings-tab-${next.tab}`)?.focus();
  });

  onMount(() => {
    // Hydrate global stores read by every tab (identity, preferences).
    void hydrateState();
    handleLoadSettings();

    const unlisten = subscribeSettingsTab(selection.receive);
    const readTab = () =>
      selection.refresh(commands.getSettingsTab).catch(() => {
        console.error("Could not read the Settings tab");
      });
    void startEventStream(() => {
      void hydrateState();
      void readTab();
    }).then(readTab);
    onCleanup(() => {
      disposed = true;
      void unlisten.then((remove) => remove());
    });
  });

  const attachRail = rovingList('[role="tab"]', { orientation: "vertical", preferSelected: true });
  const chooseTab = (tab: SettingsTab) => {
    void selection.choose(tab).catch(() => console.error("Could not select the Settings tab"));
  };

  setWindowKind("settings");
  return (
    <div class="app-frame" data-skin-companion="settings">
      <SkinFrame />
      {/* Architecture §32 a11y — keyboard skip link past tab rail. */}
      <a href="#main-content" class="skip-link">
        Skip to settings content
      </a>
      <Titlebar title="Settings" />
      <div class="settings-body">
        {/* Finding V4: `activeTab` is the one selection; the rail exposes it as
          a WAI-ARIA tablist (WCAG 4.1.2) and the active look keys off
          `aria-selected`, so the painted tab, the read one and the content
          cannot disagree. The rail stands beside the panel, one category
          per row as in Xfire's Options dialog, so every tab stays in view at
          the window's size (Linux #83: a top strip wrapped 6+4). */}
        <div
          ref={(element) => {
            rail = element;
            attachRail(element);
          }}
          data-settings-tab-revision={selected()?.revision}
          class="form-tabs settings-rail"
          role="tablist"
          aria-orientation="vertical"
          aria-label="Settings sections"
        >
          <For each={TAB_LABELS}>
            {(tab) => (
              <button
                type="button"
                role="tab"
                id={`settings-tab-${tab.id}`}
                aria-selected={activeTab() === tab.id}
                aria-controls="main-content"
                class={`form-tab ${activeTab() === tab.id ? "form-tab-active" : ""}`}
                onFocus={() => {
                  if (activeTab() !== tab.id) chooseTab(tab.id);
                }}
                onClick={() => chooseTab(tab.id)}
              >
                {tab.label}
              </button>
            )}
          </For>
        </div>
        <div
          class="settings-content"
          id="main-content"
          tabindex="0"
          role="tabpanel"
          aria-labelledby={activeTab() && `settings-tab-${activeTab()}`}
          aria-busy={panelBusy() ? "true" : undefined}
        >
          <Show when={activeTab() === "profile"}>
            {/* Profile's resources load under their own boundary: the rail and
              this panel stay mounted (focus keeps its place), and the panel
              is aria-busy until Profile renders. */}
            <Suspense fallback={<PanelBusy set={setPanelBusy} />}>
              <ProfileTab />
            </Suspense>
          </Show>
          <Show when={activeTab() === "application"}>
            <ApplicationTab />
          </Show>
          <Show when={activeTab() === "appearance"}>
            <AppearanceTab />
          </Show>
          <Show when={activeTab() === "notifications"}>
            <NotificationsTab />
          </Show>
          <Show when={activeTab() === "audio"}>
            <AudioTab />
          </Show>
          <Show when={activeTab() === "video"}>
            <VideoTab />
          </Show>
          <Show when={activeTab() === "privacy"}>
            <PrivacyTab />
          </Show>
          <Show when={activeTab() === "devices"}>
            <DevicesTab />
          </Show>
          <Show when={activeTab() === "mobile"}>
            <PushRelaySettingsSection />
          </Show>
          <Show when={activeTab() === "about"}>
            <AboutTab />
          </Show>
        </div>
      </div>
    </div>
  );
};

export default SettingsWindow;
