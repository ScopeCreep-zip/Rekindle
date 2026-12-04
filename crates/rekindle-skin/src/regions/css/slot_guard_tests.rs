//! The slot guard over the generator and over every built-in, authored and
//! reflowed (B6, T25).

use std::collections::BTreeMap;

use rekindle_types::dto::skin_reflow::ReflowShow;
use rekindle_types::dto::skin_tree::{NodeRole, ShellNode, SlotKey};

use super::{contexts, image_properties, role_attr, PACK_DRAWN_SLOTS};
use crate::regions::css::{
    app_a11y_css, app_css, backing_property, families, family, property, RegionMap,
};
use crate::regions::slots::{slot_of, SLOTS};
use crate::{builtin, serve, validate};

/// The generated family sheets, `(family, components, a11y)`: what the app
/// imports, so the real selectors are checked (`cargo xtask check` keeps
/// them current with the generator).
const SHEETS: [(&str, &str, &str); 8] = [
    (
        "window",
        include_str!("../../../../../src/styles/generated/regions/window.css"),
        include_str!("../../../../../src/styles/generated/regions/window-a11y.css"),
    ),
    (
        "titlebar",
        include_str!("../../../../../src/styles/generated/regions/titlebar.css"),
        include_str!("../../../../../src/styles/generated/regions/titlebar-a11y.css"),
    ),
    (
        "scrollbar",
        include_str!("../../../../../src/styles/generated/regions/scrollbar.css"),
        include_str!("../../../../../src/styles/generated/regions/scrollbar-a11y.css"),
    ),
    (
        "button",
        include_str!("../../../../../src/styles/generated/regions/button.css"),
        include_str!("../../../../../src/styles/generated/regions/button-a11y.css"),
    ),
    (
        "statusbar",
        include_str!("../../../../../src/styles/generated/regions/statusbar.css"),
        include_str!("../../../../../src/styles/generated/regions/statusbar-a11y.css"),
    ),
    (
        "buddylist",
        include_str!("../../../../../src/styles/generated/regions/buddylist.css"),
        include_str!("../../../../../src/styles/generated/regions/buddylist-a11y.css"),
    ),
    (
        "chat",
        include_str!("../../../../../src/styles/generated/regions/chat.css"),
        include_str!("../../../../../src/styles/generated/regions/chat-a11y.css"),
    ),
    (
        "community",
        include_str!("../../../../../src/styles/generated/regions/community.css"),
        include_str!("../../../../../src/styles/generated/regions/community-a11y.css"),
    ),
];

/// `list` split at its top-level commas (none inside `:is(…)`).
fn top_level(list: &str) -> Vec<&str> {
    let (mut out, mut depth, mut start) = (Vec::new(), 0usize, 0);
    for (i, c) in list.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                out.push(&list[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&list[start..]);
    out
}

/// Each rule of `css` that sets `border-image`: its single selectors and its
/// body.
fn border_rules(css: &str) -> Vec<(Vec<String>, String)> {
    css.split('}')
        .filter_map(|r| {
            let (head, body) = r.rsplit_once('{')?;
            let head = head.rsplit_once(['{', ';', '/']).map_or(head, |(_, h)| h);
            body.contains("border-image").then(|| {
                let sels = top_level(head)
                    .into_iter()
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty() && !s.starts_with('@'))
                    .collect();
                (sels, body.to_owned())
            })
        })
        .collect()
}

/// Every custom property `body` reads (`var(--name`), in order.
fn vars(body: &str) -> Vec<&str> {
    body.match_indices("var(")
        .filter_map(|(i, _)| {
            let rest = &body[i + 4..];
            let end = rest.find([',', ')'])?;
            Some(rest[..end].trim())
        })
        .collect()
}

