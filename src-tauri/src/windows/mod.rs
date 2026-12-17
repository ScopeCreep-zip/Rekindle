//! Every webview window the app opens.
//!
//! All windows go through [`base_builder`], which applies the classic Xfire
//! frameless chrome and the security policy in [`navigation`]. Window labels
//! come from [`crate::window_labels`], per-entity windows take validated ids
//! from `rekindle_types::key_format`, and titles are resolved in [`titles`].
//! Nothing the webview passes in reaches a label, URL or title unchecked.

mod first_show;
pub mod floor;
pub mod join_withdrawal;
mod navigation;
pub mod popup;
pub mod popup_place;
mod rebind;
mod reveal;
pub(crate) use reveal::diagnostic_label;
mod shape;
pub(crate) mod skin_load;
mod skin_reveal;
pub(crate) use shape::{frame_of_label, layout, validated_skin, LayoutRequest, LayoutSnapshot};
mod titles;

pub use rebind::follow_event;
pub use reveal::reveal_window;

use std::future::Future;
use std::sync::Arc;

use rekindle_lifecycle::SessionScope;
use rekindle_node::host::settings_view::{SettingsTab, SettingsTabRequest};
use rekindle_node::host::Host;
use rekindle_skin::shape::content_minimum;
use rekindle_types::dto::skin::SkinWindow;
use rekindle_types::id::ChannelId;
use rekindle_types::key_format::{self, PublicKeyHex};
use serde::Deserialize;
use tauri::utils::config::BackgroundThrottlingPolicy;
use tauri::webview::{NewWindowResponse, PageLoadEvent};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Wry};

use crate::state::SharedState;
use crate::window_labels::{self as labels, WindowKind};
use rekindle_db::Db;

/// Size limits for one window kind: (inner, min inner).
struct Size {
    inner: (f64, f64),
    min: (u16, u16),
}

fn size(kind: WindowKind) -> Size {
    let (inner, min) = match kind {
        WindowKind::Login => ((380.0, 480.0), (340, 440)),
        // A framed window's minimum is its skin's floor (`floor::hold`,
        // served on the frames and the shells); before a skin is staged it
        // is the Host's content minimum, which no floor goes below.
        WindowKind::BuddyList => ((320.0, 650.0), content_minimum(SkinWindow::Main)),
        WindowKind::Settings => ((500.0, 550.0), (420, 450)),
        WindowKind::Chat => ((480.0, 550.0), content_minimum(SkinWindow::Chat)),
        WindowKind::Community => ((900.0, 650.0), content_minimum(SkinWindow::Community)),
        WindowKind::Call => ((420.0, 540.0), (360, 420)),
        WindowKind::Profile => ((380.0, 500.0), (340, 420)),
        WindowKind::SkinEditor => ((640.0, 620.0), (480, 480)),
        // Placed and sized from the served popup (`popup::open`).
        WindowKind::SkinPopup => ((200.0, 300.0), (100, 100)),
    };
    Size { inner, min }
}

/// Whether a window of `kind` acts on the click that activates it (macOS
/// otherwise only focuses an inactive window, so a skin's close or chat
/// button needed two clicks): every window drawn from a skin tree, as
/// Xfire's chrome acted on the first click (lead ruling; consequential
/// presses still go through the intent review).
const fn accepts_first_mouse(kind: WindowKind) -> bool {
    matches!(
        kind,
        WindowKind::BuddyList | WindowKind::Chat | WindowKind::Community | WindowKind::SkinPopup
    )
}

/// `Throttle` keeps a background page processing Host state with limited
/// scheduling (plan A1.5, finding E7.14 F5). Windows carrying live media
/// use `Disabled` to answer keyframe and consent requests in real time.
/// wry applies this to WKWebView's inactive scheduling on macOS 14+.
/// WebKitGTK and WebView2 ignore the policy. Wayland native layout must
/// advance independently of the compositor's paint callbacks.
const fn background_policy(kind: WindowKind) -> BackgroundThrottlingPolicy {
    match kind {
        WindowKind::Call | WindowKind::Chat | WindowKind::Community => {
            BackgroundThrottlingPolicy::Disabled
        }
        _ => BackgroundThrottlingPolicy::Throttle,
    }
}

