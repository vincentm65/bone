# Testing bone

The gate CI runs, and what every change must pass:

```sh
cargo fmt --check
scripts/check-test-sleeps.sh
cargo clippy -q --workspace --all-targets --locked -- -D warnings
cargo test -q --workspace --locked
```

Run the tests with no controlling terminal (`setsid -w cargo test ... < /dev/null`),
as CI does. The pre-push hook uses `setsid` when it is installed (macOS has none).
Format with `cargo fmt` or `cargo fmt -p <crate>`, never `--all` (it reformats the
vendored gpui).

### Where the gate runs

- **Before every push**, locally: `scripts/hooks/pre-push` runs the gate.
  Turn it on once per clone with `git config core.hooksPath scripts/hooks`.
  It takes a minute or two; `git push --no-verify` skips it.
- **On pushes to `main` and on pull requests**, on Linux:
  `.github/workflows/test.yml`.
- **Before a release**: `npm-release.yml` and `gui-build.yml` call
  `test.yml` first, and build only when it passes.
- **Weekly, on macOS and Windows**: `.github/workflows/platforms.yml` runs
  `cargo test --workspace` on Mondays (or by hand, `workflow_dispatch`). The
  code behind `#[cfg(windows)]` and `#[cfg(target_os = "macos")]` is only
  compiled there.

### `unsafe` needs a `SAFETY:` comment

Rust code has no comments, with one exception: every `unsafe` block or
`unsafe impl` has a `// SAFETY:` comment just above it saying why it is
sound. Clippy's `undocumented_unsafe_blocks` lint is set in the workspace
`Cargo.toml` (`[workspace.lints.clippy]`), turned on in every crate with
`[lints] workspace = true`, and `-D warnings` makes a missing comment fail
the gate. A new crate adds those two lines to its `Cargo.toml`.

## Scenarios: `bone-testkit`

New tests of what a user sees are scenarios on `crates/bone-testkit`: a real
bone core, a scripted model, and a headless TUI or desktop app driven by keys,
clicks and named areas. A scenario reads like the steps a user takes:

```rust
use bone_testkit::{Bone, Reply, json};

#[tokio::test(flavor = "multi_thread")]
async fn a_tool_call_shows_its_output() {
    let bone = Bone::setup()
        .reply(Reply::call("shell", json!({"command": "echo hello"})))
        .reply(Reply::text("Done."))
        .start()
        .await;
    let mut tui = bone.tui().await;
    tui.send("run it");
    tui.wait_text("Done.").await;
    assert_eq!(bone.model.requests().len(), 2);
}
```

Scenarios live in `crates/bone/tests/` (TUI, dev-dependency `bone-testkit`)
and `crates/bone-gui/tests/` (desktop, feature `gui`). Use the multi-thread
tokio flavor. The TUI ones are grouped by feature:

| File | Covers |
|---|---|
| `chat.rs` | turns, streaming, approvals, ctrl+c, queueing, compaction, selection |
| `tools.rs` | tool views and summaries, sub-agent reports, jobs, the tray |
| `prompt.rs` | the prompt, slash menu, popups, help, health, spinner, `/model` |
| `panels.rs` | the sessions sidebar, panels and docks, layout |
| `lua_api.rs` | the TUI Lua API: keys, commands, options, events, chat items |
| `views.rs` | libraries, colorschemes, plugins, views, reload state |
| `settings.rs` | settings, the config page, catalog, setup |
| `reload.rs` | reloads, autoreload and reconnect (the last two run the binary in a pty) |

### Rules

- A test is one of two kinds. A **scenario**: what a user or a client sees
  (the screen, what the model was sent, files, the protocol on the wire),
  driven from outside through `bone-testkit` or the binary. Or a **table
  test** of one pure function: inputs and expected outputs in a list, for
  edge cases a scenario would need a setup each for (clipping, parsing,
  validation). Tests of internals that are neither are rewritten as one of
  these or deleted.
- Delete an old test only when the tests that replace it catch the same
  breakages: run `cargo mutants` on the files it covers before and after,
  and the number caught must not drop.
- Never sleep a fixed time. Wait for what the user would see: `wait_text`,
  `wait_gone`, `wait_until`, `wait_lua`, or `eventually` for anything else.
  They poll for up to `WAIT` (10 s) and panic with the screen on timeout.
  `scripts/check-test-sleeps.sh` fails CI when a test file gains a
  `sleep(`, `thread::sleep` or `bone.sleep`; `--update` rewrites
  `scripts/test-sleeps.allow` after you remove some.
- Target by name, not by coordinates: `click("prompt")`, `area("chat")`,
  `click_text("Allow")`. Use `click_at` only to test the coordinates themselves.
- Assert behavior: what the screen shows, what the model was sent
  (`bone.model.requests()`), files written, focus and context.
- Child processes inherit the runner's signal dispositions. A test about
  signals sets them itself in `pre_exec` (see `crates/bone/tests/headless.rs`).

## The feature map: named areas

`Tui::areas()` lists the areas of the screen by name, from the layout
(`bone.ui.geometry()`) and the visible panels (`bone.ui.panel.list()`).
`area(name)` gives one (`x`, `y`, `width`, `height`, `center()`), and
`click(name)` clicks its center; an unknown name panics with the names on
screen. `crates/bone/tests/areas.rs` checks this map for the standard UI.

