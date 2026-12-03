use std::collections::BTreeSet;

use rekindle_types::dto::skin::SkinWindow;
use rekindle_types::dto::skin_action::{AppSignal, MenuRegistry, PackUrl, SkinAction, SkinEvent};
use rekindle_types::dto::skin_tree::{NodeRole, ShellNode};

use super::{body, files, origin, pack_link, parse_path, sheet_images, stylesheet, Cache, File};
use crate::{builtin, conform, manifest, package, shape, validate};

const H: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

#[test]
fn symbiosis_notifications_art_pages_outside_the_notifications_view() {
    let symbiosis = builtin::find(builtin::DEFAULT).unwrap().1;
    let sheet = stylesheet(symbiosis.bytes, H).unwrap();
    let main = sheet
        .shells
        .iter()
        .find(|shell| shell.window == SkinWindow::Main && shell.popup.is_none())
        .unwrap();
    let tab = main
        .root
        .iter()
        .find(|node| node.id == "ButtonNotificationsTab")
        .unwrap();
    let pager = tab
        .children
        .iter()
        .find(|node| node.id == "ButtonNotificationsTabControl")
        .unwrap();
    let group = pager.control_group.unwrap();
    for (page, signal) in [
        (0, AppSignal::NotificationsVisited),
        (1, AppSignal::NewNotification),
    ] {
        assert!(pager.triggers.iter().any(|trigger| {
            trigger.on == SkinEvent::App(signal)
                && trigger.run == SkinAction::GroupPage { group, page }
        }));
        let art = &pager.children[usize::from(page)];
        assert_eq!(art.role, NodeRole::Decor);
        assert_eq!(art.shows_with, None);
    }
}

#[test]
fn only_a_package_address_and_one_file_parse() {
    assert_eq!(
        parse_path(&format!("/{H}/tokens.css")),
        Some((H, File::Stylesheet))
    );
    assert_eq!(
        parse_path(&format!("/{H}/{H}.gif")),
        Some((
            H,
            File::Image {
                hash: H,
                ext: "gif"
            }
        ))
    );
    for bad in [
        format!("/{H}/../{H}/tokens.css"),
        format!("/{H}/x/tokens.css"),
        format!("/../{H}/tokens.css"),
        format!("/{H}/%2e%2e/tokens.css"),
        format!("/{H}/{H}.svg"),
        format!("/{H}/{H}.png.png"),
        format!("/{}/tokens.css", H.to_uppercase()),
        format!("{H}/tokens.css"),
        format!("/{H}/manifest.json"),
        format!("/{H}"),
        String::new(),
    ] {
        assert_eq!(parse_path(&bad), None, "{bad}");
    }
}

#[test]
fn every_builtin_lists_each_image_its_stylesheet_draws_once() {
    for pack in &builtin::PACKS {
        let c = validate::run(pack.bytes).unwrap();
        let a = c.address();
        let applied = stylesheet(&c.bytes, &a).unwrap();
        assert!(!applied.images.is_empty(), "{}", pack.id);
        let shared: BTreeSet<&str> = applied.images.iter().map(String::as_str).collect();
        assert_eq!(shared.len(), applied.images.len(), "{} twice", pack.id);
        let mut listed = shared.clone();
        for images in applied.frame_images.values() {
            let own: BTreeSet<&str> = images.iter().map(String::as_str).collect();
            assert_eq!(own.len(), images.len(), "{} repeats frame art", pack.id);
            assert!(own.is_disjoint(&shared), "{} shares frame art", pack.id);
            listed.extend(own);
        }
        for shell in &applied.shells {
            let own: BTreeSet<&str> = shell.images.iter().map(String::as_str).collect();
            assert_eq!(own.len(), shell.images.len(), "{} twice", pack.id);
            assert!(own.is_disjoint(&shared), "{} shares tree art", pack.id);
            listed.extend(own);
        }
        for href in &listed {
            let path = href.strip_prefix(origin()).expect("under the origin");
            assert!(parse_path(path).is_some(), "{href} is no served file");
            assert!(applied.css.contains(&format!("url(\"{href}\")")), "{href}");
        }
        for drawn in applied.css.split("url(\"").skip(1) {
            let href = drawn.split('"').next().unwrap();
            assert!(listed.contains(href), "{} draws {href} unlisted", pack.id);
        }
    }
}

