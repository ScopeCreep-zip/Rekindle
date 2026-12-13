//! Find the conversation actions already supplied by the pack's controls.

use std::collections::BTreeSet;

use rekindle_types::dto::skin::WindowLayout;
use rekindle_types::dto::skin_action::{CallControl, SkinAction};
use rekindle_types::dto::skin_tree::SkinNode;

fn collect(
    nodes: &[SkinNode],
    layout: &WindowLayout,
    visited: &mut BTreeSet<String>,
    controls: &mut BTreeSet<CallControl>,
) {
    use CallControl as C;
    use SkinAction as A;
    for node in nodes {
        for press in node.presses() {
            let control = match &press.run {
                A::HostVoiceChat => C::Start,
                A::VoiceChat => C::Join,
                A::HostGroupVoiceChat => C::GroupStart,
                A::GroupVoiceChat => C::GroupJoin,
                A::CancelVoiceChat => C::Cancel,
                A::LeaveVoiceChat => C::End,
                A::LeaveGroupVoiceChat => C::GroupEnd,
                A::EndVoiceChat => {
                    controls.insert(C::Cancel);
                    C::End
                }
                A::VideoChat => C::Video,
                A::LaunchPopup(popup) => {
                    if let (Some(spec), true) = (
                        layout.popups.get(&popup.popup),
                        visited.insert(popup.popup.clone()),
                    ) {
                        collect(&spec.tree.root, layout, visited, controls);
                    }
                    continue;
                }
                _ => continue,
            };
            controls.insert(control);
        }
        collect(&node.children, layout, visited, controls);
    }
}

pub(crate) fn authored(layout: &WindowLayout) -> Vec<CallControl> {
    let mut controls = BTreeSet::new();
    if let Some(tree) = &layout.tree {
        collect(&tree.root, layout, &mut BTreeSet::new(), &mut controls);
    }
    controls.into_iter().collect()
}

#[cfg(test)]
#[path = "call_controls_tests.rs"]
mod tests;
