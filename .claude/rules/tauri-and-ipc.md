---
paths:
  - "src-tauri/**"
  - "src/ipc/**"
  - "src/handlers/**"
---

# Tauri and IPC

- Commands go frontend to Rust (login, send, add friend, change status). Events go Rust to frontend
  (incoming messages, presence, typing).
- Emit events with `event_dispatch::{emit, emit_from_state, emit_subscription, emit_call,
  emit_notification, emit_community, …}`. `event_router` delivers them per window over that window's
  `tauri::ipc::Channel`. `cargo xtask check-no-emitter` enforces no `Emitter`.
- In the frontend, `src/ipc/channels/subscriptions.ts` splits the window's stream into the `subscribe*`
  functions. Each window registers its handlers, then calls `startEventStream()`.
- OS notifications are decided in Rust (`rekindle_events::notify_policy`, `os_notify.rs`).
- IPC structs: `#[serde(rename_all = "camelCase")]`. Channel enums: `#[serde(rename_all = "camelCase",
  tag = "type", content = "data")]`. `UserStatus`: `#[serde(rename_all = "lowercase")]`.
- Shared state is `Arc<AppState>`; commands take `State<'_, SharedState>`.
- Plugins in use: `single-instance` (registered first; the `webdriver-test` debug build registers the
  WebDriver plugin in its place), `deep-link`, `autostart`, `global-shortcut`, and `opener` / `dialog`
  from Rust only, with no webview grant. Preferences live in the identity's database, not a store plugin.
- Capabilities are per window (`src-tauri/capabilities/app-<window>.json`).
- Nothing is built in `src-tauri` to be moved later: domain logic goes straight into the Host or a tier
  crate.
