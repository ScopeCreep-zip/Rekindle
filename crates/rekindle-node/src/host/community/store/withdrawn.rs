//! A withdrawal ends membership and publishes its event once. A community
//! window that hydrates afterwards reads the last view from the Host
//! (ADR 0013). The view lasts until re-join, dismissal or the end of the session.

use std::collections::BTreeMap;

use rekindle_types::dto::community::CommunityView;

use super::CommunityStore;

impl CommunityStore {
    pub(in crate::host) fn keep_withdrawn(&self, view: CommunityView) {
        self.withdrawn.lock().insert(view.id.clone(), view);
    }

    pub(in crate::host) fn withdrawn_reasons(&self) -> BTreeMap<String, String> {
        self.withdrawn
            .lock()
            .values()
            .filter_map(|view| {
                Some((
                    view.id.clone(),
                    view.withdrawn.as_ref()?.reason_text.clone(),
                ))
            })
            .collect()
    }

    pub(crate) fn withdrawn_reason(&self, community: &str) -> Option<String> {
        Some(
            self.withdrawn
                .lock()
                .get(community)?
                .withdrawn
                .as_ref()?
                .reason_text
                .clone(),
        )
    }

    /// Terminal callers may address a withdrawn join by a unique name.
    pub(crate) fn withdrawn_target(&self, target: &str) -> Option<(String, String)> {
        let views = self.withdrawn.lock();
        let view = if let Some(view) = views.get(target) {
            view
        } else {
            let name = target.to_lowercase();
            let mut matching = views
                .values()
                .filter(|view| view.name.to_lowercase() == name);
            let view = matching.next()?;
            if matching.next().is_some() {
                return None;
            }
            view
        };
        let reason = view.withdrawn.as_ref()?.reason_text.clone();
        Some((view.id.clone(), reason))
    }

    pub(crate) fn withdrawn_channel_reason(&self, channel: &str) -> Option<String> {
        let views = self.withdrawn.lock();
        let view = views
            .values()
            .find(|view| view.channels.iter().any(|entry| entry.id == channel))?;
        Some(view.withdrawn.as_ref()?.reason_text.clone())
    }

    pub(in crate::host) fn dismiss_withdrawn(&self, community: &str) -> bool {
        self.withdrawn.lock().remove(community).is_some()
    }

    /// Include retained views after the async reads. A withdrawal during
    /// those reads replaces its live view in the snapshot.
    pub(in crate::host) fn append_withdrawn_views(&self, views: &mut Vec<CommunityView>) {
        let held = self.map().read();
        let withdrawn = self.withdrawn.lock();
        views.retain(|view| held.contains_key(&view.id) || !withdrawn.contains_key(&view.id));
        views.extend(
            withdrawn
                .values()
                .filter(|view| !held.contains_key(&view.id))
                .cloned(),
        );
    }
}