/// Plan SK4: the shared list a window without a tree (Settings)
/// decodes holds no tree art, each tree's art is on its own shell, and
/// no image is lost (the union is the whole sheet's list).
#[test]
fn a_trees_art_is_served_on_its_shell_and_none_is_lost() {
    let symbiosis = builtin::PACKS.iter().find(|p| p.id == "symbiosis").unwrap();
    for pack in &builtin::PACKS {
        let c = validate::run(pack.bytes).unwrap();
        let a = c.address();
        let applied = stylesheet(&c.bytes, &a).unwrap();
        let whole: BTreeSet<String> = sheet_images(&applied.css, &format!("{}/{a}", origin()))
            .into_iter()
            .collect();
        let mut union: BTreeSet<String> = applied.images.iter().cloned().collect();
        for images in applied.frame_images.values() {
            union.extend(images.iter().cloned());
        }
        for shell in &applied.shells {
            union.extend(shell.images.iter().cloned());
        }
        assert_eq!(union, whole, "{}", pack.id);
        let p = package::read(&c.bytes).unwrap();
        let (m, made) = manifest::served_made(&p).unwrap();
        let base = format!("{}/{a}", origin());
        let mut images = files(&p);
        images.extend(made);
        let (frames, trees) = shape::frame_parts(&m, &images, &base).unwrap();
        for href in &applied.images {
            let outside = applied.css.matches(&format!("url(\"{href}\")")).count()
                > frames
                    .iter()
                    .map(|f| {
                        let needle = format!("url(\"{href}\")");
                        f.tiles.matches(&needle).count() + f.title.matches(&needle).count()
                    })
                    .sum::<usize>()
                    + trees
                        .iter()
                        .map(|t| t.css.matches(&format!("url(\"{href}\")")).count())
                        .sum::<usize>();
            assert!(outside, "{}: {href} is scoped art only", pack.id);
        }
        if pack.id == symbiosis.id {
            let art: usize = applied.shells.iter().map(|s| s.images.len()).sum();
            assert!(art > applied.images.len(), "{}", pack.id);
        }
    }
}

#[test]
fn accessible_symbiosis_keeps_frame_art_out_of_the_shared_preloads() {
    let (_, pack) = builtin::find(conform::SOURCE).expect("Symbiosis is shipped");
    let address = conform::address();
    let applied = stylesheet(pack.bytes, address).expect("accessible stylesheet");
    let base = format!("{}/{address}", origin());
    // Only frame and tree consumers can match the shape layer's selectors.
    let (shared, shape) = applied.css.split_once("@layer shape").expect("shape layer");
    let shared = sheet_images(shared, &base);
    let scoped = sheet_images(shape, &base);
    assert!(scoped.iter().any(|href| !shared.contains(href)));
    assert_eq!(applied.images, shared);
}

/// Symbiosis's buddy list already fits the Host content at its design
/// minimum, so the served minimum stays 368 px wide including outsets.
#[test]
fn a_shell_keeps_the_pack_minimum_when_its_content_already_fits() {
    let pack = builtin::PACKS.iter().find(|p| p.id == "symbiosis").unwrap();
    let c = validate::run(pack.bytes).unwrap();
    let applied = stylesheet(&c.bytes, &c.address()).unwrap();
    let p = package::read(&c.bytes).unwrap();
    let m = manifest::served(&p).unwrap();
    let main = &m.windows[&SkinWindow::Main];
    let shell = applied
        .shells
        .iter()
        .find(|s| s.window == SkinWindow::Main && s.popup.is_none())
        .unwrap();
    assert_eq!(shell.min_width, 368);
    assert_eq!(
        Some((shell.min_width, shell.min_height)),
        shape::authored_minimum(SkinWindow::Main, main)
    );
    let o = main.outsets;
    assert_eq!(shell.min_width, main.min_width + o.left + o.right);
    assert_eq!(shell.min_height, main.min_height + o.top + o.bottom);
}

