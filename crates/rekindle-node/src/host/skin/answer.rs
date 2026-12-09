//! The router's answer to an admitted skin request ([`answer`]) and the
//! state an admitted press commits: each window's Always on Top (plan item
//! 14 (b)), which the menus' check reads.

use rekindle_ipc::protocol::{IpcRequest, IpcResponse};
use rekindle_types::dto::skin_action::SkinAction as A;

/// Each window's Always on Top, by label (`AlwaysOnTop`): what its menus'
/// check shows and the next press flips.
#[derive(Debug, Default)]
pub(crate) struct OnTop(parking_lot::Mutex<std::collections::BTreeSet<String>>);

impl OnTop {
    pub(crate) fn get(&self, window: &str) -> bool {
        self.0.lock().contains(window)
    }

    fn flip(&self, window: &str) {
        let mut all = self.0.lock();
        if !all.remove(window) {
            all.insert(window.to_owned());
        }
    }

    /// A window closed: its state goes with it.
    pub(crate) fn forget(&self, window: &str) {
        self.0.lock().remove(window);
    }
}

/// The router's answer to an admitted `RunSkinAction` (its run was
/// resolved by [`super::actions::resolve`]; `HostApi::call` answers with it), and to
/// `SkinSelectionSet` and `SkinViewShown` (plan SK2-N4: the window's view,
/// which its launched popups show). An admitted `AlwaysOnTop` commits its
/// flip.
pub(crate) fn answer(skin: &super::SkinState, request: IpcRequest) -> IpcResponse {
    match request {
        IpcRequest::RunSkinAction {
            window,
            action: A::AlwaysOnTop,
            ..
        } => {
            skin.on_top.flip(&window);
            IpcResponse::ok(&())
        }
        IpcRequest::RunSkinAction { .. } => IpcResponse::ok(&()),
        IpcRequest::SkinSelectionSet { window, selection } => {
            skin.selection.set(&window, selection);
            IpcResponse::ok(&())
        }
        IpcRequest::SkinViewShown { window, view } => {
            skin.views.show(&window, view);
            IpcResponse::ok(&())
        }
        other => unreachable!("{} is not a skin action request", other.name()),
    }
}
