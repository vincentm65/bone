# Desktop UI bugs

Found by driving the open desktop app (Linux, Hyprland) and reading the source.
Four passes covered the sidebar, the composer, settings, and layout, shortcuts
and menus. One more bug (text selection) was reported by hand and confirmed in
the code. Nothing here is fixed yet.

The app under test uses the `dev` library (`~/.bone/libraries/dev`). Most fixes
go there and reload live. A few are in bone3's Rust and need a rebuild; those
are marked **Rust** and collected at the end. Line numbers are from this tree
and will drift.

A throwaway chat was left behind: **"reply with just the word pong"**.
`settings.json` was not changed by the testing.

## High

### 1. Zoom can be set to 0

Settings, General, Appearance. The minus button steps Zoom from 1 straight to
0, below its documented range of 0.5 to 3, and the whole window becomes nearly
unreadable.

`desktop/settings.lua` picks the step from the current value:
`step = (v % 1 ~= 0) and 0.1 or 1`. Zoom is the integer 1, so the step is 1,
and the setter never reads a minimum or maximum. The keyboard zoom path
already clamps against a fixed table of levels.

Give every numeric option its own range and step (zoom 0.5–3, font size 8–40,
opacity 0–1 by 0.05, and so on). Clamp in the setter, dim the button that
would leave the range, and for zoom call the same function the keyboard
shortcut uses so both paths share one set of levels. **dev**

### 2. A narrow window shows only the sidebar

At 360×300 the window draws the sidebar card and nothing else: no title bar,
no messages, no composer. At 500×400 the sidebar still covers almost
everything and the composer is a sliver.

`sidebar.lua` switches to an overlay when `window width − sidebar width` drops
below `chat_min` (480). The overlay is the sidebar's full saved width (default
248, and never capped to the window), full height, over a scrim, and the chat
is given no room.

Cap the sidebar to a fraction of the window, and below about 420 px hide it
behind its toggle instead of covering the chat. **dev**

## Medium

### 3. Escape hides the sidebar

With the sidebar search focused and empty, Escape closes the whole sidebar.
The only way back is an unlabelled icon at the left of the chat title.

`sidebar.lua` treats Escape as "menu, then filter, then close". When the
sidebar is docked beside the chat, Escape should only return focus to the
composer. Closing stays correct when the sidebar is an overlay. Give the
toggle icon a tooltip. **dev**

### 4. The Catalog stays open over other pages

Opening Catalog and then clicking Chats changes the page underneath, but the
Catalog popup stays up. It only goes away with Escape.

The popup (`catalog.lua`, opened from `sidebar.lua`) is never closed on
sidebar navigation. Keep its handle and close it when the page changes or a
sidebar item is clicked. **dev**

### 5. Ctrl+Z does not restore cleared composer text

Select all, Delete, Ctrl+Z leaves the composer empty. Undo after ordinary
typing was not tried, and would fail the same way.

`TextBuffer` (`crates/bone-ui/src/editor.rs`) has no history. Every edit
(`insert_char`, `backspace`, `delete_selection`, `replace_range`) overwrites
the text. No key is bound to undo: the built-in action list in
`crates/bone-ui/src/keymap.rs` has none, and `crates/bone-gui/src/keys.rs`
only runs the 14 editing actions in its `NATIVE` list.

Add a snapshot history to `TextBuffer`, taken before each mutating call, with
a run of typing counted as one step. Add an undo (and redo) built-in, handle
it in the GUI key router, and bind it in the dev keymap (`ctrl+z`,
`ctrl+shift+z`; ⌘Z and ⌘⇧Z on macOS).

The desktop app is the only user of this `TextBuffer`. The terminal app has
its own editor, so it is unaffected, but the buffer lives in `bone-ui`, not in
`bone-gui`. Inline fields (the settings number boxes) are a second editor,
`Field` in `crates/bone-gui/src/nodeview/edit.rs`, and stay without undo
unless they get the same history. **Rust** (`bone-ui` plus `bone-gui`) and one
keymap line in **dev**.

### 6. The effort slider ignores the keyboard

The Effort control accepts drag, click and scroll. Left and Right do nothing,
and it has no focus ring. Its tooltip says "drag, click a stop, or scroll".

The track in `gui/defaults.lua` has pointer handlers only. Make it focusable,
step it with Left, Right, Home and End, and draw a focus ring. **dev**, if a
node can take `on_key`; otherwise the focus wiring is **Rust**.

### 7. Number fields accept letters

Compaction, Token limit: clicking the value and typing `abc` produced
`180000abc` in the field. Escape cancelled it, so nothing invalid was saved.

