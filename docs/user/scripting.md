# Scripting Rekindle

Rekindle runs Lua 5.1 scripts, and offers the same actions as JSON for
programs in any other language. Both go through the background service,
so the identity has to be unlocked.

A script never has your own rights. It acts as an **automation**, with a
key of its own and only the scopes you gave it.

## Give a script its rights

1. Make the automation's key. This prints its public half:

   ```bash
   rekindle agent key greeter
   ```

2. Register that key with the scopes the script needs. Rekindle asks for
   your passphrase, since this gives rights away:

   ```bash
   rekindle agent register greeter --public-key <key> \
     --capability events:read,friends:read,im:write
   ```

3. Take the rights back at any time. A script that is running ends, and
   what it had asked for and you had not answered is dropped:

   ```bash
   rekindle agent revoke greeter
   ```

| Scope | Allows |
| ----- | ------ |
| `identity:read` | Your public profile |
| `network:read` | Network state |
| `events:read` | Everything that happens, message text included |
| `friends:read`, `friends:write` | The friend list; changes to it |
| `communities:read`, `communities:write` | Communities and their channels, roles and invites |
| `moderation:write` | Admit, refuse, kick, ban, time out, assign roles |
| `channels:history`, `chat:write` | Channel messages; sending them |
| `im:history`, `im:write` | Direct messages; sending them |
| `presence:write` | Your status |
| `voice:write` | Voice channels and calls |

What concerns your keys, your identity or the service itself is never an
automation's to do.

## Run a script

```bash
rekindle --agent greeter do greet.lua -- first second
```

What follows `--` is in `rekindle.args`. The command exits with the code
the script stops with, 0 when it runs to its end, and 1 when it fails.

```lua
-- greet.lua: answer everyone who accepts a friend request.
rekindle.on("friend.accepted", function(ctx, ev)
  local sent, why = rekindle.dm.send({ peer_key = ev.peerKey, body = "Hello!" })
  if why then rekindle.log("warn", why) end
end)
```

## Actions

Every action is a function: `rekindle.dm.send`, `rekindle.friend.list`.
It takes a table of fields and returns the answer, or `nil` and why not.
`rekindle.call("dm.send", { … })` is the same by name.

```bash
rekindle api list
rekindle api describe dm.send
```

### What you have to confirm

Some actions need your word, such as a kick or a change to your friends.
When a script asks for one, it waits in the clients you use, with the name
of the automation that asked. Only you can answer it. The script gets
`nil`, why, and the review, and can wait for your answer:

```lua
local done, why, review = rekindle.friend.remove({ public_key = key })
if review then
  local outcome = rekindle.outcome(review)
  -- "done", "failed" or "declined"; nil and "expired" if nobody answered.
end
```

Waiting for the answer needs `events:read`.

### Actions of your own

```lua
rekindle.action({
  name = "greet",
  title = "Greet a friend",
  args = { peer = "string", loud = "boolean?" },
  run = function(ctx, args)
    return rekindle.dm.send({ peer_key = args.peer, body = args.loud and "HELLO" or "hello" })
  end,
})

local result, why = rekindle.invoke("greet", { peer = key })
```

`name`, `title` and `run` are required, and actions are defined while the
script loads. An argument is a `string`, `number`, `integer`, `boolean`,
`object`, `array` or `any`, with a `?` when it can be left out.
`rekindle.invoke` returns the result, or `nil` and why not. An error raised
as a table is told by its `message`. A name the script does not define is
the service's, as with `rekindle.call`. Actions can invoke each other up to
16 deep.

## Events

| Function | Does |
| -------- | ---- |
| `rekindle.on(event, fn)` | Calls `fn(ctx, ev)` each time. Set while the script loads. |
| `rekindle.wait(event[, filter][, seconds])` | Returns `ev` and `ctx`, or `nil` and `"timeout"`. |
| `rekindle.outcome(review)` | Waits for your answer to a review. |

An event is named for what it is about and what happened, such as
`friend.accepted`. `filter` is a table of fields with the values they must
have, or a function called as `fn(ev, ctx)` that returns `true`. `wait`
returns each event once and starts with those that came before it was
called, so nothing between an action and the wait for it is missed.

A script does one thing at a time. While it waits, sleeps or runs a
program, its handlers and timers wait too. One that falls more than 4096
events behind its handlers ends with an error, and so does one whose
identity is locked or whose rights are revoked.

## Timers

| Function | Does |
| -------- | ---- |
| `rekindle.after(seconds, fn)` | Calls `fn(ctx)` once. |
| `rekindle.every(seconds, fn)` | Calls it again and again. Runs that were missed are made up for by one. |
| `rekindle.sleep(seconds)` | Waits. |
| `rekindle.stop([code])` | Ends the script at once. |

`after` and `every` return a timer with `timer:cancel()` and
`timer:active()`. An error in a timer or a handler is printed, and the
script goes on. It ends by itself when no handler and no timer is left.

## Programs

```lua
local r, err = rekindle.exec({ "git", "status", "--short" }, { cwd = dir, timeout = 10 })
if r and r.ok then print(r.stdout) end
```

The arguments are a list, and no shell reads them. `err` is set only when
the program did not start; one that fails is a result with its `code`.

| Option | Meaning |
| ------ | ------- |
| `cwd` | The folder it runs in |
| `env` | Variables to set; `false` removes one |
| `clear_env` | `true` starts without any variables |
| `stdin` | Text it reads |
| `timeout` | Seconds until it is asked to end, and ended two seconds later |
| `stdout`, `stderr` | `false` drops that output |

The result has `code`, `signal`, `stdout`, `stderr`, `timed_out`,
`truncated` and `ok`. At most 16 MiB of each output is kept. A program that
is stopped, by its timeout or because the script ends, takes along what it
started. What a program leaves in the background when it ends by itself goes
on. `os.execute` and `io.popen` are off.

`rekindle.exec.start` takes the same arguments and does not wait. It
returns a handle, or `nil` and why the program did not start:

| Handle | Does |
| ------ | ---- |
| `h:wait([seconds])` | Returns the result, or `nil` and `"timeout"` |
| `h:write(text)` | Writes to it, when it was started with `stdin = true` |
| `h:close_stdin()` | Ends its input |
| `h:kill([signal])` | Sends a signal, `"SIGTERM"` if none is named |
| `h:running()`, `h.pid` | Whether it still runs, and its process id |

It ends with the script, unless it was started with `detach = true`.

## Text

| Function | Does |
| -------- | ---- |
| `rekindle.log([level, ]…)` | Prints a line apart from the script's own output. Levels: `debug`, `info`, `warn`, `error`. |
| `rekindle.json.encode(value[, { indent = true }])` | Turns a value into JSON text. |
| `rekindle.json.decode(text)` | Turns JSON text into a value. |
| `rekindle.json.array([list])` | Marks a table as a list. An empty table is an object otherwise. |

## From another language

One call, with its input in a file or on standard input:

```bash
echo '{"peer_key":"…","body":"Hello!"}' \
  | rekindle --agent greeter api call dm.send --input -
```

Many calls over one connection, a line of JSON each, with events between
the answers:

```bash
rekindle --agent greeter api session --events
```

Every line sent is `{"id": 1, "method": "dm.send", "input": { … }}`, and
its answer carries the same `id`. The interface has a version. Within
version 1, actions and fields are added and none goes away.
