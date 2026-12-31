//! What a script hears and what it does later: events, timers and its end.
//!
//! A script does one thing at a time. Its top level runs first, then its
//! handlers and timers, one after the other, until none is left or it stops.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

use mlua::{Function, IntoLua as _, Lua, MultiValue, Table, UserData, UserDataMethods, Value};
use rekindle_ipc::api;
use rekindle_types::subscription_events::{StreamFrame, SubscriptionEvent};
use tokio::sync::{mpsc, Notify};
use tokio::time::Instant;

use super::{json, say};
use crate::watch::{self, Heard};

/// Events held for a handler that is busy, or for a wait still to come.
const BACKLOG: usize = 4096;
/// Timers a script can have at once.
const MAX_TIMERS: usize = 1024;

struct Event {
    /// Its number among those this script heard.
    seq: u64,
    name: String,
    fields: serde_json::Value,
    /// A wait returned it; no other does.
    taken: Cell<bool>,
}

struct Handler {
    name: String,
    /// The first event it is for: what came before it was set is not.
    from: u64,
    run: Function,
}

struct Timer {
    due: Cell<Instant>,
    /// Between two runs; `None` runs once.
    every: Option<Duration>,
    active: Cell<bool>,
    run: Function,
}

/// A timer as a script holds it.
struct TimerHandle(Rc<Timer>);

impl UserData for TimerHandle {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("cancel", |_, this, ()| {
            this.0.active.set(false);
            Ok(())
        });
        methods.add_method("active", |_, this, ()| Ok(this.0.active.get()));
    }
}

/// Which events a wait is for.
enum Filter {
    Any,
    /// Each of these fields has this value.
    Fields(serde_json::Map<String, serde_json::Value>),
    /// It returns true for one.
    Chosen(Function),
}

#[derive(Default)]
struct State {
    /// The top level returned.
    loaded: bool,
    /// Why this script hears no events.
    refused: Option<String>,
    events: VecDeque<Rc<Event>>,
    /// The number the next event gets.
    next: u64,
    /// The number of the next event for the handlers.
    unhandled: u64,
    handlers: Vec<Handler>,
    timers: Vec<Rc<Timer>>,
}

#[derive(Default)]
pub(super) struct Runtime {
    state: RefCell<State>,
    /// An event came.
    heard: Notify,
    code: Cell<Option<u8>>,
    stopped: Notify,
}

impl Runtime {
    /// The script hears no events, for this reason.
    pub(super) fn refuse(&self, why: String) {
        self.state.borrow_mut().refused = Some(why);
    }

    /// Whether the top level of the script returned.
    pub(super) fn is_loaded(&self) -> bool {
        self.state.borrow().loaded
    }

    /// Give `rekindle` what this runtime does.
    pub(super) fn install(self: &Rc<Self>, lua: &Lua, rekindle: &Table) -> mlua::Result<()> {
        let runtime = Rc::clone(self);
        rekindle.set(
            "on",
            lua.create_function(move |_, (name, run): (String, Function)| runtime.on(name, run))?,
        )?;
        let runtime = Rc::clone(self);
        rekindle.set(
            "wait",
            lua.create_async_function(move |lua, args: (String, Value, Value)| {
                let runtime = Rc::clone(&runtime);
                async move {
                    let (name, second, third) = args;
                    let (filter, timeout) = asked(&lua, second, third)?;
                    runtime.wait(&lua, &name, &filter, timeout).await
                }
            })?,
        )?;
        for (name, repeats) in [("after", false), ("every", true)] {
            let runtime = Rc::clone(self);
            rekindle.set(
                name,
                lua.create_function(move |_, (seconds, run): (f64, Function)| {
                    runtime.timer(seconds, repeats, run)
                })?,
            )?;
        }
        let runtime = Rc::clone(self);
        rekindle.set(
            "stop",
            lua.create_async_function(move |_, code: Option<i64>| {
                let runtime = Rc::clone(&runtime);
                async move {
                    let code = u8::try_from(code.unwrap_or(0))
                        .map_err(|_| mlua::Error::runtime("an exit code is from 0 to 255"))?;
                    runtime.stop(code);
                    // Nothing after it runs, also not what catches errors.
                    std::future::pending::<mlua::Result<()>>().await
                }
            })?,
        )
    }