/// The builder every window starts from: frameless transparent chrome,
/// navigation and media permissions, background scheduling, and the webview store.
///
/// No OS shadow (plan SK0 S2/S3, research §5): it would follow the window's
/// rectangle while the window is cut to its skin's silhouette ([`shape`]).
/// On Windows `shadow(true)` also adds a 1px white border and Windows 11's
/// rounded corners (tauri 2.12.1 `window/mod.rs:2124-2132`). Linux lacks
/// support and AppKit's shape-derived shadow is unreliable over WKWebView.
///
/// # Errors
/// The data root is not yet managed (`setup::run` manages it before the first window).
fn base_builder<'a>(
    app: &'a AppHandle,
    kind: WindowKind,
    label: &str,
    path: String,
) -> Result<WebviewWindowBuilder<'a, Wry, AppHandle>, String> {
    let store = app
        .try_state::<rekindle_db::paths::DataRoot>()
        .map(|root| root.webview.clone())
        .ok_or("no data root is managed")?;
    let dev_origin = if tauri::is_dev() {
        app.config().build.dev_url.clone()
    } else {
        None
    };
    let captures_media = kind.captures_media();
    let builder = WebviewWindowBuilder::new(app, label, WebviewUrl::App(path.into()));
    // Every window keeps its minimum (the native min-size hint, held
    // against any resize by [`floor`]): a framed window its skin's floor,
    // below which its skin's reflow is not usable; the skin's served
    // minimum decides where its authored layout gives way to the reflowed
    // one (ADR 0024).
    let Size { inner, min } = size(kind);
    let min = shape::initial_floor(app, label).unwrap_or(min);
    let (width, height) = shape::initial_size(app, label).unwrap_or(inner);
    let builder = builder
        .inner_size(width.max(f64::from(min.0)), height.max(f64::from(min.1)))
        .min_inner_size(f64::from(min.0), f64::from(min.1));
    let builder = builder
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .accept_first_mouse(accepts_first_mouse(kind))
        .resizable(true)
        .background_throttling(background_policy(kind))
        .on_navigation(move |url| navigation::is_app_origin(url, dev_origin.as_ref()))
        .on_page_load(|window, page| {
            if page.event() == PageLoadEvent::Started {
                #[cfg(target_os = "linux")]
                defer_document_started(window);
                #[cfg(not(target_os = "linux"))]
                reset_document(&window);
            }
        })
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .on_permission_request(move |_, permission| {
            navigation::permission_for(captures_media, permission)
        });
    Ok(with_store(builder, &store))
}

/// WebKitGTK invokes the page-load hook during its load-changed signal.
#[cfg(target_os = "linux")]
fn defer_document_started(window: WebviewWindow) {
    use gtk::glib;

    glib::idle_add_local_once(move || {
        let Ok(widget) = window.gtk_window() else {
            return;
        };
        let live = window.app_handle().get_webview_window(window.label());
        if live.and_then(|current| current.gtk_window().ok()).as_ref() == Some(&widget) {
            reset_document(&window);
        }
    });
}

fn reset_document(window: &WebviewWindow) {
    skin_load::page_started(window);
    shape::page_started(window);
}

/// Point the webview at `store`: a real install keeps the platform's
/// defaults; a contained root (the WebDriver walk) gets its own data
/// directory, which WebKitGTK and WebView2 keep every store in, and on
/// macOS, where WKWebView ignores it, a non-persistent store.
fn with_store<'a>(
    builder: WebviewWindowBuilder<'a, Wry, AppHandle>,
    store: &rekindle_db::paths::WebviewStore,
) -> WebviewWindowBuilder<'a, Wry, AppHandle> {
    match store {
        rekindle_db::paths::WebviewStore::Platform(_) => builder,
        rekindle_db::paths::WebviewStore::Contained(dir) => {
            let builder = builder.data_directory(dir.clone());
            #[cfg(target_os = "macos")]
            let builder = builder.incognito(true);
            builder
        }
    }
}

/// Native callbacks can arrive on a UI thread outside the runtime.
fn spawn_window_task(
    scope: &Arc<SessionScope>,
    name: &'static str,
    task: impl Future<Output = ()> + Send + 'static,
) {
    let runtime = tauri::async_runtime::handle();
    let _entered = runtime.inner().enter();
    scope.spawn_or_drop(name, task);
}

