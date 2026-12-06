# Garden

The codebase is weeded in small, repeated passes: each one deletes what nothing
needs and merges what grew twice, without changing what a user, a plugin or a
library sees. Ask bone for "a garden pass" and it follows this file. Its
subagents read it as their brief.

## Weeds

| Kind | Looks like | Pulled by |
|---|---|---|
| dead | Rust `pub` items and Lua exports, modules or locals nothing uses; `#[allow(dead_code)]`; branches that can't run; options nothing reads; test helpers no test calls | deleting it |
| double | the same logic twice or more: helpers, parsers, truncators, Lua utilities, TUI and GUI copies | keeping one, in the lowest crate or module both reach |
| stale | docs, help text, plans and tests that describe code that is gone or changed | fixing or deleting the text |
| rule | drift from the house rules: Rust comments other than `// SAFETY:`, fixed sleeps in tests | following the rule |
| leftover | debug output, markers, unused dependencies, assets and fixtures, junk at the repo root | deleting it |
| overgrown | wrappers used once, parameters always given the same value, a trait or option with one user, generality nothing uses | inlining or narrowing |

Not weeds: bugs, performance, features, renames for taste, splitting big files
(unless that deletes code), anything that changes behavior. Seen while
weeding, they go under **Found**.

## Rules

1. **Behavior stays.** A pull does not change what the TUI or desktop shows,
   what the core sends or stores, the protocol, or what a plugin or library can
   call. If it would, it is not a weed: it goes under **Ask**.
2. **Prove it is dead.** Rust: the compiler proves it (workspace clippy and
   tests with `--all-targets`). Code behind `cfg(windows)` or
   `cfg(target_os = "macos")` is only compiled on CI, so a grep must prove it
   there. Lua, and anything named by a string (ops, hooks, options, commands):
   search `runtime/`, `crates/` (Rust calls Lua by name), `tests/`, `docs/`,
   `~/.bone/libraries/` and `~/projects/bone-catalog/`. A name in
   `docs/lua.md`, `docs/customizing*` or `docs/usage.md` is public API: Ask.
3. **`crates/bone-gui` Rust needs the user's yes first** (desktop changes are
   Lua-only by default). Scouts list such weeds under Ask.
4. **Net lines go down.** A shared helper that saves a handful of lines is not
   worth a new abstraction.
5. **Small commits.** One weed, or one kind of weed in one file, per commit:
   `Garden: <what was removed or merged>`.
6. **House rules** (`docs/testing.md`): no Rust comments except `// SAFETY:`;
   `cargo fmt -p <crate>`, never `--all`; tests run as
   `setsid -w cargo test ... < /dev/null`; no fixed sleeps in tests.
7. **Hands off active branches.** Files changed on an unmerged branch with
   commits in the last two weeks (the scan lists them) are left alone, so their
   owner doesn't get conflicts.
8. **Branches, worktrees and untracked files** are the user's: cleaning them up
   is an Ask.
9. **About 20 pulls per pass**, so a pass stays one reviewable merge.
10. Weed-type items still open in `codebase-review.md` (4.x dead, 5.x
    duplication, 7.x docs) count as findings: pull them like any other and tick
    them there.

## Beds

The code is split into eight beds. A pass weeds the four weeded longest ago
(ties in table order), so every bed comes up every second pass. The scan covers
the whole repository every pass.

| Bed | Scope | Last weeded |
|---|---|---|
| core | `crates/bone-core` except `provider/`, `tools/`, `mcp*`; `crates/bone-core/tests` | never |
| ui | `crates/bone-ui`, `crates/bone-lua`, `runtime/ui/` | never |
| lua | `runtime/lua/bone/` except `ui/`, `desktop/`, `nodes/`, `nodes.lua`, `gui.lua`; `runtime/core/`, `runtime/colors/`, `tests/ui/` | never |
| docs | `docs/`, `README.md`, `scripts/`, `.github/`, `npm/`, the Cargo manifests, the repo root | never |
| edges | `crates/bone-core/src/{provider,tools,mcp}`, `crates/bone-proto`, `crates/bone-server`, `crates/bone-media` | never |
| tui | `crates/bone-tui`, `crates/bone` (CLI and scenarios), `crates/bone-testkit`, `runtime/tui/`, `runtime/lua/bone/ui/` | never |
| gui-lua | `runtime/gui/`, `runtime/lua/bone/{desktop,nodes}/`, `nodes.lua`, `gui.lua` | never |
| gui-rust | `crates/bone-gui` (rule 3) | never |