    fn stop(&self, code: u8) {
        self.code.set(Some(code));
        self.stopped.notify_one();
    }

    /// The code the script stopped with, once it does.
    pub(super) async fn stopped(&self) -> u8 {
        loop {
            if let Some(code) = self.code.get() {
                return code;
            }
            self.stopped.notified().await;
        }
    }

    fn check(&self, name: &str) -> mlua::Result<()> {
        if !api::events().iter().any(|known| known == name) {
            return Err(mlua::Error::runtime("there is no event of that name"));
        }
        match &self.state.borrow().refused {
            Some(why) => Err(mlua::Error::runtime(format!(
                "this script hears no events: {why}"
            ))),
            None => Ok(()),
        }
    }

    fn on(&self, name: String, run: Function) -> mlua::Result<()> {
        self.check(&name)?;
        let mut state = self.state.borrow_mut();
        if state.loaded {
            return Err(mlua::Error::runtime(
                "handlers are set while the script loads, not from a handler or a timer",
            ));
        }
        let from = state.next;
        state.handlers.push(Handler { name, from, run });
        Ok(())
    }

    fn timer(&self, seconds: f64, repeats: bool, run: Function) -> mlua::Result<TimerHandle> {
        let period = duration(seconds)?;
        if repeats && period.is_zero() {
            return Err(mlua::Error::runtime("every takes more than no seconds"));
        }
        let mut state = self.state.borrow_mut();
        state.timers.retain(|timer| timer.active.get());
        if state.timers.len() >= MAX_TIMERS {
            self.stop(1);
            return Err(mlua::Error::runtime(format!(
                "a script has at most {MAX_TIMERS} timers"
            )));
        }
        let timer = Rc::new(Timer {
            due: Cell::new(later(period)?),
            every: repeats.then_some(period),
            active: Cell::new(true),
            run,
        });
        state.timers.push(Rc::clone(&timer));
        Ok(TimerHandle(timer))
    }

    /// Take events in until none can come any more, and why.
    pub(super) async fn listen(
        &self,
        events: Option<mpsc::Receiver<StreamFrame>>,
    ) -> anyhow::Error {
        let Some(mut events) = events else {
            return std::future::pending().await;
        };
        loop {
            let heard = match watch::heard(events.recv().await) {
                Ok(Heard::Event(sequenced)) => self.hear(&sequenced.event),
                Ok(Heard::Nothing) => Ok(()),
                Ok(Heard::End) => Err(anyhow::anyhow!("the daemon is stopping")),
                Err(e) => Err(e),
            };
            if let Err(e) = heard {
                return e;
            }
        }
    }

    fn hear(&self, event: &SubscriptionEvent) -> anyhow::Result<()> {
        let (name, fields) = api::named(event)?;
        let mut state = self.state.borrow_mut();
        if state.events.len() == BACKLOG {
            let oldest = state.events.pop_front();
            let missed = oldest.is_some_and(|oldest| {
                oldest.seq >= state.unhandled
                    && state
                        .handlers
                        .iter()
                        .any(|handler| handler.name == oldest.name && handler.from <= oldest.seq)
            });
            anyhow::ensure!(
                !missed,
                "this script fell behind: an event was dropped before its handler ran"
            );
        }
        let seq = state.next;
        state.next += 1;
        state.events.push_back(Rc::new(Event {
            seq,
            name,
            fields,
            taken: Cell::new(false),
        }));
        self.heard.notify_one();
        Ok(())
    }