/// Build the window hidden, enable platform media capture if `kind`
/// captures, then show it ([`first_show`]: a window built visible opens
/// taller than its inner size on GTK Wayland). Attach the shape controller
/// before the show realizes the native surface.
fn finish(
    builder: WebviewWindowBuilder<'_, Wry, AppHandle>,
    kind: WindowKind,
) -> Result<WebviewWindow, String> {
    finish_with_focus(builder, kind, OpenMode::Foreground)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OpenMode {
    Foreground,
    Background,
}

fn finish_with_focus(
    builder: WebviewWindowBuilder<'_, Wry, AppHandle>,
    kind: WindowKind,
    mode: OpenMode,
) -> Result<WebviewWindow, String> {
    let show = match mode {
        OpenMode::Foreground => skin_reveal::Show::First,
        OpenMode::Background => skin_reveal::Show::Background,
    };
    first_show::open(builder, kind, |window| {
        let frame = frame_of_label(window.label());
        skin_load::prepare(window);
        shape::attach(window, frame);
        if kind.captures_media() {
            crate::platform::enable_webview_media_capture(window);
        }
        if frame.is_some() {
            skin_load::request(window, show);
        } else if mode == OpenMode::Background {
            reveal::show_skinned(window, show, false);
        }
        frame.is_none() && mode == OpenMode::Foreground
    })
}

/// Show, restore and focus an existing window ([`reveal_window`]). Returns
/// false when `label` is not open.
fn raise(app: &AppHandle, label: &str) -> bool {
    already_open(app, label, OpenMode::Foreground)
}

fn already_open(app: &AppHandle, label: &str, mode: OpenMode) -> bool {
    let Some(window) = app.get_webview_window(label) else {
        return false;
    };
    if mode == OpenMode::Foreground {
        reveal_window(&window);
    }
    true
}

fn invalid(what: &str, e: &key_format::KeyFormatError) -> String {
    format!("invalid {what}: {e}")
}

/// Open (or re-open) the login window.
///
/// When `preselect` is given (after logout), the login window opens on the
/// passphrase screen for that account instead of the account picker.
///
/// An existing login window is destroyed first: its URL cannot change, and
/// `destroy()` (unlike the async `close()`) frees the label immediately.
pub fn open_login(app: &AppHandle, preselect: Option<&PublicKeyHex>) -> Result<(), String> {
    if let Some(window) = app.get_webview_window(labels::LOGIN) {
        let _ = window.destroy();
    }
    let path = match preselect {
        Some(key) => format!("/login?account={key}"),
        None => "/login".to_owned(),
    };
    let builder = base_builder(app, WindowKind::Login, labels::LOGIN, path)?
        .title("Rekindle")
        .center();
    finish(builder, WindowKind::Login).map(drop)
}

/// Open the buddy list window (the main window after login), or bring the
/// open one back (the tray, the walk's recovery).
///
/// An open buddy list belongs to this session (a session's end destroys
/// every window but the login, `shell_session::ended::show_login`), so it is
/// revealed in place, never rebuilt: destroying a tray-hidden window and
/// building another under its label left it hidden on COSMIC. A new one
/// hydrates after the backend identity is set.
pub async fn open_buddy_list(app: &AppHandle, state: &SharedState) -> Result<(), String> {
    static OPEN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let scope = crate::state_helpers::login_scope(state).ok_or("No identity is unlocked")?;
    let stop = scope.token();
    let _opening = OPEN.lock().await;
    if stop.is_cancelled() {
        return Err("The login session ended".to_owned());
    }
    if raise(app, labels::BUDDY_LIST) {
        return Ok(());
    }
    first_show::after_skin(
        async {
            tokio::select! {
                biased;
                () = stop.cancelled() => Err("The login session ended".to_owned()),
                prepared = shape::prepare(app, state) => prepared,
            }
        },
        || {
            let builder = base_builder(
                app,
                WindowKind::BuddyList,
                labels::BUDDY_LIST,
                "/buddy-list".to_owned(),
            )?
            .title("Rekindle");
            finish(builder, WindowKind::BuddyList)?;
            // The Host serves the window's signals from now on (plan CR1).
            crate::skin_windows::opened(app, labels::BUDDY_LIST, None, None);
            Ok(())
        },
    )
    .await
}

/// What a chat window shows: a 1:1 conversation with a friend (identity
/// key) or a community member (pseudonym key), or a group DM by its group
/// id (32 hex, plan E2.6).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChatTarget {
    Peer(String),
    Group(String),
}