`finish_edit` in `settings_page.lua` checks with `tonumber` only when the edit
is committed, and `tonumber` also accepts `1e5`, `0x10` and surrounding
spaces. Reject non-digits as they are typed, and require a plain integer
before saving. **dev**. Optionally also check `compact.limit` in
`crates/bone-core/src/settings.rs`.

### 8. The status line prints internal names

Saving shows `saved gui.zoom`, `saved gui.show_reasoning`, and a plugin toggle
shows `git-diff off`.

`settings_page.lua` builds the note from `row.path` and the plugin's id. In
the desktop renderer, show the row's label instead ("Zoom saved", "Git Diff
off") so the terminal app's wording stays as it is. **dev**

### 9. The help Keys tab cuts labels off mid-word

Examples: "Alt Enter / Shift Ent", "Ctrl V / Super V / Al", "Ctrl W / Alt
Backspac", "Tab / Shift Tab In A".

`desktop/help.lua` draws the whole label as one keycap in a fixed 150 px
column. The cap widget does not wrap, and the row is fixed at 24 px. Split
the label on ` / `, draw one cap per alternative in a wrapping row, and let
the row grow. **dev**

### 10. The model chip hides the model name

With the sidebar open in a 900 px window the composer chip reads
`claude_code ·…`. Closing the sidebar shows `claude_code · claude-opus-5-5`.

The chip text is provider, then model, and the ellipsis cuts the end, so the
model goes first. Show the model name, and put the provider in the tooltip.
**dev**

### 11. A row stays hovered after the pointer leaves the window

Opening a sidebar row and then moving the window left the row's action icons
and its tooltip up, with the pointer nowhere near it.

`crates/bone-gui/src/nodeview/paint.rs` treats a node as hovered when the
pointer is anywhere inside its rectangle, even if another row is the real
target:

```rust
hovered = resp.hovered || (self.view.hover.contains(&key) && resp.contains_pointer);
```

The leave event already exists and already clears the pointer position
(`backend/interact.rs`, `native.rs`). Two small GUI fixes: drop that extra
clause, and treat `PointerGone` as a reason to repaint. Today
`nodeview/mod.rs` lists it among the events that do not dirty the frame, so
the old hover can survive a frame. **Rust** (`bone-gui` only).

### 12. Text selection stops at one block

You cannot drag a highlight past a line, and sometimes the limit is a whole
paragraph instead. Confirmed in the code, not re-driven in the app.

Selection is stored as one text node plus two character indexes
(`text_selection` in `crates/bone-gui/src/nodeview/mod.rs`). `select_text` in
`nodeview/paint.rs` only moves the index inside the node the drag started on.
`index_at` (`backend/text.rs`) does handle every row of that one shaped run,
so the ceiling is the node, not the shaper. Once the pointer leaves the node,
`index_at` clamps to its last row.

The desktop chat builds a separate selectable node per block
(`desktop/markdown.lua`, `M.text`): a paragraph, a heading, a list item, a
table cell, a code block. A wrapped paragraph is one node, so the whole
paragraph selects. A one-line node selects one line. A code block joins its
lines with newlines, so it selects as one block. The drag never enters the
next node.

Keep the nodes split (merging the chat into one text node would break the
layout). Change the selection to a span over the flat list of selectable runs
already collected while painting: hit-test the run under the pointer as the
drag moves, highlight every run between the anchor and the current one, and
join their text with newlines for the clipboard. **Rust** (`bone-gui` only,
`select_text` and the highlight loop).

## Low

### Sidebar

**Right-click on a chat row does nothing.** Rows only handle `on_click`.
`on_secondary` is already wired (`node.rs` reads it, `paint.rs` fires it on a
right click), so no Rust is needed. Add `on_secondary` on the row and open a
small popup at the pointer: pin, rename, archive, open. **dev**

**The pin, rename and archive icons are 22 px targets with a 2 px gap**, so
archive is easy to hit by mistake. The pencil's label is not confirmed to
show as a tooltip. Widen the gap to about 6 px, or move archive into a "⋯"
menu, and check each icon has a tooltip. **dev**

