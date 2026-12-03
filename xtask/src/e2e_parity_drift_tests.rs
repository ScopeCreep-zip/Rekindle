use super::*;

fn registry() -> Registry {
    let webdriver = r#"Router::new()
        .route("/wdio/hold-governance-ops", post(hold))
        .route(
            "/wdio/release-governance-ops",
            post(release),
        )"#;
    Registry {
        commands: ["get_skin", "plugin:window|close"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect(),
        routes: wdio_routes(webdriver),
        channels: channels(r#"return on<ChatEvent>("chat-event", (p) => p);"#),
    }
}

fn hits(src: &str) -> Vec<String> {
    registry().drift(&[E2eFile::new("e2e/app/x.ts", src)])
}

#[test]
fn the_registries_parse() {
    let r = registry();
    assert_eq!(
        r.routes.iter().collect::<Vec<_>>(),
        ["/wdio/hold-governance-ops", "/wdio/release-governance-ops"]
    );
    assert_eq!(r.channels.iter().collect::<Vec<_>>(), ["chat-event"]);
}

#[test]
fn what_the_app_answers_passes() {
    let src = r#"
await w.__TAURI_INTERNALS__.invoke("get_skin", { id: null });
const { invoke } = window.__TAURI_INTERNALS__; await invoke(`${cmd}`);
await fetch(`http://127.0.0.1:${port}${"/wdio/hold-governance-ops"}`);
await fetch(`http://127.0.0.1:${port}/wdio/release-governance-ops`, { method: "POST" });
await fetch(`http://127.0.0.1:${port}/wdio/${operation}`);
subscribe("chat-event");
"#;
    let h = hits(src);
    assert!(h.is_empty(), "{h:?}");
}

#[test]
fn a_removed_command_hook_or_channel_fails() {
    let src = r#"
await internals.invoke("get_old_skin");
await fetch(`http://127.0.0.1:${port}/wdio/skin-old-outcomes`);
subscribe("legacy-event");
"#;
    let h = hits(src);
    assert_eq!(h.len(), 3, "{h:?}");
    assert!(h[0].contains("`get_old_skin`"), "{h:?}");
    assert!(h[1].contains("`/wdio/skin-old-outcomes`"), "{h:?}");
    assert!(h[2].contains("`legacy-event`"), "{h:?}");
}