/// The guard block of `a11y`: each property it sets and the value.
fn guard_decls(a11y: &str) -> BTreeMap<String, String> {
    let head = format!("{} {{", contexts().join(",\n  "));
    let at = a11y.find(&head).expect("the a11y sheet holds the guard");
    let body = &a11y[at + head.len()..];
    let body = &body[..body.find('}').unwrap()];
    body.lines()
        .filter_map(|l| l.trim().strip_suffix(';')?.split_once(": "))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

/// Whether `body` reads region `id`'s own properties (not a longer id's).
fn reads(body: &str, id: &str) -> bool {
    let p = property(id, None);
    [")", "--", ","]
        .iter()
        .any(|end| body.contains(&format!("var({p}{end}")))
}

/// Whether `slot` is a control region: unlabelled, painting elements.
fn control(id: &str, elements: &[String]) -> bool {
    slot_of(id).is_some_and(|s| s.css && !s.labelled) && elements.iter().all(|e| !e.contains("::"))
}

/// What a control region's rules draw inside the guard, resolved from the
/// guard's declarations: every image property a `border-image` reads is
/// `none` (each state, each still, so every fallback chain ends there), and
/// every text backing a `::before` reads is `transparent`. A labelled
/// container or a scrollbar part keeps its art: none of its properties is
/// in the guard.
#[test]
fn every_control_region_resolves_to_no_art_inside_the_guard() {
    let map: BTreeMap<String, RegionMap> = SLOTS
        .iter()
        .filter(|s| s.css)
        .map(|s| {
            let el = format!(".e-{}", s.id.replace('.', "-"));
            let entry = if s.labelled {
                RegionMap::labelled(&[el.as_str()], &[format!("{el} .label").as_str()])
            } else if s.id.starts_with("scrollbar") {
                RegionMap::elements(&[format!("{el}::-webkit-scrollbar-thumb").as_str()])
            } else {
                RegionMap::elements(&[el.as_str()])
            };
            (s.id.to_owned(), entry)
        })
        .collect();
    let (components, a11y) = (
        app_css("t", &map).unwrap(),
        app_a11y_css("t", &map).unwrap(),
    );
    let guard = guard_decls(&a11y);
    let (mut art, mut backing) = (0, 0);
    for (id, entry) in &map {
        let own = property(id, None);
        let is_control = control(id, &entry.elements);
        if !is_control {
            assert!(
                !guard.keys().any(|k| k == &own
                    || k.starts_with(&format!("{own}--"))
                    || *k == backing_property(id)),
                "`{id}` keeps its art"
            );
            continue;
        }
        for (_, body) in border_rules(&components)
            .into_iter()
            .chain(border_rules(&a11y))
        {
            if !reads(&body, id) {
                continue;
            }
            for v in vars(&body)
                .into_iter()
                .filter(|v| *v == own || v.starts_with(&format!("{own}--")))
            {
                assert_eq!(
                    guard.get(v).map(String::as_str),
                    Some("none"),
                    "`{id}`: {v}"
                );
                art += 1;
            }
        }
        for v in vars(&components)
            .into_iter()
            .filter(|v| *v == backing_property(id))
        {
            assert_eq!(
                guard.get(v).map(String::as_str),
                Some("transparent"),
                "`{id}`: {v}"
            );
            backing += 1;
        }
    }
    assert!(art > 20 && backing > 0, "{art} {backing}");
    let motion = a11y.find("prefers-reduced-motion").unwrap();
    let at = a11y.find(&contexts()[0]).unwrap();
    assert!(at > motion, "the guard follows the reduced-motion swap");
}

/// Every node `nodes` holds, depth first.
fn walk<'a>(nodes: &'a [ShellNode], out: &mut Vec<&'a ShellNode>) {
    for n in nodes {
        out.push(n);
        walk(&n.children, out);
    }
}

/// B6 (Linux, the reflowed Symbiosis community: `form-btn-secondary
/// community-device-enrol` and `message-input-send-btn` painted a border
/// image). Over every built-in, in both layouts, no slot control is served
/// resliced pack art: every control region the pack paints is reset inside
/// the guard in the sheet the app imports, for every state; reflowed, every
/// slot node is a mount carrying no art and its role attribute is inside
/// the guard's reflow context; authored, every slot whose pack node is the
/// control carries the attribute the guard's authored context names.
#[test]
fn no_slot_control_is_served_resliced_pack_art_in_either_layout() {
    let mut fams = families();
    fams.sort_unstable();
    let mut have: Vec<&str> = SHEETS.iter().map(|(f, _, _)| *f).collect();
    have.sort_unstable();
    assert_eq!(fams, have, "a new region family needs its sheets here");
    let ctx = contexts();
    let (mut painted, mut slots_reflowed, mut drawn) = (0, 0, 0);
    for pack in builtin::PACKS {
        let canonical = validate::run(pack.bytes).unwrap();
        let sheet = serve::stylesheet(&canonical.bytes, &canonical.address()).unwrap();
        for slot in SLOTS.iter().filter(|s| s.css && !s.labelled) {
            let (_, components, a11y) = SHEETS
                .iter()
                .find(|(f, _, _)| *f == family(slot.id))
                .unwrap();
            let elements: Vec<String> = border_rules(components)
                .into_iter()
                .filter(|(_, body)| reads(body, slot.id))
                .flat_map(|(sels, _)| sels)
                .collect();
            if !control(slot.id, &elements) {
                continue;
            }
            let guard = guard_decls(a11y);
            for p in image_properties(slot) {
                if sheet.css.contains(&format!("{p}:")) {
                    assert_eq!(
                        guard.get(&p).map(String::as_str),
                        Some("none"),
                        "{}: `{}` serves {p}, which the guard leaves drawn",
                        pack.id,
                        slot.id
                    );
                    painted += 1;
                }
            }
        }
        for shell in &sheet.shells {
            let mut nodes = Vec::new();
            walk(&shell.root, &mut nodes);
            let by_id: BTreeMap<&str, &ShellNode> =
                nodes.iter().map(|n| (n.id.as_str(), *n)).collect();
            for n in &nodes {
                let NodeRole::Slot(key) = n.role else {
                    continue;
                };
                if PACK_DRAWN_SLOTS.contains(&key) {
                    drawn += 1;
                    assert!(
                        ctx.iter()
                            .any(|c| c.contains(&format!("\"{}\"", role_attr(n.role)))),
                        "{} {:?} {}",
                        pack.id,
                        shell.window,
                        n.id
                    );
                }
            }
            let Some(flow) = &shell.reflow else { continue };
            for r in &flow.nodes {
                if !matches!(
                    by_id.get(r.id.as_str()).map(|n| n.role),
                    Some(NodeRole::Slot(_))
                ) {
                    continue;
                }
                slots_reflowed += 1;
                assert!(
                    matches!(r.show, ReflowShow::Mount)
                        && (r.art.is_none()
                            || by_id[r.id.as_str()].role == NodeRole::Slot(SlotKey::ChatSend)),
                    "{} {:?} {}: {:?} with art {}",
                    pack.id,
                    shell.window,
                    r.id,
                    r.show,
                    r.art.is_some()
                );
            }
        }
    }
    assert!(
        painted > 0 && slots_reflowed > 0 && drawn > 0,
        "{painted} {slots_reflowed} {drawn}"
    );
}
