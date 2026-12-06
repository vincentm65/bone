# Core timers (`bone.timer`) and scheduled chats

Status: **built, not committed** (2026-12-05). It needs a release build to reach the running bone. The open questions are answered under "Decisions" at the end.

## Goal

Let core Lua run code on a schedule, so a plugin can own scheduled work: a pinned, named chat that wakes up on its own schedule with its own personality ("agentic bot"), reminders, watchers, housekeeping.

Constraints:

- **Runs only while bone is open.** No systemd service, no cron, nothing that launches bone.
- Fires **once** no matter how many TUI/GUI windows are open.
- Survives `core/reload` without firing twice.
- Keep the core small: one timer primitive in the core, and the scheduling policy in a plugin.

## Why the core can't do this today

- Core Lua runs on one dedicated thread (`scripting.rs` `lua_thread`, ~line 869). It owns a tokio runtime (`worker_threads(2)`, "bone-lua-io") and loops over `enum Job` (~line 63).
- **Only Rust starts jobs:** hooks, tools, `system_prompt`, providers, RPC (`Scripting::call`), health and shutdown. Lua cannot start anything on its own.
- `bone.sleep` only works inside a job that is already running. It yields `{wait={sleep=ms}}`, `step()` awaits it on `st.rt`, then sends `Job::Resume`. Outside a job it blocks (`std::thread::sleep`, ~line 1325).
- So the only scheduling available now is app-side `bone.defer` in UI Lua. Each window runs its own copy (idle_compact, and the old bots plugin, which needed extra logic so it wouldn't fire twice).

## What we already get for free

- **Lifetime is right.** The TUI and GUI start the core with `--listen --exit-idle`. `main.rs` `wait_idle` (~line 330) exits 300 ms after the last client disconnects, or after 10 s with no first client. Core timers therefore run only while bone is open, and since every window shares one core, they fire once.
- **The way to fire already exists.** `Scripting::fire` (~line 354) runs a Lua entry as a fire-and-forget job and drops its reply receiver. A timer can fire the same way.
- **The runtime and the sender exist before `setup`.** `lua_thread` builds `rt` and has `jobs_tx` before it calls `setup(...)` (~line 1220), so `setup` can install functions that spawn on `rt` and send jobs.

## Design

### Rust: `crates/bone-core/src/scripting.rs` (~70 lines)

- Add shared state: `timers: Arc<Mutex<HashMap<u64, tokio::task::AbortHandle>>>`, held by both `Scripting` and the Lua thread.
- Pass `rt.handle()`, `jobs_tx` and `timers` into `setup`, and install two functions there:
  - `bone._timer_start(id, due_ms, every_ms?)` spawns a task on `rt` and stores its AbortHandle.
  - `bone._timer_stop(id)` aborts the task and removes it from the map.
- **The timer task:**
  - It sleeps toward `due`, in slices of 60 s or less, and checks wall-clock `SystemTime` after each slice. tokio's sleep runs on the monotonic clock, which does not advance while the laptop is suspended, so one long sleep would fire late after a resume.
  - When due, it sends `Job::Run { function: "_timer_entry", args: [id], session_id: None, done: Done::Json(dropped reply) }`.
  - With `every_ms`, it sets `due += every_ms`. If it fell behind (after a suspend), it skips to `now + every_ms` instead of firing a burst. Without `every_ms`, it removes itself.
- **Stopping all timers at shutdown or reload is done in Rust, not in Lua.**
  - The first step of `Scripting::shutdown` and `Drop for Scripting` aborts every handle in `timers`.
  - This has to be in Rust: `shutdown` returns early when no `_shutdown` hook is registered, and a retired `Scripting` can stay alive while turns still hold it (`runtime.rs` `reload`, ~line 880, `retired` list). A Lua-only `on_shutdown` would let the old and new configs both fire.
- When the Lua thread ends, `st.rt` drops, which also aborts the tasks. That is a second safety net, e.g. when a reload fails partway.
- **Timers wait until their config is in use.** core.lua runs before its core exists, and on a reload before the old config has shut down and before the new one is accepted (`resolve`, a plugin that failed to turn on). A timer due in that window (a bot's overdue wake-up, `after(0)`) would otherwise run with no core ("the core is not running"), next to the old config, or for a config that is then refused, starting a real turn on the live core. So `Timers` holds a `live` watch channel: a due timer waits for it, and `Scripting::start_timers` opens it in `Core::build` (after `Host::set`) and in `reload` right after the switch. A refused load is dropped before that, and `close` aborts its waiting timers.
- **An existing leak this has to fix:** if a load fails after core.lua ran (`resolve` rejects the config, or `extract` fails), no `Scripting` is built. Nothing sends `Job::Stop`, and the Lua thread holds its own `jobs_tx`, so the thread never ends. Today that only wastes a thread. With timers it would keep firing. The fix: build `Scripting` before `resolve`, so dropping it on an error stops the thread, and return from `lua_thread` when `extract` fails.

### Lua: `runtime/core/api.lua` (~60 lines)

```lua
local h = bone.timer.every(ms, fn)   -- repeat; skips a run if the last one is still running
local h = bone.timer.after(ms, fn)   -- once; after(0, fn) acts as "spawn in the background"
local h = bone.timer.at(when, fn)    -- "HH:MM" (next local occurrence, daily) or epoch seconds (once)
h:stop()
```

- `bone._timers[id] = { fn, every, running }`.
- `bone._timer_entry(id)` is the job body. It returns at once if the timer is gone or `running`. Otherwise it sets `running`, calls `pcall(fn)`, clears `running` and prints errors to core.log. For a one-shot timer it then removes the entry.
- `fn` runs as a normal job, so it can `bone.sleep`, `bone.system`, `bone.http`, `bone.queue.add`, `bone.session.create/run`, and so on.
- Lowest allowed interval for `every`: 100 ms (assert). `after` takes any delay of 0 or more.
- Timers live only in memory: every reload starts from nothing, and plugins re-arm at load. Schedules that must persist belong to the plugin, kept in `bone.state` (see Phase 2).
- The job has `session_id: None`, so a per-session `Job::Cancel` doesn't touch it. A timer stops only through `h:stop()`, shutdown/reload, or the core exiting.

### `bone.session.set(id, { title?, pinned?, archived? })` (~20 lines)

Core Lua can't title or pin a chat today: only clients call `session/set`, and chat-titler notes "The core cannot set a title itself". A scheduled chat needs to do this from the core.

- Move the body of `lib.rs` `session_set` (~line 1113: `s.set(title, pinned, archived)`, then `emit::<SessionChanged>`) onto `Inner`, as was done for `session_cd`. The RPC handler then calls it.
- In `runtime.rs` `session_op` (~line 573), add a `"set"` op that calls `inner.session_set(...)` the way `"cd"` calls `inner.session_cd`.
- In `api.lua`: `function bone.session.set(id, opts) return session_op("set", id, opts) end`, plus a line in the doc comment (~line 179).

### Docs

- `docs/lua.md`: a new section "Timers" under Core (after "Waiting without blocking", ~line 384). It should cover the API, "only while bone is open", no overlap, reset on reload, and that plugins keep their own schedules in `bone.state`.
- `docs/lua.md` "Session transcripts": add `bone.session.set`.

### Tests: `crates/bone-core/src/scripting/tests.rs`

- `after` fires once, and `every` fires repeatedly.
- `h:stop()` stops it, including from inside its own `fn`.
- No overlap: an `every` whose `fn` sleeps longer than its interval doesn't run twice at once.
- `fn` can wait (`bone.sleep`, a `bone.session.*` call) and errors are caught: the timer keeps going and the core keeps running.
- **A reload doesn't fire twice.** Arm a timer, reload, and check that only the new config's timer fires, even while a turn holds the old `Scripting`.
- `bone.session.set` sets the title and pin and emits `session/changed`.

Estimate: ~70 lines of Rust, ~60 of Lua, ~20 for session.set, plus docs and ~150 lines of tests.

## What would use it

Existing code:

| Where | Today | With a core timer |
|---|---|---|
| claude-code plugin (`core.lua` ~119, `IDLE_LIMIT = 6*3600`) | Prunes idle sessions and `/tmp/bone3-claude-code.*` only at load or reload, so they pile up | An hourly `every` prunes them |
| idle_compact (`ui.lua`, `CHECK_MS = 60*1000`) | Each window runs its own 60 s check, with separate TUI and GUI state | One core check. Still to confirm: can core Lua start a model compaction? |
| grok provider | Renews its token within 5 min of expiry, right before a request (~0.5 s added) | Renews in the background |
| `~/.bone/core.lua` `local` sub-agent check | Runs Python plus `/health` on every start | Cached and refreshed by a 30 s timer |
| Old bots plugin (removed) | UI-side 20 s poll, plus logic so windows didn't fire twice | Neither is needed |

New things it allows:

- **Scheduled named chats / bots** (Phase 2).
- **Reminders:** a `schedule` tool such as "remind me at 15:00", which queues a message into the chat.
- **Watchers:** poll a URL, CI, git or an inbox, and wake a chat only when something changed.
- **`/goal` pacing:** limit how long a goal runs or how often it continues.
- **Daily housekeeping:** old temp dirs, state files, log rotation.

Plugins that don't need it: the subagent `reserve()` poll (`bone.sleep(250)` inside a job is fine), and the mcp UI polling `mcp/list` (that is UI state).

## Phase 2: scheduled chats plugin (after the core part lands)

This is a sketch for a new plugin that replaces the removed bots plugin. The old code is in `~/.bone/plugins-backup/bots-removed-20261205` for reference.

- **State** (`bone.state`) is a list of bots: `{ id, session_id, title, prompt, persona?, schedule, last_run, enabled }`.
- **Schedule:** `every = "30m"`, `at = "08:00"` (daily), or weekday plus time.
- **At load:** read the state and arm a `bone.timer` for each bot. Catch-up policy: if a run was missed while bone was closed, run it once on open, or skip it (open question 2).
- **On fire:** `bone.queue.add(session_id, prompt, "next", nil, "schedule")`. It shows as a one-line `◆` row and starts a turn if the chat is idle. Then update `last_run`.
- **Persona:** a `system` hook adds `persona` for that session only. This was already shown to work.
- **Creating a bot:** `bone.session.create { title }`, then `bone.session.set(id, { pinned = true })`.
- **Managing bots:** a `bot` tool (create/list/edit/pause/delete), so you can just ask in chat. A `/bots` command could come later.
- No UI-side ticking, no RPC tick, no service.

## Not chosen

- **A generic `bone.spawn(fn)` for detached jobs.** It would need its own way to be cancelled, because `Job::Cancel` works per session. `bone.timer.after(0, fn)` covers the same need, with stopping handled through the timer map.
- **A background service or cron that launches bone.** You ruled this out.
- **Ticking from the UI (`bone.defer`).** Each window ticks separately and firing twice has to be prevented by hand. It also does nothing when only a headless client is connected.

## Decisions (were open questions)

1. **`at("HH:MM")` repeats daily**, and `at("HH:MM:SS")` works too. A number (epoch seconds, as `os.time()` gives) fires once. The daily timer computes the next local occurrence again after each run, so it doesn't drift across a daylight-saving change. **No cron in the core:** the plugin turns its schedules into `after`/`at` calls.
2. **Missed runs catch up once.** When bone opens, a bot whose run is overdue runs once, however many runs it missed. Each bot can set `catch_up = false` to skip them. A daily briefing or digest is most useful late rather than never, and running only once keeps a bot that missed a whole week from flooding the chat.
3. **A busy chat queues the run, but only one.** The prompt is queued as `"next"`, so it runs right after the current turn. If a scheduled message from that bot is still waiting in the queue, the new run is skipped. That way a slow chat can't build up a backlog.
4. **The minimum is 100 ms, not 1 s.** Runs of one timer never overlap, and each fire is a single job on the Lua thread, so a short interval can't flood the core. A lower minimum also keeps the tests fast. The docs recommend seconds or more.
5. **Timers are core only.** UI Lua keeps `bone.defer`: UI timing belongs to each window, while scheduled work must run once per core.

## Checklist

- [x] Rust: timer map, `_timer_start`/`_timer_stop` in `setup`, wall-clock slicing, abort in `shutdown` and `Drop`, timers wait until their config is in use
- [x] Lua: `bone.timer.every/after/at`, `_timer_entry`, no overlap, errors to core.log
- [x] `bone.session.set` (Inner `session_set`, `session_op` `"set"`, api.lua)
- [x] Tests (see above), including reload with a retired `Scripting` and a timer armed at load
- [x] `docs/lua.md` sections
- [x] Move claude-code pruning to an hourly timer (catalog, claude-code 1.3.6)
- [x] Phase 2: scheduled chats plugin (`~/.bone/plugins/bots` 2.0.0), tested end to end on a debug build
- [ ] Commit bone3 and the catalog, `cargo build --release`, restart bone