    /// Run `main`, then what it left to run, until nothing is.
    ///
    /// # Errors
    /// `main` failed. A handler or a timer that fails is reported, and the
    /// script goes on.
    pub(super) async fn run(&self, lua: &Lua, main: Function) -> mlua::Result<()> {
        main.call_async::<()>(()).await?;
        self.state.borrow_mut().loaded = true;
        loop {
            // One of each in turn, so that neither keeps the other waiting.
            let ticked = self.tick(lua).await?;
            if self.handle(lua).await? || ticked {
                continue;
            }
            let due = self.next_due();
            if due.is_none() && self.state.borrow().handlers.is_empty() {
                return Ok(());
            }
            self.heard_by(due).await;
        }
    }

    /// Wait for an event, at most until `deadline`. Whether one came.
    async fn heard_by(&self, deadline: Option<Instant>) -> bool {
        let heard = self.heard.notified();
        if let Some(deadline) = deadline {
            return tokio::time::timeout_at(deadline, heard).await.is_ok();
        }
        heard.await;
        true
    }

    fn next_due(&self) -> Option<Instant> {
        let state = self.state.borrow();
        let active = state.timers.iter().filter(|timer| timer.active.get());
        active.map(|timer| timer.due.get()).min()
    }

    /// Run the timer that is due the longest. Whether one was.
    async fn tick(&self, lua: &Lua) -> mlua::Result<bool> {
        let now = Instant::now();
        let due = {
            let mut state = self.state.borrow_mut();
            state.timers.retain(|timer| timer.active.get());
            let due = state.timers.iter().filter(|timer| timer.due.get() <= now);
            due.min_by_key(|timer| timer.due.get()).map(Rc::clone)
        };
        let Some(timer) = due else {
            return Ok(false);
        };
        match timer.every {
            // What it missed is dropped, but for one run.
            Some(period) => {
                let next = timer.due.get().checked_add(period);
                let next = next.filter(|next| *next > now);
                timer.due.set(next.map_or_else(|| later(period), Ok)?);
            }
            None => timer.active.set(false),
        }
        report(
            "a timer",
            timer.run.call_async(context(lua, "timer")?).await,
        );
        Ok(true)
    }

    /// Run the handlers of the next event. Whether there was one.
    async fn handle(&self, lua: &Lua) -> mlua::Result<bool> {
        let (event, runs) = {
            let mut state = self.state.borrow_mut();
            let next = state.unhandled;
            let Some(event) = state.events.iter().find(|event| event.seq >= next) else {
                return Ok(false);
            };
            let event = Rc::clone(event);
            state.unhandled = event.seq + 1;
            let handlers = state.handlers.iter();
            let runs = handlers
                .filter(|handler| handler.name == event.name && handler.from <= event.seq)
                .map(|handler| handler.run.clone())
                .collect::<Vec<_>>();
            (event, runs)
        };
        for run in runs {
            let args = (context(lua, "event")?, event.to_lua(lua)?);
            report("an event handler", run.call_async(args).await);
        }
        Ok(true)
    }

    /// The oldest event that `filter` is for and no wait returned yet, with
    /// its context; nil and "timeout" when none comes in time.
    async fn wait(
        &self,
        lua: &Lua,
        name: &str,
        filter: &Filter,
        timeout: Option<Duration>,
    ) -> mlua::Result<(Value, Value)> {
        self.check(name)?;
        let deadline = timeout.map(later).transpose()?;
        let mut unseen = 0;
        loop {
            let held: Vec<_> = {
                let state = self.state.borrow();
                let events = state.events.iter();
                events
                    .filter(|event| event.seq >= unseen && event.name == name && !event.taken.get())
                    .map(Rc::clone)
                    .collect()
            };
            for event in held {
                unseen = event.seq + 1;
                if filter.is_for(lua, &event).await? {
                    event.taken.set(true);
                    let context = context(lua, "event")?;
                    return Ok((event.to_lua(lua)?, Value::Table(context)));
                }
            }
            if !self.heard_by(deadline).await {
                return Ok((Value::Nil, "timeout".into_lua(lua)?));
            }
        }
    }

