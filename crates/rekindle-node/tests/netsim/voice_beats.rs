//! Plan E3.4 S8-pre on the shell mode: a member's voice join reaches a
//! peer's voice roster from beats alone. The netsim's shells run no
//! registry poll (`BareShell::presence_refresh` does nothing), so every roster they are handed comes
//! from the beat view (`view::reconcile_voice`). The creator runs on the
//! daemon mode: a shell-mode node answers no bootstrap request in the
//! netsim (`shell_node.rs`: that answer is `src-tauri`'s until F1), so the
//! two shell members join through it, as `shell_member_route` does.
//!
//! A daemon member's voice session is the Host's own (`host::own_voice`):
//! its `VoiceJoin` and `VoiceLeave` write its beat at once, so a shell
//! member's roster lists it and drops it well inside one scheduled beat.

use std::sync::Arc;
use std::time::Duration;

use rekindle_ipc::protocol::{voice, IpcRequest, OwnVoiceView};
use rekindle_node::host::ShellHooks;

use crate::beat_engine::AT_ONCE;
use crate::community::Community;
use crate::harness::{eventually, start_with};
use crate::shell_node::{BareShell, SimMode};

const VOICE: &str = "0123456789abcdef0123456789abcdef";

/// Below the model's fastest DHT set (`rekindle_netsim::latency::SET`,
/// 0.33 s measured): a voice request that awaited its beat's write could
/// not answer inside it (a live set takes seconds, past the CLI's 5 s).
const ANSWERS_BEFORE_A_SET: Duration = Duration::from_millis(300);

/// Whether the last roster `shell` was handed for `community` puts
/// `member` live in `channel` (`None`: in no channel).
fn last_claim(shell: &BareShell, community: &str, member: &str, channel: Option<&str>) -> bool {
    (shell.session.rosters.lock().iter().rev())
        .find(|(c, _)| c == community)
        .is_some_and(|(_, rows)| {
            rows.iter().any(|r| {
                r.pseudonym_hex == member
                    && r.voice_channel_id.as_deref() == channel
                    && (channel.is_none() || r.fresh)
            })
        })
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_voice_join_and_leave_reach_a_peer_roster_from_beats_alone() {
    let shells: Vec<Arc<BareShell>> = (0..3).map(|_| Arc::new(BareShell::default())).collect();
    let nodes = start_with(3, 5531, &|i| {
        if i == 0 {
            return (SimMode::Daemon, None);
        }
        let shell = Arc::clone(&shells[i]) as Arc<dyn ShellHooks>;
        (SimMode::Shell, Some(shell))
    })
    .await;
    let mut community = Community::create_on(nodes).await;
    community.join(1).await;
    community.join(2).await;
    let anchor = community.anchor.clone();
    let member = community.pseudonym(1).await;

    shells[1]
        .session
        .voice
        .lock()
        .insert(anchor.clone(), VOICE.to_owned());
    community.nodes[1].host.voice_presence_changed(&anchor);
    assert!(
        eventually(&community.sim, Duration::from_secs(120), || async {
            last_claim(&shells[2], &anchor, &member, Some(VOICE))
        })
        .await,
        "the peer's voice roster shows the member in the channel from its beat"
    );

    shells[1].session.voice.lock().clear();
    community.nodes[1].host.voice_presence_changed(&anchor);
    assert!(
        eventually(&community.sim, Duration::from_secs(120), || async {
            last_claim(&shells[2], &anchor, &member, None)
        })
        .await,
        "the member's leave beat takes it out of the peer's voice roster"
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_daemon_members_voice_join_and_leave_reach_a_shell_roster_at_once() {
    let shell = Arc::new(BareShell::default());
    let nodes = start_with(3, 5537, &|i| {
        if i < 2 {
            return (SimMode::Daemon, None);
        }
        (
            SimMode::Shell,
            Some(Arc::clone(&shell) as Arc<dyn ShellHooks>),
        )
    })
    .await;
    let mut community = Community::create_on(nodes).await;
    community.join(1).await;
    community.join(2).await;
    let anchor = community.anchor.clone();
    let member = community.pseudonym(1).await;

    let asked = tokio::time::Instant::now();
    let member_node = &community.nodes[1];
    assert_eq!(member_node.ask(voice::Status).await, None);
    let joined = member_node
        .ask(voice::Join {
            community: anchor.clone(),
            channel: VOICE.to_owned(),
            muted: false,
            deafened: false,
        })
        .await;
    assert_eq!(joined.channel, VOICE, "the daemon joined the channel");
    assert!(
        asked.elapsed() < ANSWERS_BEFORE_A_SET,
        "the join answers once the session is recorded, never after the beat's DHT set ({:?})",
        asked.elapsed()
    );
    assert!(
        eventually(&community.sim, AT_ONCE, || async {
            last_claim(&shell, &anchor, &member, Some(VOICE))
        })
        .await,
        "the join's own beat puts the daemon member in the shell's voice roster at once"
    );

    // Our mute and deafen change the session we are in, each alone.
    let muted = member_node.ask(voice::SetMuted { muted: true }).await;
    assert_eq!(
        muted,
        OwnVoiceView {
            muted: true,
            ..joined
        }
    );
    let deafened = member_node.ask(voice::SetDeafened { deafened: true }).await;
    assert_eq!(
        deafened,
        OwnVoiceView {
            deafened: true,
            ..muted
        }
    );
    assert_eq!(member_node.ask(voice::Status).await, Some(deafened.clone()));

    let asked = tokio::time::Instant::now();
    let left = member_node.ask(voice::Leave).await;
    assert!(
        asked.elapsed() < ANSWERS_BEFORE_A_SET,
        "the leave answers once the session is cleared, never after the beat's DHT set ({:?})",
        asked.elapsed()
    );
    assert_eq!(left, deafened, "the daemon left the session it was in");
    assert!(
        eventually(&community.sim, AT_ONCE, || async {
            last_claim(&shell, &anchor, &member, None)
        })
        .await,
        "the leave's own beat takes the daemon member out of the shell's voice roster"
    );
    for request in [
        IpcRequest::from(voice::Leave),
        IpcRequest::from(voice::SetMuted { muted: false }),
        IpcRequest::from(voice::SetDeafened { deafened: false }),
    ] {
        let name = request.name();
        assert!(
            member_node.call(request).await.is_err(),
            "{name} finds no voice session"
        );
    }
}