#[test]
fn the_builtin_serves_its_stylesheet_and_its_images_by_address() {
    let c = validate::run(builtin::PACKS[0].bytes).unwrap();
    let a = c.address();
    let applied = stylesheet(&c.bytes, &a).unwrap();
    assert!(applied.css.starts_with("@layer skin {"));
    let prefix = format!("{}/{a}/", origin());
    let href = applied
        .css
        .split("url(\"")
        .nth(1)
        .and_then(|r| r.split('"').next())
        .expect("a region image");
    let name = href
        .strip_prefix(&prefix)
        .expect("served under the package");
    let path = format!("/{a}/{name}");
    let (_, file) = parse_path(&path).unwrap();
    let body = body(&c.bytes, &a, file).unwrap().expect("the image");
    assert!(body.content_type.starts_with("image/"));
    let missing = File::Image {
        hash: H,
        ext: "png",
    };
    assert_eq!(super::body(&c.bytes, &a, missing).unwrap(), None);
}

/// Every built-in serves a stylesheet with balanced braces,
/// parentheses and strings and no comment. Its time is held in its
/// own test binary (`tests/serve_budget.rs`), and the title's column
/// work, the regression that budget caught, by an operation count
/// (`regions/title_tests.rs`).
#[test]
fn every_builtin_validates_and_serves_a_balanced_sheet() {
    for pack in &builtin::PACKS {
        let c = validate::run(pack.bytes).unwrap_or_else(|e| panic!("{}: {e:?}", pack.id));
        let sheet = stylesheet(&c.bytes, &c.address()).expect("a stylesheet");
        let count = |ch: char| sheet.css.matches(ch).count();
        assert_eq!(count('{'), count('}'), "{}: braces", pack.id);
        assert_eq!(count('('), count(')'), "{}: parentheses", pack.id);
        assert_eq!(count('"') % 2, 0, "{}: an open string", pack.id);
        assert!(!sheet.css.contains("/*"), "{}: a comment", pack.id);
    }
}

/// Design §2.6 and plan item 14: a pressed menu's items come from the
/// served shell, so every shell a built-in serves carries Rekindle's menus
/// for its window kind, with the pack's own controls' actions left out
/// (plan SK10: "<pack> website" in Help when the pack declares a link and
/// draws no control for it), and every menu one of its controls opens has
/// items.
#[test]
fn a_served_shell_carries_its_windows_menus() {
    use rekindle_types::dto::skin_action::EngineMenu;
    for pack in &builtin::PACKS {
        let c = validate::run(pack.bytes).unwrap();
        let m = manifest::served(&package::read(&c.bytes).unwrap()).unwrap();
        let sheet = stylesheet(&c.bytes, &c.address()).unwrap();
        assert!(!sheet.shells.is_empty(), "{}", pack.id);
        for shell in &sheet.shells {
            let owns = crate::skin_tree::owners::owns(&shell.root);
            let want =
                MenuRegistry::for_window(shell.window, &m.name, pack_link(&m).as_ref(), &owns);
            assert_eq!(shell.menus, want, "{} {:?}", pack.id, shell.window);
            for menu in &owns.opens {
                assert!(
                    !shell.menus.nodes(*menu).is_empty(),
                    "{} {:?} opens an empty {menu:?}",
                    pack.id,
                    shell.window
                );
            }
            let site = shell
                .menus
                .items(EngineMenu::Help)
                .iter()
                .find_map(|i| match &i.run {
                    SkinAction::LaunchUrl(u) => Some(u.url.clone()),
                    _ => None,
                });
            if let Some(url) = site {
                assert!(!crate::skin_tree::brand::is_xfire_url(&url), "{}", pack.id);
                assert!(
                    !owns.runs.contains(&SkinAction::LaunchUrl(PackUrl { url })),
                    "{}: Help repeats the pack's own link",
                    pack.id
                );
            }
        }
    }
}