/// Open (or raise) the chat window for `target`.
pub async fn open_chat_window(
    app: &AppHandle,
    state: &SharedState,
    pool: &Db,
    target: &ChatTarget,
    mode: OpenMode,
) -> Result<(), String> {
    let (label, path, title, selection) = match target {
        ChatTarget::Peer(peer) => {
            let peer = key_format::public_key_hex(peer).map_err(|e| invalid("peer key", &e))?;
            let label = labels::chat_label(&peer);
            if already_open(app, &label, mode) {
                return Ok(());
            }
            let title = titles::chat(state, pool, &peer).await;
            // The window's skin selection is its own peer (lead decision 48).
            let selection = rekindle_types::dto::skin_run::SkinSelection::Friend {
                public_key: peer.as_str().to_owned(),
            };
            (label, format!("/chat?peer={peer}"), title, Some(selection))
        }
        ChatTarget::Group(group) => {
            let group = labels::GroupIdHex::parse(group)
                .ok_or_else(|| "invalid group id: not 32 lowercase hex".to_owned())?;
            let label = labels::group_chat_label(&group);
            if already_open(app, &label, mode) {
                return Ok(());
            }
            (
                label,
                format!("/chat?group={}", group.as_str()),
                titles::GROUP.to_owned(),
                None,
            )
        }
    };
    let builder = base_builder(app, WindowKind::Chat, &label, path)?.title(title);
    finish_with_focus(builder, WindowKind::Chat, mode)?;
    crate::skin_windows::opened(app, &label, None, selection);
    Ok(())
}

/// Open the settings window (single instance), optionally on `tab`.
///
/// An open settings window switches tab through `settings-switch-tab`
/// instead of being rebuilt, so unsaved edits survive.
pub fn open_settings(app: &AppHandle, tab: Option<SettingsTab>) -> Result<(), String> {
    let window = app.get_webview_window(labels::SETTINGS);
    if let Some(tab) = tab.or_else(|| window.is_none().then(SettingsTab::default)) {
        let state = app.state::<SharedState>();
        let host = state
            .host
            .current()
            .ok_or("Settings is unavailable while Rekindle starts")?;
        request_settings_tab(&state, &host, tab);
    }
    if let Some(window) = window {
        reveal_window(&window);
        return Ok(());
    }
    let builder = base_builder(
        app,
        WindowKind::Settings,
        labels::SETTINGS,
        "/settings".into(),
    )?
    .title("Rekindle - Settings");
    finish(builder, WindowKind::Settings).map(drop)
}

pub(crate) fn request_settings_tab(
    state: &SharedState,
    host: &Host,
    tab: SettingsTab,
) -> SettingsTabRequest {
    let request = host.select_settings_tab(tab);
    crate::event_dispatch::emit_from_state(
        state,
        crate::event_dispatch::WebviewEvent::SettingsSwitchTab(request),
    );
    request
}

/// Open a community window, or the community browser when `community` is
/// `None`, showing `channel` when one is named (plan E7.2 A): a new window
/// reads it from its URL, an open one is told through
/// `community-focus-channel` (as an open settings window switches tab).
pub fn open_community_window(
    app: &AppHandle,
    state: &SharedState,
    community: Option<&str>,
    channel: Option<&str>,
) -> Result<(), String> {
    let community = community
        .map(key_format::record_key)
        .transpose()
        .map_err(|e| invalid("community id", &e))?;
    let channel = channel
        .map(|c| {
            ChannelId::from_hex(c)
                .map(ChannelId::to_hex)
                .ok_or_else(|| "invalid channel id".to_owned())
        })
        .transpose()?;
    let label = labels::community_label(community.as_ref());
    if raise(app, &label) {
        if let Some(channel) = channel {
            crate::event_dispatch::emit(
                app,
                crate::event_dispatch::WebviewEvent::CommunityFocusChannel {
                    window: label,
                    channel,
                },
            );
        }
        return Ok(());
    }
    let path = match (&community, &channel) {
        (Some(id), Some(ch)) => format!("/community?id={id}&channel={ch}"),
        (Some(id), None) => format!("/community?id={id}"),
        (None, _) => "/community".to_owned(),
    };
    let builder = base_builder(app, WindowKind::Community, &label, path)?
        .title(titles::community(state, community.as_ref()));
    finish(builder, WindowKind::Community)?;
    // A community window wears the pack's frame (plan SKW1) and follows the
    // window's signals like a chat's; the browser (no community) wears none.
    if community.is_some() {
        crate::skin_windows::opened(app, &label, None, None);
    }
    Ok(())
}

