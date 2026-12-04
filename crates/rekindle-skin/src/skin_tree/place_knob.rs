//! The Communities stop on a knob-switched pack (rule N4, [`super`]):
//! Combat's dial gets a `Knob(Communities)` stop after its last view's.

use rekindle_types::dto::skin_action::{EngineView, NodeTrigger, SkinAction, SkinEvent};
use rekindle_types::dto::skin_tree::{NodeGlyph, NodeLabel, NodeRole, SkinNode};

use super::{suffix_ids, Target, C, WORDS};

/// A `Knob(Communities)` stop after the stop of the last view `knob`
/// turns to: the last stop whose view no earlier stop shows. A later stop
/// that shows an earlier view is the dial's return sweep (Combat's
/// `Knob04`, back through Servers to Friends) and stays where the pack
/// put it, so the clone turns on to it as the stop it follows did:
/// Friends, Servers, Files, Communities, Servers, Friends.
pub(super) fn add_knob(knob: &mut Vec<SkinNode>, knob_group: Option<u16>, at: Target) {
    let key = |c: &SkinNode| match c.role {
        NodeRole::Knob(k) => Some(k),
        _ => None,
    };
    let Some(last) = (0..knob.len())
        .rev()
        .find(|&i| key(&knob[i]).is_some_and(|k| !knob[..i].iter().any(|c| key(c) == Some(k))))
    else {
        return;
    };
    let Ok(stop) = u16::try_from(knob.len()) else {
        return;
    };
    let mut new = knob[last].clone();
    suffix_ids(&mut new);
    new.role = NodeRole::Knob(C);
    new.shows_with = Some(C);
    // The copied face is the last view's (Combat's `c_knob_03`, its pointer
    // at the Files dot): the Communities glyph covers the copied pointer,
    // in the face's own colours ([`super::glyph_face`]), so this stop's
    // face is its own.
    new.label = Some(NodeLabel {
        text: WORDS.to_owned(),
        cover: None,
        glyph: Some(NodeGlyph::Communities),
        style: None,
        faces: None,
        words_span: None,
    });
    let views_group = at.group;
    for t in &mut knob[last].triggers {
        match &mut t.run {
            SkinAction::GroupPage { group, page } if Some(*group) == knob_group => *page = stop,
            SkinAction::GroupPage { group, page } if Some(*group) == views_group => *page = at.page,
            SkinAction::ShowView(v) => *v = EngineView::Communities,
            _ => {}
        }
    }
    if views_group.is_none() {
        let presses: Vec<SkinEvent> = knob[last]
            .triggers
            .iter()
            .filter(|t| t.presses())
            .map(|t| t.on)
            .collect();
        for on in presses {
            knob[last].triggers.push(NodeTrigger {
                on,
                run: SkinAction::ShowView(EngineView::Communities),
            });
        }
    }
    knob.push(new);
}
