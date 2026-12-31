use std::rc::Rc;
use std::time::Duration;

use mlua::Lua;
use rekindle_types::epoch::Epoch;
use rekindle_types::intent::{IntentId, IntentOutcome};
use rekindle_types::subscription_events::{
    Cursor, FriendEvent, Sequenced, StreamFrame, StreamFrame::InvalidSession, SubscriptionEvent,
};
use tokio::sync::mpsc;

use super::super::play;
use super::Runtime;

const HOLD: IntentId = IntentId(uuid::Uuid::from_u128(7));

fn frame(event: SubscriptionEvent) -> StreamFrame {
    StreamFrame::Event(Box::new(Sequenced {
        cursor: Cursor {
            epoch: Epoch::restored(1),
            seq: 1,
        },
        event,
    }))
}

fn accepted(peer: &str) -> StreamFrame {
    frame(SubscriptionEvent::Friend(FriendEvent::Accepted {
        peer_key: peer.into(),
        display_name: None,
    }))
}

fn settled(hold_id: IntentId, outcome: IntentOutcome) -> StreamFrame {
    frame(SubscriptionEvent::IntentSettled { hold_id, outcome })
}

/// Play `source`, which hears `frames` once it loaded or waits, and then
/// nothing more; its code. A script that would go on for good fails.
async fn hearing(source: &str, frames: Vec<StreamFrame>) -> anyhow::Result<u8> {
    let (sent, events) = mpsc::channel(1);
    tokio::spawn(async move {
        // On paused time this passes when the script has nothing left to do.
        tokio::time::sleep(Duration::from_millis(1)).await;
        for frame in frames {
            if sent.send(frame).await.is_err() {
                return;
            }
        }
        // The connection stays open.
        sent.closed().await;
    });
    let (lua, runtime) = (Lua::new(), Rc::new(Runtime::default()));
    let rekindle = lua.create_table()?;
    runtime.install(&lua, &rekindle)?;
    let asked = Rc::clone(&runtime);
    rekindle.set(
        "outcome",
        lua.create_async_function(move |lua, review: mlua::Table| {
            let runtime = Rc::clone(&asked);
            async move { runtime.outcome(&lua, &review, Some(1_000)).await }
        })?,
    )?;
    lua.globals().set("rekindle", rekindle)?;
    let played = play(&lua, &runtime, source.as_bytes(), "test.lua", Some(events));
    tokio::time::timeout(Duration::from_secs(3600), played).await?
}

#[tokio::test(start_paused = true)]
async fn a_handler_hears_each_event_of_its_name_in_order() {
    let code = hearing(
        r#"
        local heard = ""
        rekindle.on("friend.accepted", function(ctx, ev)
            assert(ctx.origin == "event")
            heard = heard .. ev.peerKey
            if heard == "ab" then rekindle.stop(4) end
        end)
        "#,
        vec![
            accepted("a"),
            settled(HOLD, IntentOutcome::Done),
            accepted("b"),
        ],
    );
    assert_eq!(code.await.expect("it stopped"), 4);
}

#[tokio::test(start_paused = true)]
async fn a_handler_that_fails_is_not_the_scripts_end() {
    let code = hearing(
        r#"
        rekindle.on("friend.accepted", function(_, ev)
            if ev.peerKey == "a" then error("no") end
            rekindle.stop(5)
        end)
        "#,
        vec![accepted("a"), accepted("b")],
    );
    assert_eq!(code.await.expect("it stopped"), 5);
}

#[tokio::test(start_paused = true)]
async fn a_wait_returns_each_event_once_and_only_what_it_is_for() {
    let code = hearing(
        r#"
        local ev, ctx = rekindle.wait("friend.accepted", { peerKey = "b" }, 1)
        assert(ev.peerKey == "b" and ctx.origin == "event")
        ev = rekindle.wait("friend.accepted", function(ev) return ev.peerKey ~= "x" end, 1)
        assert(ev.peerKey == "a", "one that came before it is not lost")
        local none, why = rekindle.wait("friend.accepted", 1)
        assert(none == nil and why == "timeout")
        "#,
        vec![accepted("a"), accepted("b")],
    );
    assert_eq!(code.await.expect("it ended"), 0);
}