| Name | What it is | Present |
|---|---|---|
| `chat` | the transcript | always |
| `input_gap` | the blank line above the prompt | always |
| `above_prompt` | the slash menu and completions over the prompt | while open (type `/`) |
| `prompt` | the input box; clicking it gives it focus | always |
| `statusline` | the bottom line (model, usage, state) | always |
| `panel:sessions` | the sessions sidebar, docked left, full height | after `ctrl+o` |
| `panel:term<n>` | a terminal panel (`bone.terminal`), docked bottom | while open |
| `panel:<id>` | any panel a library or `tui.lua` opens | while visible |

With the sidebar open, `chat.x == panel:sessions.width + 1`.

The desktop driver has no area map yet: it finds what is painted
(`find_text`, `click_text`) and reads `screen()` (painted text sorted by y,
then x) or `transcript()`.

## API

### `Bone`

| Call | Does |
|---|---|
| `Bone::start().await` | a core with a scripted model that has no replies |
| `Bone::setup()...start().await` | the same, configured first (below) |
| `bone.model` | the scripted model (`Model`) |
| `bone.tui().await`, `tui_sized(w, h)` | a headless TUI, 80x24 by default |
| `bone.tui_resuming(Some(id))` | a TUI that resumes a session |
| `bone.gui().await`, `gui_sized(w, h)` | a headless desktop app (`gui` feature) |
| `config_dir()`, `work_dir()`, `config_path(name)`, `work_path(name)` | the temp config dir and working dir |
| `read_config(name)`, `write_config(name, text)` | files in the config dir |

`Setup`: `.reply(Reply)`, `.replies(iter)`, `.core_lua(code)`,
`.tui_lua(code)`, `.config_file(name, text)`, `.work_file(name, text)`,
`.env(key, value)`, `.no_provider()` (leave out the scripted model's provider,
to test setup screens). Without `no_provider`, `core.lua` gets
`bone.config.providers.fake` pointing at the scripted model.

### `Model` and `Reply`

A Chat Completions server on 127.0.0.1 that streams one scripted reply per
request, in order. When the script runs out it answers 500 with
"bone-testkit: the model script has no replies left".

| Reply | Streams |
|---|---|
| `Reply::text(s)` | an answer |
| `Reply::call(name, json!({...}))` | a tool call; `.and_call(...)` adds parallel calls |
| `Reply::error(status, message)` | an HTTP error |
| `.thinking(s)` | reasoning before the answer |
| `.usage(prompt, completion)` | token usage |
| `.held_by(&gate)` | waits until `gate.open()`, to see a turn while it runs |

`model.push(reply)` adds a reply mid-test, `model.requests()` returns the
JSON bodies bone sent, and `model.left()` counts the replies not used yet.

### `Tui` and `Gui`

| Call | Does |
|---|---|
| `send(text)` | types and submits a message |
| `type_text(text)`, `paste(text)` | input without submitting |
| `press("ctrl+o escape y")` (TUI) | keys, space-separated |
| `key(Key, Modifiers)` (GUI) | one key |
| `screen()`, `transcript()` (GUI) | what is shown, as text |
| `wait_text`, `wait_gone`, `wait_until(what, pred)`, `wait_lua(expr)`, `settle()` | waits (async) |
| `lua(code)`, `eval(expr)` | run Lua in the UI; `eval` returns the value as a string |
| `context()` (TUI) | the key context: `main`, `popup`, a panel's |
| `areas()`, `area(name)`, `click(name)` (TUI) | the named areas above |
| `find_text`, `click_text`, `click_at` | by painted text, or by coordinates |
| `drag(from, to)`, `wheel(at, up)` (TUI) | the mouse, through the same path as terminal events |
| `cells()`, `colors(x, y)` (TUI) | `(fg, bg)` of every cell or one, as `#rrggbb` or a color name |
| `title()`, `clipboard()` (TUI) | the terminal title, and the text a selection copied |
| `reload()`, `shutdown()` (TUI) | what a changed `tui.lua` and quitting do |
| `eval_err(expr)` (TUI) | the Lua error of an expression that must fail |
| `wait_requests(&bone, n)` (TUI) | waits for `n` model requests, running the TUI meanwhile |
| `resize(w, h)`, `quit()` (TUI), `inner()` | the underlying headless app |

`eventually(what, check)` waits for any condition outside the screen, such
as a file appearing.

## Trying the first run by hand

`scripts/fresh.sh [tui|gui|both]` builds bone (debug) and opens it as a new
user sees it: an empty config and sessions folder in a throwaway directory, its
own core on its own socket, so it never touches `~/.bone` or a running bone.
Your home, PATH and API key variables stay, so CLIs you are logged in to and
keys you have show up as they would for that user. `CATALOG=~/projects/bone-catalog`
uses a local catalog, `BONE_BIN=path` runs another build, and `KEEP=1` keeps
the directory afterwards.

## Other tests

- `crates/bone-tui/src/tests.rs`: table tests of the file watcher (which
  side a file reloads, the snapshot, the debounce).
- `crates/bone-proto/tests/client.rs`: the client, including the reconnect
  handshake against a server scripted frame by frame.
- `crates/bone/tests/headless.rs`: the core process over stdio and sockets,
  signals, nohup.
- `crates/bone-fake-provider` (not in the workspace; private to the
  maintainer's checkout, not in the repository): a strict stand-in for
  the model APIs, see `docs/testing-providers.md` (also private).
