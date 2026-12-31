use rekindle_client::attach::State;
use rekindle_types::display::{Check, CheckStatus};

use super::{here, name_of, trouble_of, troubles};
use crate::store::Network;

/// The Host counts peers in two places; the person has one problem.
#[test]
fn a_problem_is_told_once_and_the_worst_comes_first() {
    let checks = [
        Check::warn("transport.peer_count", "transport", "0"),
        Check::warn("network.peers_total", "network", "0"),
        Check::pass("node.state", "node", "ready"),
        Check::fail("transport.attachment", "transport", "Detached"),
    ];
    let found = troubles(&checks);
    let names: Vec<&str> = found.iter().map(|check| name_of(check)).collect();
    assert_eq!(names, ["Network link", "Known peers"]);
    assert_eq!(found[0].status, CheckStatus::Fail);
}

/// A check a newer Host adds is shown in its words, never dropped.
#[test]
fn a_check_with_no_words_here_is_told_in_the_hosts() {
    let check = Check::warn("later.check", "later", "x").with_description("the Host's words");
    assert_eq!(name_of(&check), "later.check");
    assert_eq!(trouble_of(&check), "the Host's words");
}

#[test]
fn what_this_client_knows_is_told_without_the_host() {
    let rows = here(&State::Detached, &Network::default());
    let service = rows
        .iter()
        .find(|row| row.text == "Rekindle service")
        .expect("the service is named");
    assert_eq!(service.right, "Not started");
    assert!(
        !rows.iter().any(|row| row.text == "Network"),
        "what is not known now is not told"
    );
}

#[test]
fn mismatched_installation_explains_repair_and_offers_executable_actions() {
    use crate::input::action::Action;
    use crate::overlay::picker::Does;
    use crate::pane::list::Item;
    use rekindle_client::attach::Ended;

    let page =
        super::recovery(&State::Ended(Ended::StaleDaemon), false, None).expect("local repair page");
    assert!(page.rows.iter().any(|row| {
        row.detail
            .as_deref()
            .is_some_and(|detail| detail.contains("The attempted service was stopped."))
    }));
    for action in [Action::Reconnect, Action::Detach] {
        assert!(page
            .rows
            .iter()
            .any(|row| row.item == Some(Item::Run(action))));
    }
    let command = page
        .choices
        .iter()
        .flatten()
        .find_map(|choice| match &choice.does {
            Ok(Does::Copy(command)) => Some(command),
            _ => None,
        })
        .expect("copyable repair command");
    for package in ["rekindle-node", "rekindle-tui", "rekindle-cli"] {
        assert!(command.contains(&format!("-p {package}")));
    }
    assert!(super::recovery(&State::Detached, false, None).is_none());
}

#[test]
fn restart_is_confirmed_and_refuses_duplicate_work_while_showing_progress() {
    use crate::overlay::{picker::Does, prompt::Asking};
    use rekindle_client::attach::Ended;

    for ended in [Ended::StaleDaemon, Ended::OtherBuild] {
        for pending in [false, true] {
            let page = super::recovery(&State::Ended(ended), pending, Some("Restart progress"))
                .expect("recovery");
            let restart = page
                .choices
                .iter()
                .flatten()
                .find(|choice| choice.label == "Restart rekindled")
                .expect("restart");
            if pending {
                assert!(restart.does.is_err());
            } else {
                assert!(matches!(
                    restart.does,
                    Ok(Does::Prompt(Asking::RestartDaemon))
                ));
            }
            assert!(page.rows.iter().any(|row| {
                row.text == "Restart status"
                    && row.detail.as_deref() == Some("Restart progress")
                    && row.right.is_empty()
            }));
            assert_eq!(page.rows.iter().filter(|row| row.heading).count(), 1);
        }
    }
}

#[test]
fn recovery_keeps_problem_result_and_controls_in_one_reading_column() {
    use std::sync::Arc;

    use ratatui::{buffer::Buffer, layout::Rect};
    use rekindle_client::attach::Ended;

    use crate::overlay::page_view::PageView;
    use crate::tokens::{Chrome, Theme};

    const REPORT: &str = "Restart found different installed builds. Rebuild the background service and this app together, then launch the matching app and retry.";
    for chrome in [Chrome::Quiet, Chrome::Pipes] {
        let theme = Theme::narrowest().expect("theme").with_chrome(chrome);
        let mut view = PageView::loading("Connection", Arc::new(|| {}));
        view.show(
            super::recovery(&State::Ended(Ended::StaleDaemon), false, Some(REPORT))
                .expect("repair page"),
        );
        for width in [160, 40, 84, 160] {
            let area = Rect::new(0, 0, width, 40);
            let mut buffer = Buffer::empty(area);
            view.draw(&theme, area, &mut buffer);
            let node = view.node(area);
            assert_eq!(node.children.len(), 1, "one recovery flow at {width}");
            let panel = &node.children[0];
            let result = panel
                .children
                .iter()
                .find(|row| row.name == "Restart status")
                .expect("persistent restart result");
            assert!(result.bounds.height > 1, "result wraps at {width}");
            let mut text = String::new();
            for y in result.bounds.top()..result.bounds.bottom() {
                for x in result.bounds.left()..result.bounds.right() {
                    text.push_str(buffer[(x, y)].symbol());
                }
                text.push(' ');
            }
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(text.contains(REPORT), "{chrome:?}, {width}: {text}");
            for name in ["Restart rekindled", "Retry after repair", "Exit Rekindle"] {
                let control = panel
                    .children
                    .iter()
                    .find(|row| row.name == name)
                    .expect("recovery control");
                assert!(!control.bounds.is_empty(), "{name} at {width}");
                assert_eq!(control.bounds.x, result.bounds.x);
                assert!(control.bounds.y >= result.bounds.bottom());
            }
        }
    }
}