#[tokio::test(start_paused = true)]
async fn a_script_learns_how_its_review_ended_or_that_nobody_answered() {
    let other = IntentId(uuid::Uuid::from_u128(8));
    let source = format!(
        r#"
            local review = {{ intentId = "{HOLD}", expiresAtMs = 61000 }}
            assert(rekindle.outcome(review) == "declined")
            local none, why = rekindle.outcome(review)
            assert(none == nil and why == "expired")
            "#
    );
    let code = hearing(
        &source,
        vec![
            settled(other, IntentOutcome::Done),
            settled(HOLD, IntentOutcome::Declined),
        ],
    );
    assert_eq!(code.await.expect("it ended"), 0);
}

/// A revoked automation, a lock and a client too far behind are all told so.
#[tokio::test(start_paused = true)]
async fn a_wait_does_not_outlive_its_stream() {
    let waits = r#"rekindle.wait("friend.accepted")"#;
    let ended = hearing(waits, vec![InvalidSession]).await;
    assert!(ended.is_err(), "{ended:?}");

    let (lua, runtime) = (Lua::new(), Rc::new(Runtime::default()));
    let rekindle = lua.create_table().expect("a table");
    runtime.install(&lua, &rekindle).expect("installed");
    lua.globals().set("rekindle", rekindle).expect("a global");
    let (sent, events) = mpsc::channel(1);
    drop(sent);
    let closed = play(&lua, &runtime, waits.as_bytes(), "test.lua", Some(events)).await;
    assert!(closed.is_err(), "the connection closed: {closed:?}");
}

#[tokio::test(start_paused = true)]
async fn timers_run_when_due_until_they_are_cancelled() {
    let code = hearing(
        r#"
        local said = ""
        local once = rekindle.after(1.5, function(ctx) said = said .. ctx.origin end)
        local every
        every = rekindle.every(1, function()
            said = said .. "."
            if #said > 8 then every:cancel() end
        end)
        rekindle.after(0, function() assert(once:active() and every:active()) end)
        rekindle.after(9, function()
            assert(said == ".timer...", said)
            assert(not once:active() and not every:active())
            rekindle.stop(6)
        end)
        "#,
        vec![],
    );
    assert_eq!(code.await.expect("it stopped"), 6);
}

#[tokio::test(start_paused = true)]
async fn what_a_busy_script_missed_runs_once() {
    let code = hearing(
        r#"
        local runs = 0
        local timer = rekindle.every(1, function()
            runs = runs + 1
            if runs == 1 then rekindle.wait("friend.accepted", 5.5) end
        end)
        rekindle.after(7.2, function() timer:cancel(); rekindle.stop(runs) end)
        "#,
        vec![],
    );
    // At 1 s, then busy to 6.5 s, one for all missed, and the one after it
    // is due only at 7.5 s.
    assert_eq!(code.await.expect("it stopped"), 2);
}

#[tokio::test(start_paused = true)]
async fn mistakes_are_said_and_a_script_that_is_over_ends() {
    let code = hearing(
        r#"
        assert(not pcall(rekindle.on, "friend.nothing", function() end))
        assert(not pcall(rekindle.wait, "friend"))
        assert(not pcall(rekindle.every, 0, function() end))
        assert(not pcall(rekindle.after, -1, function() end))
        "#,
        vec![],
    );
    assert_eq!(code.await.expect("nothing is left to run"), 0);
    let too_many = hearing(
        r#"
        for _ = 1, 1025 do pcall(rekindle.after, 60, function() end) end
        rekindle.wait("friend.accepted")
        "#,
        vec![],
    );
    assert_eq!(too_many.await.expect("it was stopped"), 1);
    let failed = hearing("error('no')", vec![]).await;
    assert!(format!("{:#}", failed.expect_err("it failed")).contains("test.lua:1"));
}

/// A grant without events still runs what needs none.
#[tokio::test(start_paused = true)]
async fn without_events_only_what_asks_for_them_fails() {
    let (lua, runtime) = (Lua::new(), Rc::new(Runtime::default()));
    runtime.refuse("not granted".into());
    let rekindle = lua.create_table().expect("a table");
    runtime.install(&lua, &rekindle).expect("installed");
    lua.globals().set("rekindle", rekindle).expect("a global");
    let source = br#"
        local ok, err = pcall(rekindle.wait, "friend.accepted")
        assert(not ok and tostring(err):find("not granted"))
        rekindle.after(1, function() rekindle.stop(3) end)
    "#;
    let code = play(&lua, &runtime, source, "test.lua", None).await;
    assert_eq!(code.expect("it stopped"), 3);
}
