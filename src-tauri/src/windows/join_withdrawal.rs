//! A community window closing ends the withdrawal of its community's join
//! (defect 160): the banner it showed is dismissed by its close control.
//! The Host owns the state (`Host::join_withdrawal_dismissed`); this only
//! maps the closed window's label to the communities it may have shown.

use rekindle_node::host::Host;
use rekindle_types::key_format;

use crate::window_labels as labels;

/// The window `label` was destroyed: end the withdrawal of each community
/// whose own window it was. Only a community's own window label matches
/// (`community-` and its record key's prefix), never the community browser
/// or any other window; a reload or a skin switch keeps the window, so
/// neither ends it. Logs nothing that names a community.
pub fn window_closed(host: &Host, label: &str) {
    if !label.starts_with("community-") {
        return;
    }
    for community in host.withdrawn_communities() {
        let Ok(key) = key_format::record_key(&community) else {
            continue;
        };
        if labels::community_label(Some(&key)) == label {
            host.join_withdrawal_dismissed(&community);
        }
    }
}

#[cfg(test)]
#[path = "join_withdrawal_tests.rs"]
mod tests;
