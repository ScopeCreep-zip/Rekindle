use std::rc::Rc;

use mlua::Lua;

use super::Programs;

/// Run `source` with `exec`, and what it starts beside it.
async fn play(source: &str) -> Rc<Programs> {
    let (lua, programs) = (Lua::new(), Rc::new(Programs::default()));
    let exec = super::install(&lua, &programs).expect("exec");
    lua.globals().set("exec", exec).expect("a global");
    tokio::select! {
        played = lua.load(source).exec_async() => played.expect("the script"),
        never = programs.run() => match never {},
    }
    programs
}

#[tokio::test]
async fn a_started_program_is_written_to_waited_for_and_stopped() {
    play(
        r#"
        local h = assert(exec.start({ "cat" }, { stdin = true }))
        assert(h:running() and h.pid > 0)
        local none, why = h:wait(0.05)
        assert(none == nil and why == "timeout")
        assert(h:write("one ") and h:write("two"))
        h:close_stdin()
        local r = assert(h:wait())
        assert(r.ok and r.stdout == "one two" and not h:running())
        assert(h:wait().stdout == "one two", "it is told again")
        assert(not h:write("three"))

        h = assert(exec.start({ "sleep", "60" }))
        assert(not pcall(h.kill, h, "SIGNOTHING"))
        assert(h:kill("SIGINT"))
        r = assert(h:wait(5))
        assert(r.signal == "SIGINT" and r.code == -1 and not r.timed_out)

        none, why = exec.start({ "no-such-program-anywhere" })
        assert(none == nil and type(why) == "string")
        assert(not pcall(exec, { "cat" }, { stdin = true }))
        "#,
    )
    .await;
}

/// Whether the process `file` names is there and not only waited for.
fn runs(file: &std::path::Path) -> bool {
    let pid = std::fs::read_to_string(file).expect("a process id");
    std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", pid.trim()])
        .output()
        .is_ok_and(|said| matches!(said.stdout.first(), Some(state) if *state != b'Z'))
}

#[tokio::test]
async fn what_a_script_leaves_running_ends_with_it() {
    let dir = tempfile::tempdir().expect("a folder");
    let file = dir.path().join("pid");
    let programs = play(&format!(
        r#"
        -- The program it started, not the one the script did.
        assert(exec.start({{ "sh", "-c", "sleep 60 & echo $! > {0}.new; mv {0}.new {0}; wait" }}))
        while not io.open("{0}") do exec({{ "sleep", "0.02" }}) end
        "#,
        file.display()
    ))
    .await;
    assert!(runs(&file), "while the script does");
    drop(programs);
    for _ in 0..100 {
        if !runs(&file) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("it outlived the script");
}

#[tokio::test]
async fn what_a_program_leaves_behind_and_one_that_is_detached_go_on() {
    let dir = tempfile::tempdir().expect("a folder");
    let (left, detached) = (dir.path().join("left"), dir.path().join("detached"));
    let programs = play(&format!(
        r#"
        -- It ends by itself, and what it started holds none of its output.
        local r = assert(exec({{ "sh", "-c", "sleep 60 >/dev/null 2>&1 & echo $! > {0}" }}))
        assert(r.ok)
        local h = assert(exec.start({{ "sleep", "60" }}, {{ detach = true }}))
        assert(exec({{ "sh", "-c", "echo $1 > {1}", "sh", tostring(h.pid) }}).ok)
        "#,
        left.display(),
        detached.display()
    ))
    .await;
    drop(programs);
    // As long as one that is stopped is given to be gone.
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let went_on = [&left, &detached].map(|file| runs(file));
    for file in [&left, &detached] {
        let pid = std::fs::read_to_string(file).expect("a process id");
        // One that is gone already is what the assertion is for.
        let _ = std::process::Command::new("kill").arg(pid.trim()).status();
    }
    assert_eq!(went_on, [true, true]);
}

#[tokio::test]
async fn arguments_reach_the_program_as_they_are() {
    play(
        r#"
        local r = assert(exec({ "printf", "%s|", "a b", "$(id)", "*" }))
        assert(r.ok and r.code == 0 and r.signal == nil)
        assert(r.stdout == "a b|$(id)|*|" and r.stderr == "")
        "#,
    )
    .await;
}

#[tokio::test]
async fn a_failure_is_a_result_and_a_program_that_is_not_there_is_an_error() {
    play(
        r#"
        local r = assert(exec({ "sh", "-c", "echo no >&2; exit 3" }))
        assert(not r.ok and r.code == 3 and r.stderr == "no\n")
        local none, err = exec({ "no-such-program-anywhere" })
        assert(none == nil and type(err) == "string")
        assert(not pcall(exec, {}))
        "#,
    )
    .await;
}

#[tokio::test]
async fn it_gets_the_input_the_folder_and_the_variables_it_is_given() {
    play(
        r#"
        local r = assert(exec({ "cat" }, { stdin = "typed" }))
        assert(r.stdout == "typed")
        r = assert(exec({ "pwd" }, { cwd = "/" }))
        assert(r.stdout == "/\n")
        r = assert(exec({ "sh", "-c", "echo $ONE-$HOME" }, { env = { ONE = "1", HOME = false } }))
        assert(r.stdout == "1-\n", r.stdout)
        r = assert(exec({ "env" }, { env = { OSC7577_TOKEN = "made-up" } }))
        assert(not r.stdout:find("OSC7577_TOKEN"))
        "#,
    )
    .await;
}

#[tokio::test]
async fn a_timeout_ends_the_program_and_what_it_started() {
    let started = std::time::Instant::now();
    play(
        r#"
        -- The one it started holds the output open and does not end when asked.
        local child = "trap '' TERM; echo up; while :; do sleep 0.05; done"
        local r = assert(exec({ "sh", "-c", "(" .. child .. ") & wait" }, { timeout = 0.3 }))
        assert(r.timed_out and not r.ok and r.code == -1 and r.signal == "SIGTERM", r.signal)
        assert(r.stdout == "up\n")
        "#,
    )
    .await;
    assert!(started.elapsed() < super::GRACE + super::TRAILING);
}

#[tokio::test]
async fn output_past_the_bound_is_dropped_and_said_to_be() {
    play(
        r#"
        local r = assert(exec({ "head", "-c", "17000000", "/dev/zero" }))
        assert(r.ok and r.truncated and #r.stdout == 16 * 1024 * 1024)
        "#,
    )
    .await;
}
