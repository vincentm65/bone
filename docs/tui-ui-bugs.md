# Terminal UI bugs

Found by a swarm of 8 haiku agents driving the terminal app (bone 3.0.13,
4c9b38e2, `dev` library) through tmux: keys, mouse, resize and screen
captures, each in its own sandboxed copy of the config. About 850
interactions in total, at sizes from 200x60 down to 20x8. The raw reports,
with every repro, were in `/tmp/bone-tui-swarm/findings/*.md`.

**Status (2026-12-02, main at 54246fb3):** the TUI UX commits 8491787b and
b7212e5d fixed most of the High and Medium items; they are listed under
[Fixed](#fixed) below. What remains was checked by reading the code, not by
driving the TUI again, so items marked *unverified* need a fresh run.

Most fixes go in the `dev` library (`~/.bone/libraries/dev`); paths below are
relative to its `lua/bone/`. Line numbers will drift.

Not bugs, though the agents reported them as such: the braille field behind
a new chat is the `ui/dot_matrix.lua` canvas, not a backdrop left behind by a
popup. ctrl+r toggles reasoning; the sessions sidebar is on ctrl+o.

## Open

### 2. The update popup takes focus at launch (partly fixed)

On launch an "Update available" picker takes the keyboard, and comes back on
every launch until "Skip this version" is chosen. Fixed: it is now a plain
choice list with no filter or text cursor, and keys it doesn't handle pass on
(`update.lua`). Still open: it takes focus at all. Show an update notice as a
toast or a tray row instead. **dev** (`update.lua`)

### 3. Catalog: an updated plugin drops out of the list (partly fixed)

Fixed: "updateed" (a past-tense table now), and the update scan has a 20 s
http timeout. *Unverified:* after `/catalog`, Subagents, Enter, y, the plugin
went missing from Installed while "Updates: 0" still showed and Settings still
listed it as on. Refresh the list after an install or update. **dev**
(`catalog.lua`)

### 6. Slash menu: Tab completes a different row from the one shown first, and Down moves up

The menu is drawn bottom-up, with the closest match next to the prompt and
the highlight starting there; Tab completes the highlighted row, and Down
moves it up the screen (`menu.lua`). The selected row (#2a2a2a on #222) is
almost invisible, so it's hard to tell which row Tab will complete.

Either draw the menu top-down with Down moving down, or keep it bottom-up
with Down moving down the screen. Make the selected row clearly visible.
**dev**

### 8. Relaunch: the resumed turn's state (Rust part)

The TUI side is fixed (see below). *Unverified:* whether a turn interrupted
by a restart is closed with a visible marker in every case, which depends on
the resumed turn state in **Rust**.

### 11. /model accepts any name, and the error is jargon (partly fixed)

Fixed: switching in the picker to a provider with no key warns "has no API
key · enter switch anyway". Still open: `/model nope-model` switches with no
check, and the next message fails with `claude_code provider: claude-code:
success: There's an issue with the selected model … Run --model to pick a
different model` (`--model` is a Claude CLI flag, not bone's). Ask before
adding an unknown model, or mark it "unverified". Strip the `success:` prefix
and rewrite the hint as "/model to choose another". **dev** (`models.lua`)
and **Rust** (the claude-code error text)

### 12. Popups overflow at 80x24 and below (unverified)

At 80x24 the `/?` box was misdrawn: its lower rows shifted by two columns,
the prompt's `›` and the change counter showed through, and chat text leaked
past its right border (60x20, 40x15). The `/model` popup's bottom border sat
on the hint and status rows, hiding "Edit providers…". Several hint bars were
cut without an ellipsis and lost "esc close": catalog, Providers and settings
at 40 columns. **dev** (popup placement) and possibly **Rust** (clearing
under a popup)

### 13. Ghost suggestions look like typed text

After a reply the prompt shows a suggestion in #666 on #222, with the cursor
on its first letter; it reads as a draft. Esc dismisses it. *Unverified:*
whether ctrl+u clears it and whether stale suggestions are dropped when the
next turn starts. Mark it as a suggestion ("tab accepts") and let any
editing key dismiss it. **dev**

### 14. The +N −N counter is unlabelled (partly fixed)

Fixed: it counts untracked files too (`ui/change_count.lua`). Still open: it
has no label; explain it on hover or in /?. **dev**

### 16. Sessions: rows shift while a reply streams (unverified)

Archive undo and delete are fixed (see below). *Unverified:* collapsing
"Archived 1 ▾" flipped the arrow but left the row visible, and while a reply
streamed the chat moved between "Running" and "Active", so rows shifted under
the mouse and a click opened the wrong chat. **dev** (`ui/sessions.lua`)

### 17. Settings: validation differs between rows (partly fixed)

Fixed: range messages on every min/max row, one "saved <label>" wording, and
settings reopens on the last tab. *Unverified:* core numbers accepted 0 and
99999999 (diff preview lines) and silently dropped a `-`; the Chat Titler
provider is free text and accepted "nope". **dev** (`settings_page.lua`)

### 18. Health and usage contradict themselves (partly fixed in dev only)

The dev library (uncommitted) rewords `/checkhealth`'s "api key: none set"
warning for providers that use a CLI login and stops showing a green ✓ for
"reachable: not checked". *Unverified:* `/usage` showed 7k tokens and 2
requests while its chart said "no model calls in this period", and the
heatmap's month labels stopped at Nov. **dev**

### 20. Mouse gaps in the prompt and status line (unverified)

A click in the prompt didn't move the cursor. The model name, the token
counters and the change counter weren't clickable; the model name is the
obvious place to open the model picker. A click on a slash-menu row now
selects it. **Rust** (prompt click) and **dev**

### 21. Desktop queue wording

The TUI now says "steers this turn" or "runs next" per queued message; the
desktop app's `views.lua` still says "joins this turn". **dev** (`gui`)

### Low

- **/jobs and /agents are unknown commands**; the tray opens with Down or
  ctrl+b.
- **The status line label `cache` is unexplained** (`curr` and `total` are
  now `ctx` and `session`).
- *Unverified, from the first run:*
  - A draft taller than 10 rows scrolls with no "more above" marker.
  - Leading spaces hide the slash menu: ` /co` shows nothing, and an Enter on
    spaces alone keeps them in the draft.
  - Typing `@` opens no file mention menu, if that feature is meant to exist.
  - A lone `/` sometimes doesn't open the menu after a turn, while `/c` does
    (intermittent).
  - /? truncates descriptions and doc names; every Docs entry reads "Full
    guide" or "Plugin".
  - Plural slip: "1 turns" in the sidebar.
  - /history shows raw Unix timestamps (`1796226088`); the sidebar shows
    "1m".
  - A fork has the same title as its parent; only the ↳ differs.
  - /cd only gives a status line; the folder isn't shown on the chat.
  - /todo with no list prints nothing.
  - The footer says "thinking" while a shell tool runs, and the running tool
    row shows no command or timer.
  - Code blocks have no syntax highlighting, and their `▎` bar (#333) is
    nearly invisible. Headings are only bold, and long URLs aren't styled and
    are wrapped mid-word.
  - Low contrast: dim text #666 on #222 (about 2.8:1) is used for hints,
    descriptions, "off" values and the ghost suggestion.
  - Wide characters in the sidebar search push its right border about four
    columns out of line.
  - The alt+m toast moves the prompt up a row.
  - Catalog: shift+tab doesn't go back a tab. Plugins: End doesn't jump to
    the last row.
  - A background job's finish starts a turn of its own in the chat.
- Not UI: the model repeated tool output and its own narration in the final
  reply (`ls -la` in the card and again in the reply).

## Fixed

Fixed in 8491787b and b7212e5d, checked in the code:

- **1. Esc wiped the draft, no undo in the TUI.** Esc never clears the draft;
  ctrl+c clears it with "draft cleared · ctrl+z undo", and ctrl+z/ctrl+y undo
  and redo in the TUI (`prompt_keys.lua`).
- **4. The sidebar didn't fit narrow terminals.** About 40% of the width (28
  to 48 columns), floating over the chat when it doesn't fit, full screen
  below 50 columns (`ui/sessions.lua`).
- **5. Esc didn't close the sidebar.** The footer names the keys; esc clears
  the search, then returns to the prompt, and closes a floating sidebar;
  ctrl+o closes it when focused.
- **7. Aliases as separate slash rows, unsorted.** One ranked row per command,
  aliases dimmed after it (`menu.lua`).
- **8. Relaunch opened a blank chat (TUI side).** Enter on an empty prompt
  reopens the folder's last chat (`resume.lua`), and an interrupted turn shows
  "interrupted".
- **9. Esc didn't stop a turn.** Esc stops a running turn, "cancelling…"
  clears when the turn ends, and a user cancel reads "stopped".
- **10. The quit hint never expired.** It times out after 2 s.
- **15. ctrl+d opened a Git diff sidebar.** ctrl+d quits on an empty prompt and
  is listed in /?.
- **16. Archive couldn't be undone, no delete.** Archive offers `u` undo;
  `d`/`del` deletes after a y/n.
- **19. Themes unreachable.** `/theme` (alias `/colors`) opens a theme picker.
- **21. Queued messages turned into one batch (TUI).** Each queued message
  says "steers this turn" or "runs next", and can be switched.
- **Low:** the End key, M-b/M-f by word, ctrl+u on a multi-line draft, the
  update popup's stray cursor, the catalog's "Available" heading, `/exit` (an
  alias of `/quit`), and probably ctrl+b opening the tray and the failure mark
  on a collapsed failed card.

## Works

- **Startup and editing:** the empty state and its hints; unknown-command
  messages with the `//` escape; Skip this version persists across restarts.
- **Prompt:** typing and editing (ctrl+a/e/w/k, arrows, ctrl+left);
  alt+enter for multi-line; Up/Down history; Tab and Esc in the slash menu;
  long lines; CJK and emoji.
- **Turns:** queueing during a turn; ctrl+c stops a turn and keeps the draft;
  the spinner, the timer and "Worked for Ns · Finished at".
- **Transcript and cards:** click to expand a tool card, red errors, green
  diffs, ctrl+t's three detail levels with "⋮ +N lines"; wheel and
  PPage/NPage scrolling; no yank to the bottom while scrolled up; the
  `[↓ End]` marker; drag selection.
- **Layout:** resizing from 200x60 down to 20x8 and back, also during a turn
  or with /settings open.
- **Panels and plugins:** F1 and /? with search and tabs; /context and
  /compact; sub-agent and background-shell rows in the tray (`c` cancels); the
  docked todo panel.
- **Sessions and settings:** sidebar search, rename, /fork, /cd; a streaming
  reply survives a chat switch; settings search, reset and breadcrumbs.