/// Bring the buddy list forward for something the user must answer now:
/// a ringing call, a session-reset request.
///
/// Shows and focuses the buddy list and requests critical user attention:
/// the dock icon bounces (macOS), the taskbar entry flashes (Windows), or
/// the window manager sets the urgency hint (Linux). Mirrors how
/// Discord/Signal/Telegram make a ringing call unmistakable. Failures are
/// logged and never abort the caller.
pub fn surface_buddy_list(app: &AppHandle) {
    let Some(window) = app.get_webview_window(labels::BUDDY_LIST) else {
        tracing::debug!("surface_buddy_list: buddy-list window not found");
        return;
    };
    if let Err(e) = window.request_user_attention(Some(tauri::UserAttentionType::Critical)) {
        tracing::trace!(error = %e, "surface_buddy_list: user_attention failed");
    }
    reveal_window(&window);
}

/// Wave 12 W12.7 — pop the active call out into its own window. It mounts
/// the same `<CallController />` (see `main.tsx`) on the `/call` route, and
/// renders from the same `callsState` as every other window.
pub fn open_call_window(app: &AppHandle, call: &str, mode: OpenMode) -> Result<(), String> {
    let call = key_format::call_id(call).map_err(|_| "invalid call id".to_owned())?;
    let label = labels::call_label(&call);
    if already_open(app, &label, mode) {
        return Ok(());
    }
    let unavailable = |_| "could not open the call window".to_owned();
    let builder = base_builder(app, WindowKind::Call, &label, format!("/call?id={call}"))
        .map_err(unavailable)?
        .title("Call");
    finish_with_focus(builder, WindowKind::Call, mode)
        .map(drop)
        .map_err(unavailable)
}

/// The call is over: destroy its dedicated window (plan CL2).
///
/// `open_call_window` makes one window per call (its label carries the
/// call id), so a window left open after the call ended was never reused:
/// every call added a webview whose compositor GL contexts and WebKit IPC
/// connections stayed alive until the user closed it (Linux, 5 calls:
/// +2–3 Mesa GL contexts and +1–2 `IPC::Connection` receive queues per
/// call, all still present 2 min after the last hang-up). `destroy`, not
/// `hide`: a hidden webview keeps every one of those resources, and
/// `destroy` skips the `CloseRequested` round trip (tauri 2
/// `WebviewWindow::destroy`), which for a call window has nothing to
/// intercept. No window for the call is a no-op.
pub fn retire_call_window(app: &AppHandle, call: &str) {
    let Some(label) = labels::call_label_for(call) else {
        return;
    };
    let Some(window) = app.get_webview_window(&label) else {
        return;
    };
    let owns_call = window.url().is_ok_and(|url| {
        url.query_pairs()
            .any(|(key, value)| key == "id" && value == call)
    });
    if owns_call && window.destroy().is_err() {
        tracing::warn!(operation = "call window", outcome = "retirement failed");
    }
}

/// Open (or raise) the skin editor (plan E7.7.5: a Settings sub-window,
/// one at a time). Its draft's live style applies to its own document
/// only; the commands that read and export a draft are granted to it alone
/// (`capabilities/app-skin-editor.json`).
pub fn open_skin_editor(app: &AppHandle) -> Result<(), String> {
    if raise(app, labels::SKIN_EDITOR) {
        return Ok(());
    }
    let mut builder = base_builder(
        app,
        WindowKind::SkinEditor,
        labels::SKIN_EDITOR,
        "/skin-editor".to_owned(),
    )?
    .title("Rekindle - Skin Editor");
    if let Some(settings) = app.get_webview_window(labels::SETTINGS) {
        builder = builder.parent(&settings).map_err(|e| e.to_string())?;
    }
    finish(builder, WindowKind::SkinEditor).map(drop)
}

/// Open a profile window for a friend or community member.
pub async fn open_profile_window(
    app: &AppHandle,
    state: &SharedState,
    pool: &Db,
    peer: &str,
    mode: OpenMode,
) -> Result<(), String> {
    let peer = key_format::public_key_hex(peer).map_err(|e| invalid("peer key", &e))?;
    let label = labels::profile_label(&peer);
    if already_open(app, &label, mode) {
        return Ok(());
    }
    let title = titles::profile(state, pool, &peer).await;
    let builder = base_builder(
        app,
        WindowKind::Profile,
        &label,
        format!("/profile?key={peer}"),
    )?
    .title(title);
    finish_with_focus(builder, WindowKind::Profile, mode).map(drop)
}

#[cfg(test)]
#[path = "first_mouse_tests.rs"]
mod first_mouse_tests;