**The row tooltip covers the next row.** It is drawn at the pointer, 12 px
right and 18 px down (`paint.rs`, the `tooltip` function), and it only flips
upward when it would fall off the bottom of the screen. Lua can set the text
but not the position. Label the parts ("Model claude-opus-5-5 · 137.3M
tokens") in **dev**, and place the tip above the pointer, kept inside the
window on all four sides, in **Rust**. That placement function is also what
lets the model picker's tooltip cover the row under it.

**The list shows "3d" and search shows "Nov 15".** One formatter
(`chats.lua`) uses a relative age under 7 days and a calendar date after, and
the list and the search results format through different paths. Use one
format for both. **dev**

**Search does not highlight the match, and the Active and Running sections
disappear while a query is active.** Highlight the matched substring in the
title. The missing sections are in the filter in `chats.lua`; the exact
branch was not pinned down. **dev**

**Diagram boxes look notched on the right.** Not traced. Chat diagrams use
box-drawing characters in the mono font, and no font fallback was found in
`bone-gui`. Check that the mono font covers U+2500–U+257F, or ship a fallback
face that does. **Rust** only if the font coverage is the cause.

### Composer and chat

**The empty-state heading moves as the composer grows.** "What are we
building?" and the suggestion chips sit in a vertically centred column
(`nodes/window.lua`), so a taller composer pushes them up. Pin the heading a
fixed distance from the top and let the composer grow downward. **dev**

**The slash menu vanishes when nothing matches.** Typing `/zzq` leaves the
text and no menu. `composer.lua` returns nothing when the filter is empty.
Show a dim "No matching commands" row, but only when the text really starts
with `/` (an empty list is also used when the menu is hidden on purpose).
**dev**

**Hovering a slash-menu row does not select it, and the hover is faint.** The
hover colour is white at about 4% alpha. On hover, set the menu's selected
index and use the Selection colour. **dev**

**The `/cd` description is cut off mid-sentence.** Shorten it to "move this
chat to another folder" and move the example paths into the tooltip. **dev**

**A code block's language and copy button only appear on hover**
(`desktop/markdown.lua` draws that corner at opacity 0 until `group_hover`).
Keyboard and touch users never see it. Show it at about 60% normally and at
full on hover or focus. **dev**

**Ghost text in the empty composer has no hint for accepting it.** The text
is drawn by `bone-gui` (`nodeview/edit.rs`) from a ghost mark. Nothing in the
dev library or the runtime was found setting it, so the source is still open.
Wherever it is set, add "Tab to accept" to the ghost or to the composer's
hint row. **dev** once the source is found.

**The model picker tooltip covers the next row and hard-codes "alt+m".**
Turn tooltips off on the picker rows, and build the shortcut label from the
real binding (see the key-label note below). **dev**, plus the tooltip
placement fix under the sidebar.

**The projects folder icon sits tight against the New chat pencil and has no
visible label.** One misclick opens the project dropdown instead of a new
chat. Give it a tooltip or the label "Projects", and leave at least 8 px
between them. **dev**

### Settings

**Some pages have steppers and toggles, others plain text.** `value_node` in
`desktop/settings.lua` only builds the stepper for `kind == "option"`. Fields
on plugin pages (Chat Titler, Compaction) fall through to plain right-aligned
text, which is also why Token limit shows `180000` with no separator. Route
numeric fields through the same stepper, group the digits (180,000), and give
string values the boxed look the option rows use. **dev**

**Summary provider shows "none" while its description says "empty: the current
one".** An empty field renders the literal `none`. Show "same as current" for
an empty field of that kind. **dev**

**Terminal wording in the desktop app.** "Timeoutlen" is the raw option name.
Mouse says "(off: the terminal's own)". Autoreload says "Reload TUI and core
Lua". Wheel speed says "times the system's". Turns kept says "word for word".
An empty font shows a "Default" pill while its description says "(empty: built
in)". The desktop builds its own rows, so it can override labels and
descriptions without changing the shared option text: "Key sequence timeout",
"reload when Lua files change", "scroll distance per notch", "built in". Hide
Mouse in the desktop app. **dev**

**The Tool detail control sits high in its two-line row.** Not fully
confirmed. The segmented control is returned bare while the steppers sit in a
fixed 26 px box. Wrap it in a box of the same height. **dev**

**Number boxes differ in width** because they use `min_width` and grow with
the digits. Give them a fixed width, about 56 px, with centred text. **dev**

**The footer status note fades the selected row.** `widgets.lua` fades the
bottom of the list into the footer, and the selection lands in that fade. Add
bottom padding so the selected row scrolls clear of it. **dev**

**Plugin rows have no description, and "gui + core" / "gui" is unexplained.**
The plugin rows are built without a `desc`, and the scope text has no legend.
Show each plugin's description, and one line under the heading: "gui: this
window · core: bone's core · gui + core: both". **dev**

**The settings search field is pure black** on the card, because it uses the
window background colour (`widgets.lua`, `bg = "Normal"`). The other fields
use `InputBackground`. Use that. **dev**

