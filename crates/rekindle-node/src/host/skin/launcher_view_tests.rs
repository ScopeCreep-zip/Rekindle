//! A pack popup with no views of its own opens on the view its launcher
//! shows (plan SK2-N4): StealthX's MainMenuPopup rail pages the buddy
//! list's views, so its signals carry the view the buddy list shows
//! (`SkinSignalSet::launcher_view`), from its first set and as the buddy
//! list switches. `SearchFor` follows the same record (`Views::scope`).

use rekindle_ipc::protocol::{IpcRequest, IpcResponse};
use rekindle_ipc::{Caller, HostApi};
use rekindle_types::dto::local_search::LocalSearchScope;
use rekindle_types::dto::skin_action::{EngineView, SkinAction};
use rekindle_types::dto::skin_run::{ShellOp, SkinRun};
use rekindle_types::dto::skin_signals::SkinSignalSet;
use rekindle_types::subscription_events::{StreamFrame, SubscriptionEvent, SystemEvent};

use super::capability::SkinWorld;
use super::signals::{window_sets, Inputs};
use super::SkinState;
use crate::host::test_fixtures::{create_ann, offline_host};
use crate::host::Host;

const LAUNCHER: &str = "buddy-list";
const POPUP: &str = "popup-buddy-list-MainMenuPopup";

fn sets(skin: &SkinState, inputs: &Inputs) -> std::collections::BTreeMap<String, SkinSignalSet> {
    window_sets(
        inputs,
        &skin.selection,
        &skin.launchers,
        &skin.views,
        &SkinWorld::default(),
        |_| None,
    )
}

#[test]
fn a_popups_signals_carry_the_view_its_launcher_shows() {
    let skin = SkinState::default();
    let mut inputs = Inputs::default();
    inputs.open(LAUNCHER);
    inputs.open(POPUP);
    // Before the popup is launched it is a window of its own: no launcher view.
    assert_eq!(sets(&skin, &inputs)[POPUP].launcher_view, None);
    skin.launchers.set(POPUP, Some(LAUNCHER));
    // The buddy list opens on its friends until it reports another view.
    assert_eq!(
        sets(&skin, &inputs)[POPUP].launcher_view,
        Some(EngineView::Friends)
    );
    skin.views.show(LAUNCHER, EngineView::Servers);
    let now = sets(&skin, &inputs);
    assert_eq!(now[POPUP].launcher_view, Some(EngineView::Servers));
    // A window no other window launched has none.
    assert_eq!(now[LAUNCHER].launcher_view, None);
    assert_eq!(skin.views.get(LAUNCHER), EngineView::Servers);
}

async fn popup_signals_when(
    events: &mut rekindle_events::EventStream,
    ready: impl Fn(&SkinSignalSet) -> bool,
) -> SkinSignalSet {
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while let Some(frame) = events.next().await {
            if let StreamFrame::Event(event) = frame {
                if let SubscriptionEvent::System(SystemEvent::SkinSignals { window, set }) =
                    event.event
                {
                    if window == POPUP && ready(&set) {
                        return set;
                    }
                }
            }
        }
        panic!("the Host signal stream ended")
    })
    .await
    .expect("the popup's next signal set")
}

/// The buddy list's own tree switched to `view` (`skin_view_shown`).
async fn show_view(host: &Host, view: EngineView) {
    let shown = IpcRequest::SkinViewShown {
        window: LAUNCHER.into(),
        view,
    };
    let response = host.call(Caller::shell(), shown).await;
    assert!(
        matches!(response, IpcResponse::Ok { .. }),
        "SkinViewShown: {response:?}"
    );
}

/// Wait until the Host publishes no set for a while: every recompute the
/// setup poked is done, so a later set comes from what the test does.
async fn settle(events: &mut rekindle_events::EventStream) {
    while let Ok(Some(_)) =
        tokio::time::timeout(std::time::Duration::from_millis(500), events.next()).await
    {}
}