## A pass

Worktrees live in `~/.cache/bone3-worktrees/` and are kept between passes, so
their `target/` stays warm: `garden` integrates, `garden-a` and `garden-b` are
gardener slots. If disk gets tight, delete a slot's `target/`; it rebuilds.
`MMDD` below is the pass date.

1. **Prepare.** If an earlier `garden-MMDD` branch is still unmerged, ask the
   user whether to build on it or drop it. In `garden`,
   `git switch -C garden-MMDD main` (create the worktree with
   `git worktree add` if missing). Run
   `scripts/garden.sh > /tmp/garden-MMDD.txt`. Pick the four beds.
2. **Scout** (parallel, read-only): one subagent per bed with the scout brief
   below.
3. **Triage** (main agent): re-check every finding's evidence and drop what
   breaks a rule. Mechanical findings from the scan (comments, stale paths)
   join the bed that owns the file. Split the rest into Do and Ask, put all
   Asks to the user in one question, and add the answers to Do.
4. **Pull** (parallel): two gardeners, each with two beds' Do list, in slots
   `garden-a` and `garden-b`, branches `garden-MMDD-a` and `garden-MMDD-b` from
   `garden-MMDD`. They follow the gardener brief below.
5. **Integrate.** In `garden`, merge both slot branches into `garden-MMDD`,
   delete the slot branches, and run the full gate (`docs/testing.md`). Fix or
   revert until it is green.
6. **Log.** Add a row below, update **Last weeded**, and keep **Ask** and
   **Found** current; commit it on `garden-MMDD` as `Garden: log pass MMDD`.
   Then stop: the user reviews `garden-MMDD` and merges it. Nothing is merged
   into main or pushed by the pass.

### Scout brief

> You are scouting the **BED** bed of bone (Rust + LuaJIT) for a garden pass.
> Read `docs/plans/garden.md` (weeds and rules) and `docs/testing.md` in
> `~/.cache/bone3-worktrees/garden`; the bed is `SCOPE`. The mechanical scan
> for the repo is `/tmp/garden-MMDD.txt`. Files changed on active branches,
> hands off: FILES. Read the bed's code and find weeds of every kind. Prove
> each: run the searches rule 2 requires, from the worktree. Don't edit, build
> or touch git. Report at most 12 findings, best first (most lines gone for
> the least risk), one line each:
> `- [kind] path:line: what. Evidence: <the search and its result>. Pull: <the change>. Net: -N. Risk: low|medium. Do|Ask (why)`
> Then up to 5 **Found** lines for bugs or larger ideas you noticed. Nothing
> else.

### Gardener brief

> You are pulling weeds in bone for a garden pass. Read
> `docs/plans/garden.md` and `docs/testing.md`. Work in SLOT on branch
> BRANCH (already created); don't touch other worktrees or branches. Pull
> these, one commit each (`Garden: ...`): LIST. For each, re-check that it is
> still dead or double. Make the change, `cargo fmt -p` the touched crates,
> and run `cargo clippy -q --workspace --all-targets --locked -- -D warnings`.
> If a pull fails or turns out bigger or riskier than described, revert it
> and report why; don't widen it. When done, run
> `setsid -w cargo test -q --workspace --locked < /dev/null` once. Report
> each pull as done (commit, net lines) or dropped (reason), and the test
> result.

## Log

| Pass | Beds | Pulled | Net lines | Branch |
|---|---|---|---|---|

## Ask

Waiting on the user. Answered items move to Do in the next pass or are struck.

## Found

Bugs and larger ideas seen while weeding. Not garden work.
