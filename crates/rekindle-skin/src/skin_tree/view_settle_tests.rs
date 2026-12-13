//! Show-trigger cycles are refused at import; every built-in settles.

use rekindle_types::dto::skin_action::{EngineView, NodeTrigger, SkinAction, SkinEvent};
use rekindle_types::dto::skin_tree::{Anchor, NodeRole, NodeSpan, SkinNode};

use super::check;

fn node(id: &str, triggers: Vec<NodeTrigger>) -> SkinNode {
    let span = NodeSpan::Fixed {
        at: Anchor::Start(0),
        size: 24,
    };
    SkinNode {
        id: id.to_owned(),
        role: NodeRole::Decor,
        x: span.clone(),
        y: span,
        z: 0,
        art: None,
        text: None,
        label: None,
        title_art: None,
        inset: None,
        target: None,
        fit: None,
        shows_with: None,
        control_group: None,
        disabled_by: None,
        triggers,
        children: Vec::new(),
    }
}

fn shows(on: EngineView, to: EngineView) -> NodeTrigger {
    NodeTrigger {
        on: SkinEvent::Show(on),
        run: SkinAction::ShowView(to),
    }
}

#[test]
fn show_triggers_that_page_back_to_a_view_they_left_are_refused() {
    let tree = vec![node(
        "Pager",
        vec![
            shows(EngineView::Friends, EngineView::Communities),
            shows(EngineView::Communities, EngineView::Friends),
        ],
    )];
    assert!(check("windows.main.tree", &tree).is_err());
}

#[test]
fn show_triggers_that_move_on_once_settle() {
    let tree = vec![node(
        "Pager",
        vec![
            shows(EngineView::Friends, EngineView::Communities),
            shows(EngineView::Servers, EngineView::Files),
        ],
    )];
    assert!(check("windows.main.tree", &tree).is_ok());
}

#[test]
fn every_builtin_settles() {
    for pack in crate::builtin::PACKS {
        assert!(crate::validate::run(pack.bytes).is_ok(), "{}", pack.id);
    }
}
