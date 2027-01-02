# Show the user a live panel

This is for showing something in one chat. For a lasting change to bone, read
[customizing.md](customizing.md).

Write two files in a folder of your own that starts with `tmp-`, and bone shows the panel
in your answer or beside this chat, in the terminal and the desktop app:

1. `view.lua`: what to show.
2. `ui.lua`: one line with the chat ID from your system prompt. Without it nothing is shown.

Prefer `inline = true` for a chart, table or diagram that belongs to the answer: put the
folder's path on a line of its own in your answer, and it is drawn there. Leave `inline`
out for a view the user keeps open and works in; that one docks beside the chat.

## 1. Start from an example

Read the closest one before you write anything. Each is a whole `view.lua` in `show/`,
beside this guide. Copy it, put your data in the capital-letter names at its top, and
change `try` to match:

- `system-monitor.lua`: live CPU chart, memory, disk, network and a searchable list of programs (Linux)
- `inbox.lua`: messages to search and filter by unread, each opens to its text
- `log.lua`: a live log with a search and an errors tab; set `COMMAND`, such as `tail -n 400 app.log`
- `calculator.lua`: fields that change results and a chart as the user types (a loan)
- `quiz.lua`: one question at a time, with the reason and a score
- `progress.lua`: steps of a long job, ticked off as the job writes their names to `FILE`
- `bars.lua`: sizes to compare as bars, whole or stacked from parts, with a legend
- `calendar.lua`: a month with marked days, buttons to other months and the events under it
- `heatmap.lua`: a number per day as shaded squares, one column a week
- `flowchart.lua`: boxes in layers with arrows between them

## 2. Write both files and check them

If no example is close, start from this one:

```bash
p="${BONE_CONFIG_DIR:-$HOME/.bone}/plugins/tmp-memory"; mkdir -p "$p"; rm -f "$p/panel.txt"
cat > "$p/view.lua" <<'LUA'
local find = ""
return { title = "Memory", every = 5, run = "ps -eo rss=,comm= --sort=-rss | head -200",
  try = { "Find = bone", "Program" },
  view = function(ctx, out)
    local rows = {}
    for kb, name in out:gmatch("(%d+) ([^\n]+)") do
      if #rows < 15 and name:lower():find(find:lower(), 1, true) then
        rows[#rows + 1] = { name, math.floor(kb / 1024) }
      end
    end
    return { kind = "column",
      { kind = "field", label = "Find", value = find, on_change = function(text) find = text end },
      { kind = "table", columns = { "Program", "MB" }, rows = rows, sort = 2, empty = "nothing found" } }
  end }
LUA
echo 'require("bone.show")("CHAT-ID")' > "$p/ui.lua"
timeout 30 bash -c 'until [ -s "$0" ]; do sleep 0.2; done' "$p/panel.txt"; cat "$p/panel.txt"
```

`panel.txt` is the panel as text, or `ERROR:` and why. Fix what is wrong or cut off
and write `view.lua` again; tell the user it is up only once it reads right. No
file means no bone window is open.

To change a panel, delete `panel.txt` first, then edit `view.lua`, then wait for `panel.txt`
as above: bone writes it once per change. Every answer that names the folder shows the new
version, so use a new folder to keep the old one.

## Reference

What `view.lua` returns:

- `inline`: `true` to draw it in your answer, as above, 72 columns wide or less.
- `dock`: where a panel that is not inline goes: `"right"` (the default), `"left"`, `"top"` or
  `"bottom"`. `size` sets its columns, or its lines at the top or bottom (16 if left out).
- `view(ctx, out)`: builds the elements. It runs on every draw, so it only builds.
  Keep what the user picked or typed in locals above `return`.
- `run`: a shell command for numbers that change, and `every`, the seconds between
  runs. `out` is what it printed. bone runs it only while the panel, or the answer it is
  in, is on screen. For
  a long job, start it with `setsid -f`, let it write a file, and have `run` read that.
  Numbers that do not change go in the file as Lua tables. `ctx.past` is a list of
  the last 120 outputs, oldest first, to chart something live. Leave `run` out if nothing
  changes by itself.
- `try`: what to press, in order, on a copy the user does not see; `panel.txt` then
  shows the panel after each. Give the start of a label, tab, item, column or
  first cell, or `Label = text` to type. Leave out presses that change anything outside the panel.

| `kind` | Fields |
|---|---|
| `column`, `row`, `section` | the elements inside; `section` has a `title` |
| `text` | `text`, `strong`, `truncate` |
| `field` | something to type in: `label`, `value`, `on_change(value)` on each key; it gets a number if `value` is one, else text |
| `table` | `columns` (names), `rows` (each a list of text and numbers), `sort` (column number), `on_press(i, row)`, `current`, `empty`; a press on a column sorts |
| `chart` | lines over time: `labels`, `series` of `{ name, values }`, `min`, `max`, `height` (lines, default 8) |
| `list` | `items` of `{ text, detail, depth, on_press, more }`, `on_press(i, item)`, `truncate`, `empty`; `more` is a function that returns an element, opened under the item by a press |
| `tabs` | `names`, `current`, `on_select(i)` |
| `button` | `label`, `on_press`, `primary` |
| `checklist` | `items` of `{ text, state }`: `todo`, `active` or `done` |
| `meter`, `badge` | in a `row`: `value` from 0 to 1 and `label`; `text` |
| `code`, `markdown`, `divider` | `text` |
| `draw` | anything else (bars, calendars, diagrams, heat maps), drawn by your own Lua: `lines(width)` returns a list of lines, each a string, a `{ text, tone }` or a list of those. Both apps show it in a fixed-width font. `node(ctx)`, if you add it, replaces it in the desktop app (`customizing/customizing-gui.md`) |

Texts, items, series and cells written as `{ text, value, tone }` take a `tone`: `normal`,
`dim`, `accent`, `success`, `warning` or `error`. Aim for one screen, about 35 lines.

A docked panel gets its title, a hide button and a delete button, and its width fits
what you show. A panel you hide stays hidden until its button is pressed. One whose folder
starts with `tmp-` deletes itself 7 days after it was last written, or with its
chat; an inline one without `run` stays as long as the chat.
