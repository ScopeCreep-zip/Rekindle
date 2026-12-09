use super::*;

const LABELS_RS: &str = r#"
impl WindowKind {
    pub const fn pattern(self) -> &'static str {
        match self {
            Self::Login => LOGIN,
            Self::Chat => "chat-*",
            Self::SkinPopup => "popup-*",
        }
    }
}
pub const LOGIN: &str = "login";
"#;

const KINDS_TS: &str = r#"export type WindowKind =
  | "login"
  | "chat"
  | "group-chat"
  | "popup";
export function setWindowKind(kind: WindowKind): void {}"#;

const ROUTER_TSX: &str = r#"
<Match when={route() === "/login"}><LoginWindow /></Match>
<Match when={route().startsWith("/chat")}><ChatWindow /></Match>
<Match when={route().startsWith("/popup/")}><SkinPopupWindow /></Match>
"#;

fn inventory() -> Inventory {
    Inventory {
        labels: label_patterns(LABELS_RS).unwrap_or_default(),
        kinds: document_kinds(KINDS_TS).unwrap_or_default(),
        routes: routes(ROUTER_TSX),
    }
}

fn spec(src: &str) -> Vec<E2eFile> {
    vec![E2eFile::new("e2e/app/specs/x.e2e.ts", src)]
}

const REACHES_ALL: &str = r#"
await switchTo(browser, "login");
await waitForHandle(browser, (h) => h.startsWith(`chat-${id}`));
await add("group-chat");
await waitForHandle(browser, (h) => h.startsWith("popup-"));
"#;

#[test]
fn the_three_registries_parse() {
    let inv = inventory();
    assert_eq!(inv.labels, ["login", "chat-*", "popup-*"]);
    assert_eq!(inv.kinds, ["login", "chat", "group-chat", "popup"]);
    assert_eq!(inv.routes, ["/login", "/chat", "/popup/"]);
}

#[test]
fn every_window_reached_passes() {
    let h = inventory().unreached_with(&spec(REACHES_ALL), &[]);
    assert!(h.is_empty(), "{h:?}");
}

#[test]
fn an_unreached_kind_fails_unless_exempt_with_a_reason() {
    let src = REACHES_ALL.replace("await add(\"group-chat\");", "");
    let h = inventory().unreached_with(&spec(&src), &[]);
    assert_eq!(h.len(), 1, "{h:?}");
    assert!(h[0].contains("kind:group-chat"), "{h:?}");
    let exempt = [("kind:group-chat", "no fleet here")];
    assert_eq!(
        inventory().unreached_with(&spec(&src), &exempt),
        Vec::<String>::new()
    );
    let silent = [("kind:group-chat", " ")];
    let h = inventory().unreached_with(&spec(&src), &silent);
    assert!(h.iter().any(|x| x.contains("gives no reason")), "{h:?}");
}

#[test]
fn an_object_key_names_a_kind_without_reaching_it() {
    let src = REACHES_ALL.replace(
        "await add(\"group-chat\");",
        "const REACH = { chat: 1, \"group-chat\": 2 };",
    );
    let h = inventory().unreached_with(&spec(&src), &[]);
    assert!(h.iter().any(|x| x.contains("kind:group-chat")), "{h:?}");
}

#[test]
fn a_stale_exemption_fails() {
    let reached = [("kind:group-chat", "was unreachable")];
    let h = inventory().unreached_with(&spec(REACHES_ALL), &reached);
    assert!(
        h.iter().any(|x| x.contains("remove its EXEMPT entry")),
        "{h:?}"
    );
    let gone = [("kind:lobby", "removed window")];
    let h = inventory().unreached_with(&spec(REACHES_ALL), &gone);
    assert!(h.iter().any(|x| x.contains("names no window")), "{h:?}");
}

#[test]
fn a_route_with_no_window_of_its_name_fails() {
    let mut inv = inventory();
    inv.routes.push("/lobby".into());
    let h = inv.unreached_with(&spec(REACHES_ALL), &[]);
    assert_eq!(h.len(), 1, "{h:?}");
    assert!(h[0].contains("route `/lobby`"), "{h:?}");
}
