# Show the user a live panel

A panel beside one chat: a chart, breakdown, comparison, progress or a list to
click through. It is a small plugin of two files. `view.lua` says what it shows,
and `ui.lua` is one line with the chat's ID, which the system prompt gives you.
The panel opens by itself in every open bone window, in that chat only.

```bash
p="${BONE_CONFIG_DIR:-$HOME/.bone}/plugins/tmp-disk-use"; mkdir -p "$p"; rm -f "$p/panel.txt"
cat > "$p/view.lua" <<'LUA'
local folders = {
  { text = "projects", value = 212, label = "212 GB", inside = {
    { text = "bone3", value = 96, label = "96 GB" }, { text = "site", value = 41, label = "41 GB" } } },
  { text = "videos", value = 140, label = "140 GB", inside = {
    { text = "talks", value = 120, label = "120 GB" }, { text = "clips", value = 20, label = "20 GB" } } },
}
local picked = 1

return { title = "Disk use", try = { "videos" }, view = function()
  local f = folders[picked]
  return { kind = "column",
    { kind = "section", title = "Folders",
      { kind = "bars", items = folders, current = picked, on_press = function(i) picked = i end } },
    { kind = "section", title = "Inside " .. f.text, { kind = "bars", items = f.inside } } }
end }
LUA
echo 'require("bone.show")("CHAT-ID")' > "$p/ui.lua"
timeout 30 bash -c 'until [ -s "$0" ]; do sleep 0.2; done' "$p/panel.txt"; cat "$p/panel.txt"
```

`panel.txt` is the panel as text, or `ERROR:` and what went wrong. Read it: fix
errors, cut-off names and wrapped rows, then write `view.lua` again to replace
the panel. Do not tell the user it is up until it reads right. If the file is
not there, no bone window is open. The file follows the panel, so later it also
shows what the user has clicked, the latest numbers, or a new error.

`try` checks your clicks for you, so give it whenever something can be pressed:
the names to press, in order, on a copy of the panel the user does not see. A name
is the `text` of a bar or list item, a tab's name or a button's `label`.
`panel.txt` then also has the panel after each press. Leave out buttons that change something outside the panel.

Name the folder `tmp-` and what the panel shows (a-z, 0-9 and -). All chats share
these names.

The top row is added for you: the title, then − (or `q`) to hide the panel, which
leaves a small button with the title by the message box that opens it again, and
× to delete it. A panel also deletes itself 7 days after `view.lua` was last
written, and when its chat is deleted.

## The view

- Collect the real numbers first and write them into the file as Lua tables, or
  use `run` (below) for numbers that change.
- `view` runs each time the panel is drawn, so it must be quick: build the
  elements and return them. Never loop for long, wait or run a command in it.
- Return `title`, `view`, and if needed `size` (columns, default 48; up to 72 for long rows) and `dock`
  (`"right"`, `"left"`, `"top"`, `"bottom"`).
- Keep it under about 35 lines: show the top 10 and add up the rest. In a longer
  panel, what a click changes can be off the screen.
- For numbers over time, use one bar per day or week, oldest first, named the way
  the user would say it (`12 Oct`, not `2026-W42`).

For anything the elements cannot do, return `node = function(ctx, out)` next to
`view`: the desktop app draws its nodes (`customizing/customizing-gui.md`), and
the terminal still draws `view`.

## Numbers that change

For anything the user will want to see now rather than as it was (system load, a
build, a queue, a log), give `run`, a shell command, and `every`, in seconds. bone
runs it, gives its output to `view` as text, and draws the panel again. It stops
while the panel is hidden or its chat is not on screen. Never rewrite `view.lua`
from a loop or a background job.

```lua
return { title = "Memory", every = 5, run = [[
  free -m | awk '/^Mem/ { print $3, $2 }'
  ps -eo rss=,comm= --sort=-rss | head -5
]], view = function(ctx, out)
  local used, total = out:match("(%d+) (%d+)")
  local top = {}
  for rss, name in out:gmatch("\n *(%d+) ([^\n]+)") do
    top[#top + 1] = { text = name, value = tonumber(rss), label = ("%d MB"):format(rss / 1024) }
  end
  return { kind = "column",
    { kind = "bars", max = tonumber(total), items = {
      { text = "Used", value = tonumber(used), label = ("%.0f%%"):format(100 * used / total) } } },
    { kind = "section", title = "Top processes", { kind = "bars", items = top } } }
end }
```

`view` is first called when there is output. If the command fails, the panel keeps
its last numbers under the error. Without `every` it runs once, each time the
panel loads. Run it in the shell yourself first to see what it prints.

## Elements

Each is a table with a `kind`. `tone` is `normal`, `dim`, `accent`, `success`,
`warning` or `error`; there are no other colors.

| Kind | Fields |
|---|---|
| `column`, `row` | the elements inside, as a list |
| `section` | `title`, and the elements inside |
| `split` | two elements: a narrow left side and the rest (stacked under 48 columns) |
| `bars` | a bar chart, one line per item: `items` of `{ text, value, label, tone }`, `max` (what fills a bar; the largest value if left out), `current` (the picked item's number; it is drawn brighter), `on_press(i, item)` |
| `text` | `text`, `tone`, `strong`, `truncate` (cut it to one line) |
| `meter` | one short bar inside a `row`: `value` from 0 to 1, `label`, `tone` |
| `badge` | `text`, `tone` |
| `button` | `label`, `primary`, `on_press` |
| `tabs` | `names`, `current`, `on_select(i)` |
| `list` | `items` of `{ text, detail, tone, depth, badges, on_press }`, `empty`, `truncate` (cut each item to one line) |
| `checklist` | `items` of `{ text, state }`, state `todo`, `active` or `done` |
| `code`, `markdown` | `text` |
| `divider`, `hints` | nothing; `text` |
