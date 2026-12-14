use rekindle_ipc::protocol::IpcResponse;
use rekindle_types::dto::skin_action::SkinAction as A;
use rekindle_types::dto::skin_run::{CallOp, ShellOp, SkinRun};

use super::super::actions::{map, Mapped, Selected as Selection};
use super::super::reads::{self, Reads};

/// `GroupVoiceChat` (and a group window's `VoiceChat`) joins the group's
/// call in progress; a group window's `HostGroupVoiceChat` opens the
/// Start Group Call panel scoped to the group and prefilled with its
/// roster, the buddy list's opens the plain panel.
#[test]
fn group_voice_chat_joins_the_group_call_and_host_starts_one() {
    use reads::GroupCall;
    use rekindle_types::dto::skin_run::{GroupCallInvitee, ShellPanel};
    let roster = vec![
        GroupCallInvitee {
            pubkey: "b".into(),
            display_name: "Bea".into(),
        },
        GroupCallInvitee {
            pubkey: "c".into(),
            display_name: "Cy".into(),
        },
    ];
    let reads = |call_id: Option<&str>| Reads {
        group_call: Some(GroupCall {
            group_id: "g1".into(),
            group_name: "Raid".into(),
            members: roster.clone(),
            call_id: call_id.map(str::to_owned),
        }),
        ..Reads::default()
    };
    for action in [A::GroupVoiceChat, A::VoiceChat] {
        assert!(matches!(
            map(&action, Selection::default(), &reads(Some("gc1"))),
            Ok(Mapped::Run(SkinRun::Shell(ShellOp::Call(CallOp::JoinGroup { ref group_id, ref call_id }))))
                if group_id == "g1" && call_id == "gc1"
        ));
        assert!(matches!(
            map(&action, Selection::default(), &reads(None)),
            Err(IpcResponse::Error { code: 409, .. })
        ));
    }
    assert!(matches!(
        map(&A::GroupVoiceChat, Selection::default(), &Reads::default()),
        Err(IpcResponse::Error { code: 409, .. })
    ));
    // Symbiosis's group window draws `hostVoiceChat` on its Host button
    // (`ChatButtonCall`): it starts the group's call, never a 1:1 call.
    for action in [A::HostGroupVoiceChat, A::HostVoiceChat] {
        assert!(matches!(
            map(&action, Selection::default(), &reads(None)),
            Ok(Mapped::Run(SkinRun::Shell(ShellOp::StartGroupCall { ref group_id, ref group_name, ref members })))
                if group_id == "g1" && group_name == "Raid" && *members == roster
        ));
    }
    // A 1:1 window (no group read) keeps the 1:1 call.
    let bob = Selection {
        friend: Some("bob"),
        ..Selection::default()
    };
    assert!(matches!(
        map(&A::HostVoiceChat, bob, &Reads::default()),
        Ok(Mapped::Run(SkinRun::Shell(ShellOp::Call(CallOp::Voice { ref friend })))) if friend == "bob"
    ));
    assert!(matches!(
        map(
            &A::HostGroupVoiceChat,
            Selection::default(),
            &Reads::default()
        ),
        Ok(Mapped::Run(SkinRun::Shell(ShellOp::OpenPanel(
            ShellPanel::StartGroupCall
        ))))
    ));
}
