use std::rc::Rc;

use mlua::Lua;

use super::super::{errors, play, Runtime};

/// Play `source`, whose Host has the one action `dm.send`; its code.
async fn invoking(source: &str) -> anyhow::Result<u8> {
    let (lua, runtime) = (Lua::new(), Rc::new(Runtime::default()));
    errors::install(&lua)?;
    let rekindle = lua.create_table()?;
    runtime.install(&lua, &rekindle)?;
    let host = lua
        .load(
            r#"
            function(name, args)
                if name ~= "dm.send" then error("there is no action of that name", 0) end
                if args.body == "" then return nil, "it is empty" end
                return "sent " .. args.body
            end
            "#,
        )
        .eval()?;
    super::install(&lua, &rekindle, &runtime, host)?;
    lua.globals().set("rekindle", rekindle)?;
    play(&lua, &runtime, source.as_bytes(), "test.lua", None).await
}

#[tokio::test(start_paused = true)]
async fn an_action_returns_its_result_or_why_not() {
    let code = invoking(
        r#"
        rekindle.action({ name = "greet", title = "Greet", args = { who = "string", loud = "boolean?" },
            run = function(ctx, args)
                assert(ctx.origin == "action")
                return "hello " .. args.who .. (args.loud and "!" or "")
            end })
        rekindle.action({ name = "plan", title = "Plan", run = function()
            error({ code = "no_plan", message = "no plan named demo" }) end })
        rekindle.action({ name = "odd", title = "Odd", run = function() error({}) end })
        local said, why = rekindle.invoke("greet", { who = "Ann", loud = true })
        assert(said == "hello Ann!" and why == nil)
        for _, wrong in ipairs({ {}, { who = 1 }, { who = "Ann", loud = "x" }, { who = "Ann", x = 1 } }) do
            said, why = rekindle.invoke("greet", wrong)
            assert(said == nil and type(why) == "string")
        end
        said, why = rekindle.invoke("plan")
        assert(said == nil and why == "no plan named demo", why)
        said, why = rekindle.invoke("odd")
        assert(why == "(error object is a table value)", why)
        "#,
    );
    assert_eq!(code.await.expect("it ended"), 0);
}

#[tokio::test(start_paused = true)]
async fn what_a_script_does_not_define_is_the_hosts() {
    let code = invoking(
        r#"
        assert(rekindle.invoke("dm.send", { body = "hi" }) == "sent hi")
        local sent, why = rekindle.invoke("dm.send", { body = "" })
        assert(sent == nil and why == "it is empty")
        sent, why = rekindle.invoke("nothing")
        assert(sent == nil and why:find("no action of that name"), why)
        "#,
    );
    assert_eq!(code.await.expect("it ended"), 0);
}

#[tokio::test(start_paused = true)]
async fn actions_nest_to_a_bound_and_come_back_from_it() {
    let code = invoking(
        r#"
        local deepest = 0
        rekindle.action({ name = "down", title = "Down", args = { n = "integer" },
            run = function(_, args)
                deepest = args.n
                local _, why = rekindle.invoke("down", { n = args.n + 1 })
                return why
            end })
        rekindle.invoke("down", { n = 1 })
        assert(deepest == 16, deepest)
        deepest = 0
        rekindle.invoke("down", { n = 1 })
        assert(deepest == 16, "each level was given back")
        "#,
    );
    assert_eq!(code.await.expect("it ended"), 0);
}

#[tokio::test(start_paused = true)]
async fn a_wrong_definition_is_refused_where_it_is_written() {
    let code = invoking(
        r#"
        local run = function() end
        for _, wrong in ipairs({
            { title = "T", run = run }, { name = "a", run = run }, { name = "a", title = "T" },
            { name = "Upper", title = "T", run = run }, { name = "", title = "T", run = run },
            { name = "a", title = "T", run = run, args = { x = "text" } },
            { name = "a", title = "T", run = run, args = { x = { type = "string" } } },
        }) do
            assert(not pcall(rekindle.action, wrong))
        end
        rekindle.action({ name = "a", title = "T", run = run })
        assert(not pcall(rekindle.action, { name = "a", title = "T", run = run }), "twice")
        rekindle.after(0, function()
            assert(not pcall(rekindle.action, { name = "late", title = "T", run = run }))
            rekindle.stop(3)
        end)
        "#,
    );
    assert_eq!(code.await.expect("it stopped"), 3);
}
