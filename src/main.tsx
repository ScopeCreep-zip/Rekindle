/* @refresh reload */

import { createSignal, lazy, Match, onMount, Suspense, Switch } from "solid-js";
import { render } from "solid-js/web";
import "./styles/global.css";
import AnnounceRegion from "./components/common/AnnounceRegion";
import IntentDialog from "./components/common/IntentDialog";
import KeyboardShortcutsDialog from "./components/common/KeyboardShortcutsDialog";
import LocalSearchPanel from "./components/common/LocalSearchPanel";
import ToastContainer from "./components/common/Toast";
import { useAppearanceChord } from "./hooks/useAppearanceChord";
import { useSkin } from "./hooks/useSkin";
import { useWindowInactive } from "./hooks/useWindowInactive";
import { resyncNodeTimeWhenShown, syncNodeTime } from "./ipc/node_time";

// Lazy-load window components so each webview only compiles
// the module tree it actually renders (login → 1 tree, not 6).
const LoginWindow = lazy(() => import("./windows/LoginWindow"));
const BuddyListWindow = lazy(() => import("./windows/BuddyListWindow"));
const ChatWindow = lazy(() => import("./windows/ChatWindow"));
const CommunityWindow = lazy(() => import("./windows/CommunityWindow"));
const SettingsWindow = lazy(() => import("./windows/SettingsWindow"));
const ProfileWindow = lazy(() => import("./windows/ProfileWindow"));
const CallWindow = lazy(() => import("./windows/CallWindow"));
const SkinEditorWindow = lazy(() => import("./windows/SkinEditorWindow"));
const SkinPopupWindow = lazy(() => import("./windows/SkinPopupWindow"));

const UnknownRoute = lazy(() => import("./windows/UnknownRoute"));

/// Each window opens its own event stream once its handlers are registered
/// (`startEventStream`); the call shell and notification ownership live in
/// the buddy list.
function App() {
  const [route, setRoute] = createSignal(window.location.pathname);
  // Every window's skin regions follow its focus (plan E7.7.2).
  useWindowInactive();
  // Every window shows the device's skin and follows its changes.
  useSkin();
  // Mod+, opens Appearance from any window (plan SK14).
  useAppearanceChord(route);

  onMount(() => {
    setRoute(window.location.pathname);
  });

  return (
    <>
      {/* Architecture §32 a11y — module-level announce regions for
       * transient status messages. Mounted once per webview so the
       * `announce(...)` helper from AnnounceRegion.tsx always has a
       * live region to write into, regardless of which window is
       * currently rendered by the route Switch. */}
      <AnnounceRegion />
      {/* Every window renders the review of its own Host calls (ADR 0019)
       * and the undo offer of what ran, so both mount once here. */}
      <IntentDialog />
      <ToastContainer />
      {/* The keyboard-shortcuts help (wiring guide §13f), Mod+/ in any window. */}
      <KeyboardShortcutsDialog />
      {/* The skin's Search (plan E7.2 G11), in the scope the Host picks. */}
      <LocalSearchPanel />
      <Suspense>
        <Switch fallback={<UnknownRoute />}>
          <Match when={route() === "/login"}>
            <LoginWindow />
          </Match>
          <Match when={route() === "/buddy-list"}>
            <BuddyListWindow />
          </Match>
          <Match when={route().startsWith("/chat")}>
            <ChatWindow />
          </Match>
          <Match when={route().startsWith("/community")}>
            <CommunityWindow />
          </Match>
          <Match when={route() === "/settings"}>
            <SettingsWindow />
          </Match>
          <Match when={route().startsWith("/profile")}>
            <ProfileWindow />
          </Match>
          <Match when={route().startsWith("/call")}>
            <CallWindow />
          </Match>
          <Match when={route() === "/skin-editor"}>
            <SkinEditorWindow />
          </Match>
          <Match when={route().startsWith("/popup/")}>
            <SkinPopupWindow />
          </Match>
        </Switch>
      </Suspense>
    </>
  );
}

// Everything drawn may show a date or a countdown, so the node's time comes
// first.
void syncNodeTime().then(() => {
  resyncNodeTimeWhenShown();
  render(() => <App />, document.getElementById("root")!);
});