/// A Host with the buddy list open and its popup launched, its signals
/// already on Friends and settled.
async fn host_with_popup(
    dir: &tempfile::TempDir,
) -> (std::sync::Arc<Host>, rekindle_events::EventStream) {
    let host = offline_host(dir).await;
    create_ann(&host).await;
    let mut events = host.ctx.journal.subscribe(None);
    host.skin_window_opened(LAUNCHER, None, None);
    host.skin_window_opened(POPUP, Some(LAUNCHER), None);
    popup_signals_when(&mut events, |s| {
        s.launcher_view == Some(EngineView::Friends)
    })
    .await;
    settle(&mut events).await;
    (host, events)
}

#[tokio::test]
async fn a_view_the_launcher_reports_reaches_its_popups_signals() {
    let dir = tempfile::tempdir().unwrap();
    let (host, mut events) = host_with_popup(&dir).await;
    show_view(&host, EngineView::Communities).await;
    popup_signals_when(&mut events, |s| {
        s.launcher_view == Some(EngineView::Communities)
    })
    .await;
    host.shutdown().await.unwrap();
}

#[tokio::test]
async fn a_view_switch_pressed_in_the_popup_reaches_its_signals() {
    let dir = tempfile::tempdir().unwrap();
    let (host, mut events) = host_with_popup(&dir).await;
    let pressed = IpcRequest::RunSkinAction {
        window: POPUP.into(),
        node: "TabServerButton".into(),
        action: SkinAction::ShowView(EngineView::Servers),
    };
    // The view the launcher holds at each poke: one poke, after the
    // record, so the popup's next set carries the view pressed.
    let seen = std::sync::Arc::new(parking_lot::Mutex::new(Vec::new()));
    let ctx = std::sync::Arc::downgrade(&host.ctx);
    let at_poke = std::sync::Arc::clone(&seen);
    host.ctx.skin.signals.probe.set(move || {
        if let Some(ctx) = ctx.upgrade() {
            at_poke.lock().push(ctx.skin.views.get(LAUNCHER));
        }
    });
    let response = host.call(Caller::shell(), pressed).await;
    assert_eq!(*seen.lock(), [EngineView::Servers]);
    let IpcResponse::Ok { data, .. } = response else {
        panic!("pressing the rail's Servers tab: {response:?}");
    };
    assert_eq!(
        serde_json::from_value::<SkinRun>(data).unwrap(),
        SkinRun::Launcher {
            window: LAUNCHER.into()
        }
    );
    popup_signals_when(&mut events, |s| {
        s.launcher_view == Some(EngineView::Servers)
    })
    .await;
    host.shutdown().await.unwrap();
}

/// The main window's own tab switches reach `SearchFor` too: it searches
/// the view the buddy list reported.
#[tokio::test]
async fn search_for_follows_the_main_windows_tab_switches() {
    let dir = tempfile::tempdir().unwrap();
    let host = offline_host(&dir).await;
    create_ann(&host).await;
    host.skin_window_opened(LAUNCHER, None, None);
    let search = || async {
        let pressed = IpcRequest::RunSkinAction {
            window: LAUNCHER.into(),
            node: "SearchButton".into(),
            action: SkinAction::SearchFor,
        };
        let response = host.call(Caller::shell(), pressed).await;
        let IpcResponse::Ok { data, .. } = response else {
            panic!("Search For: {response:?}");
        };
        serde_json::from_value::<SkinRun>(data).unwrap()
    };
    let opens = |scope| SkinRun::Shell(ShellOp::OpenSearch { scope });
    assert_eq!(search().await, opens(LocalSearchScope::Friends));
    show_view(&host, EngineView::Files).await;
    assert_eq!(search().await, opens(LocalSearchScope::Files));
    show_view(&host, EngineView::Servers).await;
    assert_eq!(search().await, opens(LocalSearchScope::Servers));
    host.shutdown().await.unwrap();
}