### Help and focus

**"Esc In A Panel" and "Tab / Shift Tab In A".** The cap widget capitalises
every word of the label, so the context reads as part of the key. The shared
hints path already avoids this. Store the keys and the context separately,
and capitalise only the keys. **dev**

**The Keys list mixes in terminal-only bindings** (`ctrl+]`, `ctrl+5`, the
Alt+W window and tab prefix) with no label, and destructive ones sit next to
safe ones. Mark those mappings terminal-only and skip them in the desktop
help. **dev**

**`/archive` leads the Commands list and its description gives no warning.**
The list follows registration order and is not sorted. Sort it, put
destructive commands last, and say in the description that the conversation
is archived. **dev**

**F6 shows only a caret.** Help says "the lit bar shows where they are". The
composer's focus border is the Dim colour, so it barely changes. The sidebar
sets `focus = {}`, and `paint.rs` skips its generic focus ring whenever a
node has a focus style, so an empty style draws nothing. Point the composer's
focus border at Accent, and remove the empty style from the sidebar. **dev**.
Changing the ring rule itself would be **Rust**, and is not needed.

## Windows and macOS

**Shortcut labels are hard-coded** ("Ctrl 0", "ctrl+o", "alt+m", "ctrl+r",
"ctrl+t", "Super V") across the help, the sidebar, the window, the status
line, the composer, the commands and one Rust option description. The app
already knows its OS (`bone.api_info().os`), and the GUI already matches the
Cmd key on macOS for input. There is no label formatter; the cap widget only
capitalises.

Add `lua/bone/keylabel.lua` that, given an action, returns the label for the
current OS: ⌘ ⌥ ⌃ ⇧ on macOS (Ctrl mapped to ⌘ for app shortcuts), Ctrl, Alt
and Win on Windows. Point the hints and tooltips at it. **dev**

**The desktop app shares the terminal keymap** (`keys.lua`). It needs its own,
loaded for the GUI side only.

| Binding | Clash | Proposed |
|---|---|---|
| Sidebar `ctrl+a` archives, with no undo | Select-all on Windows and Linux | `ctrl+shift+a` (⌘⇧A on macOS), or Delete, plus a toast with Undo |
| `ctrl+c` cancels, twice quits | Copy | Copy when text is selected (native copy already exists), otherwise cancel. Quit with ⌘Q / Alt+F4 |
| `ctrl+w` deletes a word | Closes a tab or window | Delete-word on alt/option+backspace, so ⌘W can close the window on macOS |
| `ctrl+p` next panel | Print | Drop it; F6 already cycles focus |
| `alt+m` next model | Option+M types "µ" on macOS | ⌘⇧M on macOS, Alt+M on Windows |
| `ctrl+n`, `ctrl+o`, `ctrl+t` | New, Open, and a new tab elsewhere | ⌘N ⌘O ⌘T on macOS; the Ctrl forms are fine on Windows |
| Alt+W prefix | Alt opens menus on Windows | Terminal-only; hide it in the desktop help |

**The chat title chip shows `~/projects/bone3`.** `short_path` in
`nodes/window.lua` reads only `HOME`, matches the prefix case-sensitively, and
splits on `/`. On Windows `HOME` is usually unset, so the path stays absolute,
and backslashes are never split. `commands.lua` already handles `USERPROFILE`,
backslashes and the `\\?\` prefix. Move that into one shared function and use
it for the chip, comparing case-insensitively on Windows. **dev**

## Rust changes

Four, all small, all in the GUI's own code except undo's buffer. None of them
can be done from the dev library, because Lua cannot reach the behaviour.

| Change | Where | Why it is not a Lua fix |
|---|---|---|
| Undo for the composer | `bone-ui` `editor.rs` (the history), `bone-ui` `keymap.rs` (the action), `bone-gui` `keys.rs` (the handler), plus a keymap line in dev | The buffer drops the old text on every edit, and no undo action exists to bind. |
| Tooltip placement | `bone-gui` `nodeview/paint.rs`, one function | Lua sets the text only. The position is hard-coded at the pointer, and it flips on the bottom edge alone. |
| Hover cleared when the pointer leaves | `bone-gui` `paint.rs` (one boolean) and `nodeview/mod.rs` (repaint on leave) | The leave event already clears the pointer. The stuck hover comes from a node staying hovered whenever the pointer is inside its box. |
| Selection across blocks | `bone-gui` `select_text` and the highlight loop | Selection is one node by design. The chat is many nodes on purpose; the selection has to span them. |

Right-click is not on this list. `on_secondary` already works; the chat-row
menu is Lua.