/// The audit's naming defects: a buddy list's close box never runs (and
/// so is never named) Minimize, and no two popup launchers in a window
/// share a name, over every built-in.
#[test]
fn close_closes_and_popup_launchers_are_named_apart() {
    fn walk<'a>(nodes: &'a [ShellNode], out: &mut Vec<&'a ShellNode>) {
        for n in nodes {
            out.push(n);
            walk(&n.children, out);
        }
    }
    for pack in &builtin::PACKS {
        let c = validate::run(pack.bytes).unwrap();
        let sheet = stylesheet(&c.bytes, &c.address()).unwrap();
        for shell in sheet.shells.iter().filter(|s| s.popup.is_none()) {
            let mut all = Vec::new();
            walk(&shell.root, &mut all);
            let presses = |n: &ShellNode| -> Vec<SkinAction> {
                n.triggers
                    .iter()
                    .filter(|t| t.presses())
                    .map(|t| t.run.clone())
                    .collect()
            };
            if shell.window == SkinWindow::Main {
                let minimizers = all
                    .iter()
                    .filter(|n| presses(n).contains(&SkinAction::Minimize))
                    .count();
                assert!(minimizers <= 1, "{}: {minimizers} Minimize boxes", pack.id);
            }
            let launchers: Vec<&ShellNode> = all
                .iter()
                .copied()
                .filter(|n| {
                    presses(n)
                        .iter()
                        .any(|r| matches!(r, SkinAction::LaunchPopup(_)))
                })
                .collect();
            let names: BTreeSet<Option<&str>> =
                launchers.iter().map(|n| n.name.as_deref()).collect();
            let popups: BTreeSet<String> = launchers
                .iter()
                .flat_map(|n| presses(n))
                .filter_map(|r| match r {
                    SkinAction::LaunchPopup(p) => Some(p.popup),
                    _ => None,
                })
                .collect();
            if popups.len() > 1 {
                assert_eq!(names.len(), popups.len(), "{} {:?}", pack.id, shell.window);
                assert!(!names.contains(&None), "{} {:?}", pack.id, shell.window);
            }
        }
    }
}

#[test]
fn only_built_ins_are_immutable() {
    assert!(Cache::Immutable.header().contains("immutable"));
    assert_eq!(Cache::NoStore.header(), "no-store");
}

fn shell_node<'a>(nodes: &'a [ShellNode], id: &str) -> Option<&'a ShellNode> {
    nodes.iter().find_map(|n| {
        (n.id == id)
            .then_some(n)
            .or_else(|| shell_node(&n.children, id))
    })
}

fn assert_download_triggers(node: &ShellNode) {
    let group = 100;
    let runs = |on| {
        node.triggers
            .iter()
            .filter(move |t| t.on == on)
            .map(|t| &t.run)
            .collect::<Vec<_>>()
    };
    let complete = runs(SkinEvent::App(AppSignal::DownloadComplete));
    assert!(matches!(complete.as_slice(), [
        SkinAction::AnimationStart { group: 100, spec },
        SkinAction::GroupPage { group: 100, page: 1 },
    ] if spec.delay == 7 && spec.repeat.is_none()));
    for event in [SkinEvent::FilesFocus, SkinEvent::FilesKillFocus] {
        assert_eq!(
            runs(event),
            [
                &SkinAction::AnimationStop { group },
                &SkinAction::GroupPage { group, page: 0 },
            ]
        );
    }
}

fn assert_page_paint(css: &str, owner: &str, pages: [&str; 2]) {
    for id in [owner, pages[0], pages[1]] {
        let selector = format!("[data-skin-node=\"{id}\"] {{");
        let normal = css
            .split_once(&selector)
            .unwrap()
            .1
            .split_once('}')
            .unwrap()
            .0;
        assert_eq!(
            normal.contains("background-image: url"),
            id != owner,
            "{id}"
        );
    }
}

