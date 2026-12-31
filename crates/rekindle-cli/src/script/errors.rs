//! `pcall` and `xpcall` that a wait can cross. Lua 5.1 has its own in C,
//! which nothing can yield through, and every call to the Host yields: a
//! script could not catch what one raises. These run what they protect as a
//! coroutine and pass on what it yields.

use mlua::{Function, IntoLuaMulti, Lua, MultiValue, Value};

const PROTECTED: &str = r#"
local create, resume = coroutine.create, coroutine.resume
local status, yield = coroutine.status, coroutine.yield

local function carry(thread, failed, ok, ...)
    if not ok then return false, failed(...) end
    if status(thread) == "dead" then return true, ... end
    return carry(thread, failed, resume(thread, yield(...)))
end

local function protected(failed, run, ...)
    -- Lua 5.1 makes coroutines of Lua functions alone.
    local thread = create(function(...) return run(...) end)
    return carry(thread, failed, resume(thread, ...))
end

local function as_it_is(...) return ... end

function pcall(run, ...) return protected(as_it_is, run, ...) end
function xpcall(run, handler, ...) return protected(handler, run, ...) end
"#;

/// Put them in the place of Lua's own.
pub(super) fn install(lua: &Lua) -> mlua::Result<()> {
    lua.load(PROTECTED).set_name("=pcall").exec()
}

/// Call `run` protected: what it returned, or what it raised, as the script
/// wrote it.
pub(super) async fn attempt(
    lua: &Lua,
    run: &Function,
    args: impl IntoLuaMulti,
) -> mlua::Result<Result<MultiValue, String>> {
    let pcall: Function = lua.globals().get("pcall")?;
    let mut call = args.into_lua_multi(lua)?;
    call.push_front(Value::Function(run.clone()));
    let mut answered = pcall.call_async::<MultiValue>(call).await?;
    if answered.pop_front() == Some(Value::Boolean(true)) {
        return Ok(Ok(answered));
    }
    Ok(Err(match &answered.pop_front().unwrap_or_default() {
        Value::Table(raised) => match raised.get::<Value>("message")? {
            Value::String(message) => message.to_string_lossy(),
            _ => "(error object is a table value)".to_owned(),
        },
        raised => raised.to_string()?,
    }))
}

#[cfg(test)]
#[path = "errors_tests.rs"]
mod tests;