    /// How the person answered `review`: "done", "failed" or "declined";
    /// nil and "expired" when nobody did by its time. `now_ms` is the
    /// node's, as that time is.
    pub(super) async fn outcome(
        &self,
        lua: &Lua,
        review: &Table,
        now_ms: Option<u64>,
    ) -> mlua::Result<(Value, Option<&'static str>)> {
        let hold: String = review.get("intentId")?;
        // Lua holds every number as a float, exact for any time there is.
        let expires = Duration::try_from_secs_f64(review.get::<f64>("expiresAtMs")? / 1000.0)
            .map_err(mlua::Error::external)?;
        let now = now_ms.ok_or_else(|| mlua::Error::runtime("the daemon's time is not known"))?;
        let left = expires.saturating_sub(Duration::from_millis(now));
        let mut fields = serde_json::Map::new();
        fields.insert("holdId".into(), hold.into());
        let filter = Filter::Fields(fields);
        let settled = self.wait(lua, "intent_settled", &filter, Some(left));
        match settled.await? {
            (Value::Table(event), _) => Ok((event.get("outcome")?, None)),
            _ => Ok((Value::Nil, Some("expired"))),
        }
    }
}

impl Event {
    fn to_lua(&self, lua: &Lua) -> mlua::Result<Value> {
        json::from_json(lua, self.fields.clone())
    }
}

impl Filter {
    async fn is_for(&self, lua: &Lua, event: &Event) -> mlua::Result<bool> {
        match self {
            Self::Any => Ok(true),
            Self::Fields(fields) => Ok(fields
                .iter()
                .all(|(name, value)| event.fields.get(name) == Some(value))),
            Self::Chosen(run) => {
                let args = (event.to_lua(lua)?, context(lua, "event")?);
                Ok(matches!(
                    run.call_async::<Value>(args).await?,
                    Value::Boolean(true)
                ))
            }
        }
    }
}

/// What `wait` was given after the name: a filter, a timeout, or both.
fn asked(lua: &Lua, second: Value, third: Value) -> mlua::Result<(Filter, Option<Duration>)> {
    let (filter, timeout) = match second {
        Value::Nil => (Filter::Any, third),
        Value::Integer(_) | Value::Number(_) if third.is_nil() => (Filter::Any, second),
        Value::Function(run) => (Filter::Chosen(run), third),
        Value::Table(_) => match json::to_json(lua, second)? {
            serde_json::Value::Object(fields) => (Filter::Fields(fields), third),
            _ => return Err(mlua::Error::runtime("a filter names the fields it is for")),
        },
        _ => {
            return Err(mlua::Error::runtime(
                "wait takes a name, then a table or a function, then seconds",
            ));
        }
    };
    let timeout = lua.unpack::<Option<f64>>(timeout)?;
    Ok((filter, timeout.map(duration).transpose()?))
}

pub(super) fn duration(seconds: f64) -> mlua::Result<Duration> {
    Duration::try_from_secs_f64(seconds).map_err(mlua::Error::external)
}

fn later(by: Duration) -> mlua::Result<Instant> {
    Instant::now()
        .checked_add(by)
        .ok_or_else(|| mlua::Error::runtime("that is too far ahead"))
}

/// What a callback is told of why it runs.
fn context(lua: &Lua, origin: &str) -> mlua::Result<Table> {
    let context = lua.create_table()?;
    context.set("origin", origin)?;
    Ok(context)
}

/// Say that `what` failed, if it did: the script goes on.
fn report(what: &str, ran: mlua::Result<MultiValue>) {
    if let Err(e) = ran {
        say("ERROR", &format!("{what} failed: {e}"));
    }
}

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;