#[test]
fn combat_state_pages_keep_their_authored_art_and_compact_presentation() {
    let combat = builtin::find("builtin:combat").unwrap().1;
    let sheet = stylesheet(combat.bytes, H).unwrap();
    let frames = super::frames(combat.bytes, H).unwrap();
    let package = package::read(combat.bytes).unwrap();
    let mut images = files(&package);
    images.extend(manifest::served_made(&package).unwrap().1);
    let info = ["InfoViewSwitchIn", "InfoviewSwitchOut"];
    for (window, owner, group, pages) in [
        (
            SkinWindow::Main,
            "DownloadBlink",
            100,
            ["WhiteBlinkNoAnimation", "RedBlinker"],
        ),
        (SkinWindow::Main, "InfoViewSwitch", 4, info),
        (SkinWindow::Chat, "ExpandButton", 4, info),
        (SkinWindow::Community, "ExpandButton", 4, info),
    ] {
        let shell = sheet
            .shells
            .iter()
            .find(|s| s.window == window && s.popup.is_none())
            .unwrap();
        let parent = shell_node(&shell.root, owner).unwrap();
        assert_eq!(parent.control_group, Some(group));
        assert_eq!(
            parent
                .children
                .iter()
                .map(|child| child.id.as_str())
                .collect::<Vec<_>>(),
            pages
        );
        assert!(parent
            .children
            .iter()
            .all(|child| child.shows_with.is_none()));
        let layout = &frames
            .iter()
            .find(|frame| frame.window == window)
            .unwrap()
            .layout;
        let tree = layout.tree.as_ref().unwrap();
        let size = (i32::from(shell.min_width), i32::from(shell.min_height));
        let boxes = tree.boxes(size.0, size.1);
        let (source, bounds) = boxes.iter().find(|(node, _)| node.id == owner).unwrap();
        assert!(source.art.as_ref().unwrap().size_only);
        assert!(source.paint_art().is_none());
        let visible: Vec<_> = shape::outline_nodes(tree, size.0, size.1)
            .into_iter()
            .filter(|(node, _)| node.id == owner || pages.contains(&node.id.as_str()))
            .map(|(node, _)| node.id.as_str())
            .collect();
        assert_eq!(visible, [pages[0]], "{owner} initial paint");
        let tree_css = crate::skin_tree::css::tree_css(".test", tree, layout, &images, H).unwrap();
        assert_page_paint(&tree_css, owner, pages);
        let flow = shell.reflow.as_ref().unwrap();
        let flow_owner = flow.nodes.iter().find(|node| node.id == owner).unwrap();
        assert!(flow_owner.art.is_none());
        use rekindle_types::dto::skin_reflow::ReflowSection;
        assert_eq!(
            flow_owner.section,
            if group == 100 {
                ReflowSection::Tabs
            } else {
                ReflowSection::Actions
            }
        );
        for (page, child) in parent.children.iter().enumerate() {
            let (page_source, child_box) =
                boxes.iter().find(|(node, _)| node.id == child.id).unwrap();
            assert_eq!(bounds, child_box);
            assert!(child.target.is_none());
            let node = flow.nodes.iter().find(|node| node.id == child.id).unwrap();
            use rekindle_types::dto::skin_reflow::ReflowShow;
            if group == 100 {
                // The download lamp's pages are indicators: each an Icon
                // drawing its own authored page, whole, at source size, in
                // every state it authors.
                assert_eq!(node.show, ReflowShow::Icon, "{}", child.id);
                let art = node.art.as_ref().expect("a lamp page's own art");
                let own = page_source.paint_art().expect("a lamp page paints");
                let whole = |set: &rekindle_types::dto::skin_tree::NodePieces| {
                    assert_eq!(set.len(), 1, "{}", child.id);
                    set.values().next().map(|p| (p.width, p.height)).unwrap()
                };
                assert_eq!((art.normal.width, art.normal.height), whole(&own.normal));
                assert_eq!(
                    art.states.keys().collect::<Vec<_>>(),
                    own.states.keys().collect::<Vec<_>>(),
                    "{}",
                    child.id
                );
                // An indicator, not a control: it needs no Host words.
                assert!(!page_source.interactive(), "{}", child.id);
            } else {
                // The info switches' pages carry the presses of their
                // owner (a part's presses are its parent's). Where the owner
                // is drawn as the control (the buddy list's
                // `InfoViewSwitch`), its words are drawn once and its pages
                // cover it, each holding its press with the Host's words for
                // opening the info panel; where the owner is the shell's own slot
                // (the chat's `ExpandButton`, a Mount), each page is the
                // control, with those words. Never art: the art is a baked
                // word.
                if flow_owner.show == ReflowShow::Mount {
                    assert_eq!(node.show, ReflowShow::Text, "{}", child.id);
                    assert_eq!(node.label.as_deref(), Some("Info view"), "{}", child.id);
                } else {
                    assert_eq!(node.show, ReflowShow::Cover, "{}", child.id);
                    assert_eq!(node.label.as_deref(), Some("Info view"), "{}", child.id);
                    assert_eq!(flow_owner.show, ReflowShow::Text, "{owner}");
                    assert_eq!(flow_owner.label.as_deref(), Some("Info view"), "{owner}");
                }
                assert!(node.art.is_none(), "{}", child.id);
            }
            assert_eq!(node.section, flow_owner.section);
            if group == 4 {
                assert_eq!(child.triggers[0].on, SkinEvent::Click);
                assert_eq!(
                    child.triggers[0].run,
                    SkinAction::GroupPage {
                        group,
                        page: u16::from(page == 0)
                    }
                );
                assert!(
                    matches!(&child.triggers[1].run, SkinAction::LaunchPopup(popup) if popup.popup == "CombatInfoSkin")
                );
            }
        }
        if group == 100 {
            assert_download_triggers(parent);
        }
    }
}

