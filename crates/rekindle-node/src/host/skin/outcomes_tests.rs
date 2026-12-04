//! Plan item 15 (b): every action has a declared outcome, the table the
//! e2e oracle reads holds one row per action kind, and each row agrees with
//! what the action table answers (so the oracle and the dispatch cannot
//! drift). Then the outcomes the critique named: G07, IV05, T22/CO11,
//! BL21/BL29, CO08, CO20.

use std::collections::BTreeSet;

use rekindle_ipc::protocol::IpcResponse;

use rekindle_types::dto::local_search::LocalSearchScope;
use rekindle_types::dto::skin_action::{PopupRef, SkinAction as A};
use rekindle_types::dto::skin_run::{CallOp, ShellOp, SkinRun};
use rekindle_types::dto::transfer::TransferTarget;

use super::actions::{map, Mapped, Selected};
use super::outcome_table::{kind, samples, table, APP_CONTROLS};
use super::outcomes::{outcome, ActionOutcome as O};
use super::reads::Reads;
use super::rooms::{Room, Rooms};

/// A refusal's words (`IpcResponse::Error`'s message).
fn words(refused: &IpcResponse) -> Option<&str> {
    match refused {
        IpcResponse::Error { message, .. } => Some(message),
        _ => None,
    }
}

/// Whether shell operation `op` is the outcome `declared`.
fn shell_agrees(op: &ShellOp, declared: O) -> bool {
    use ShellOp as S;
    match op {
        S::OpenMenu { .. } => declared == O::OpensMenu,
        S::OpenChat { .. }
        | S::OpenProfile { .. }
        | S::OpenSafetyNumber { .. }
        | S::OpenGroupChat { .. }
        | S::OpenCommunity { .. }
        | S::OpenCommunityInfo { .. }
        | S::ShowSettings(_)
        | S::LaunchPopup(_)
        | S::ShowCall { .. }
        | S::Call(
            CallOp::Voice { .. }
            | CallOp::Video { .. }
            | CallOp::Answer { .. }
            | CallOp::JoinGroup { .. }
            | CallOp::JoinVoice { .. },
        ) => matches!(declared, O::OpensWindow { .. }),
        S::OpenPanel(_)
        | S::NewRoom { .. }
        | S::InviteToRoom { .. }
        | S::OpenSearch { .. }
        | S::OpenGameInvite { .. }
        | S::ReportBug => matches!(declared, O::OpensDialog { .. }),
        S::LeaveCommunity { .. } => matches!(declared, O::ShowsReview { .. }),
        S::Quit | S::CopyKey | S::PlaySound(_) => matches!(declared, O::Sends { .. }),
        _ => matches!(declared, O::Toggles { .. }),
    }
}

/// A window with a friend's call ringing and a joined room selected: the
/// state each row's outcome is declared for (a room command's room).
fn rich_reads() -> Reads {
    Reads {
        ringing_call: Some("call-1".into()),
        rooms: Rooms {
            selected: Some(Room::Joined("g1".into())),
            ..Rooms::default()
        },
        ..Reads::default()
    }
}

/// Every sampled action (one per variant) maps to what its row declares:
/// a menu opens a menu, a request sends (or is reviewed by the gate, or
/// toggles a Host state), a shell operation opens, toggles or reviews as
/// declared, a gap shows its refusal, and a refusal for the window's state
/// carries words.
#[test]
fn every_rows_outcome_is_what_the_action_table_answers() {
    let transfer = (
        "att".to_owned(),
        TransferTarget::Channel {
            community: "c1".into(),
            channel_id: "ch".into(),
        },
    );
    let server = (4181, "10.0.0.1:27015".to_owned());
    let search = LocalSearchScope::Friends;
    let selected = Selected {
        friend: Some("bobkey"),
        transfer: Some(&transfer),
        server: Some(&server),
        search: Some(&search),
        community: Some("c1"),
    };
    let reads = rich_reads();
    for action in samples() {
        let declared = outcome(&action);
        match map(&action, selected, &reads) {
            Ok(Mapped::Run(SkinRun::Shell(op))) => {
                assert!(
                    shell_agrees(&op, declared),
                    "{action:?}: {op:?} vs {declared:?}"
                );
            }
            Ok(Mapped::Run(SkinRun::NotBuiltYet { message, .. })) => {
                assert_eq!(declared, O::ShowsRefusal, "{action:?}");
                assert!(!message.is_empty());
            }
            Ok(Mapped::Run(other)) => panic!("{action:?}: {other:?}"),
            Ok(Mapped::Request(_)) => assert!(
                matches!(
                    declared,
                    O::Sends { .. }
                        | O::ShowsReview { .. }
                        | O::Toggles { .. }
                        | O::OpensWindow { .. }
                ),
                "{action:?}: a request, declared {declared:?}"
            ),
            Err(refused) => {
                assert!(words(&refused).is_some_and(|m| !m.is_empty()), "{action:?}");
            }
        }
    }
}

/// The table the oracle reads has one row per action kind (every
/// `SkinAction` variant is sampled) and each app control the critique
/// named, each with something to observe.
#[test]
fn the_table_has_a_row_for_every_action_kind() {
    let rows = table();
    let kinds: BTreeSet<String> = samples().iter().map(kind).collect();
    let actions: BTreeSet<String> = rows.iter().map(|r| r.action.clone()).collect();
    for k in &kinds {
        assert!(actions.contains(k), "{k} has no row");
    }
    assert_eq!(rows.len(), kinds.len() + APP_CONTROLS.len());
    for row in &rows {
        assert!(!row.observed.is_empty(), "{}", row.action);
    }
    for key in ["selectMessages", "membersToggle", "groupSend", "groupCall"] {
        assert!(actions.contains(&format!("app.{key}")), "{key}");
    }
}

/// T22, CO11, BL21: the InfoView and toolbar launchers open their popup
/// window, declared and dispatched alike.
#[test]
fn a_popup_launcher_opens_its_popup() {
    let action = A::LaunchPopup(PopupRef {
        popup: "Infoskin".into(),
    });
    assert_eq!(outcome(&action), O::OpensWindow { window: "popup" });
    assert!(matches!(
        map(&action, Selected::default(), &Reads::default()),
        Ok(Mapped::Run(SkinRun::Shell(ShellOp::LaunchPopup(_))))
    ));
}

/// IV05: a Voice press with no call ringing is refused with the Host's
/// words; with one ringing it answers it (the call window).
#[test]
fn voice_answers_a_ringing_call_and_refuses_with_words_otherwise() {
    let friend = Selected {
        friend: Some("bobkey"),
        ..Selected::default()
    };
    let refused = map(&A::VoiceChat, friend, &Reads::default()).unwrap_err();
    assert_eq!(words(&refused), Some("No call from them is ringing."));
    assert!(matches!(
        map(&A::VoiceChat, friend, &rich_reads()),
        Ok(Mapped::Run(SkinRun::Shell(ShellOp::Call(
            CallOp::Answer { .. }
        ))))
    ));
}
