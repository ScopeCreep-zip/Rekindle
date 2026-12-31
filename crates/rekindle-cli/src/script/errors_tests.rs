use std::time::Duration;

use mlua::Lua;

async fn play(source: &str) {
    let lua = Lua::new();
    super::install(&lua).expect("installed");
    let sleep = lua
        .create_async_function(|_, fails: bool| async move {
            tokio::time::sleep(Duration::from_millis(5)).await;
            if fails {
                return Err(mlua::Error::runtime("refused"));
            }
            Ok("slept")
        })
        .expect("a function");
    lua.globals().set("sleep", sleep).expect("a global");
    lua.load(source).exec_async().await.expect("the script");
}

/// Lua 5.1's own says "attempt to yield across metamethod/C-call boundary".
#[tokio::test(start_paused = true)]
async fn what_waits_is_caught() {
    play(
        r#"
        local ok, said = pcall(sleep, false)
        assert(ok and said == "slept", tostring(said))
        local ok, err = pcall(sleep, true)
        assert(not ok and tostring(err):find("refused"))
        ok, err = pcall(function()
            local inner = pcall(sleep, true)
            assert(not inner)
            sleep(false)
            error({ code = 7 })
        end)
        assert(not ok and err.code == 7, "what was raised comes back itself")
        "#,
    )
    .await;
}

#[tokio::test]
async fn they_are_as_luas_own_in_everything_else() {
    play(
        r##"
        local ok, a, b, c = pcall(function(...) return ... end, 1, nil, 3)
        assert(ok and a == 1 and b == nil and c == 3)
        assert(select("#", pcall(function() return nil, nil end)) == 3)
        assert(not pcall(nil) and not pcall(error))
        ok, a = xpcall(function() error("no", 0) end, function(e) return e .. "!" end)
        assert(not ok and a == "no!")
        assert(xpcall(function(x) return x end, print, 4))
        -- A script's own coroutines yield through one too.
        local steps = coroutine.wrap(function()
            pcall(function() coroutine.yield("one") end)
            coroutine.yield("two")
        end)
        assert(steps() == "one" and steps() == "two")
        "##,
    )
    .await;
}