#[test]
fn alternate_files_share_one_projection() {
    use std::sync::atomic::Ordering;

    let bytes = builtin::find(conform::SOURCE).unwrap().1.bytes;
    let address = conform::address();
    let package = package::read(bytes).unwrap();
    // Derive the expected PNGs independently of the cache under test.
    let (_, made) = conform::served(bytes, &package, address).unwrap();
    assert!(made.len() > 1);

    for png in made.into_values() {
        let hash = blake3::hash(&png).to_hex();
        let file = File::Image {
            hash: hash.as_str(),
            ext: "png",
        };
        assert_eq!(body(bytes, address, file).unwrap().unwrap().bytes, png);
    }
    assert!(body(bytes, address, File::Stylesheet).unwrap().is_some());
    assert!(!super::frames(bytes, address).unwrap().is_empty());
    assert_eq!(
        super::projection::ALTERNATE_BUILDS.load(Ordering::Relaxed),
        1
    );
}

/// Finding F3: an open menu's title keeps its pressed art. Every built-in
/// whose menu titles (or their parts) carry Down art serves that art on
/// `:is(:active, [data-expanded], [data-expanded] *)`, never on `:active`
/// alone, so the shell's open trigger (`data-expanded`) shows it.
#[test]
fn an_open_menus_title_shows_its_pressed_art() {
    use rekindle_types::dto::skin::RegionState;
    use rekindle_types::dto::skin_tree::SkinNode;
    fn down_titles(nodes: &[SkinNode], under_title: bool, out: &mut usize) {
        for n in nodes {
            let title = under_title || n.role == NodeRole::MenuTitle;
            if title
                && n.paint_art()
                    .is_some_and(|a| a.states.contains_key(&RegionState::Down))
            {
                *out += 1;
            }
            down_titles(&n.children, title, out);
        }
    }
    let mut packs = 0;
    for pack in &builtin::PACKS {
        let c = validate::run(pack.bytes).unwrap();
        let m = manifest::served(&package::read(&c.bytes).unwrap()).unwrap();
        let mut titles = 0;
        for layout in m.windows.values() {
            if let Some(tree) = &layout.tree {
                down_titles(&tree.root, false, &mut titles);
            }
        }
        if titles == 0 {
            continue;
        }
        packs += 1;
        let sheet = stylesheet(&c.bytes, &c.address()).unwrap();
        assert!(
            sheet.css.contains(crate::skin_tree::css::DOWN),
            "{}: {titles} menu titles with pressed art, none shown while open",
            pack.id
        );
    }
    assert!(packs > 0, "no built-in has pressed menu-title art");
}

/// Plan item 14 (e): every built-in serves the menu art roles the shell's
/// menus read: the three marks always, and the panel, highlight and
/// separator images wherever the pack draws that role.
#[test]
fn every_built_in_serves_its_menu_art_roles() {
    let mut highlighted = 0;
    for pack in &builtin::PACKS {
        let c = validate::run(pack.bytes).unwrap();
        let sheet = stylesheet(&c.bytes, &c.address()).unwrap();
        for mark in [
            "--skin-menu-check-mark:",
            "--skin-menu-radio-mark:",
            "--skin-menu-arrow-mark:",
        ] {
            assert!(sheet.css.contains(mark), "{}: {mark}", pack.id);
        }
        if let Some(at) = sheet.css.find("--skin-menu-highlight-image: url(\"") {
            highlighted += 1;
            let url = &sheet.css[at..];
            assert!(url.contains(&c.address()), "{}: {url:.80}", pack.id);
        }
    }
    assert!(highlighted > 0, "no built-in's menu titles serve hover art");
}
