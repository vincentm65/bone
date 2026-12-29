# Show the user a live panel

A panel beside one chat: a chart, breakdown, comparison, progress or a list to
click through. It is a small plugin of two files. `view.lua` says what it shows,
and `ui.lua` is one line with the chat's ID, which the system prompt gives you.
The panel opens by itself in every open bone window, in that chat only.

```bash
p=~/.bone/plugins/tmp-disk-use; mkdir -p $p; rm -f $p/panel.txt
cat > $p/view.lua <<'LUA'
local folders = {
  { "projects", 212, { { "bone3", 96 }, { "site", 41 } } },
  { "videos", 140, { { "talks", 120 }, { "clips", 20 } } },
}
local picked, tree = 1, nil

local function bar(n, most, tone)
  return { kind = "meter", value = n / most, label = ("%4d GB"):format(n), tone = tone }
end

local function build()
  local all = { kind = "section", title = "Folders" }
  for i, f in ipairs(folders) do
    all[#all + 1] = { kind = "row", bar(f[2], folders[1][2], i == picked and "accent" or "dim"),
      { kind = "button", label = f[1], primary = i == picked, on_press = function() picked, tree = i, nil end } }
  end
  local f = folders[picked]
  local inside = { kind = "section", title = "Inside " .. f[1] }
  for _, s in ipairs(f[3]) do
    inside[#inside + 1] = { kind = "row", bar(s[2], f[2], "success"), { kind = "text", text = s[1], truncate = true } }
  end
  return { kind = "column", all, inside }
end

return { title = "Disk use", size = 48, view = function()
  tree = tree or build()
  return tree
end }
LUA
echo 'require("bone.show")("CHAT-ID")' > $p/ui.lua
sleep 2; cat $p/panel.txt
```

`panel.txt` is the panel as text, or `ERROR:` and what went wrong. Read it: fix
errors, cut-off names and wrapped rows, then write `view.lua` again to replace
the panel. Do not tell the user it is up until it reads right. If the file is
not there, no bone window is open.

Name the folder `tmp-` and what the panel shows (a-z, 0-9 and -). All chats share
these names. With `$BONE_CONFIG_DIR` set, the plugins folder is in there.

The top row is added for you: the title, then − (or `q`) to hide the panel, which
leaves a small button with the title by the message box that opens it again, and
× to delete it. A panel also deletes itself 7 days after `view.lua` was last
written, and when its chat is deleted.

## The view

- Collect the real numbers first and write them into the file as Lua tables.
- `view` runs on every frame, so it must be quick: build the tree once and
  build it again only when something changes, as above. Never loop or wait in it.
- Return `title`, `view`, and if needed `size` (columns, default 48; up to 72 for long rows) and `dock`
  (`"right"`, `"left"`, `"top"`, `"bottom"`).
- Put bars first in a row and names after them, and pad the numbers in the labels
  to one width (`%4d`), so both line up.
- Keep it under about 35 lines: show the top 10 and add up the rest. In a longer
  panel, what a click changes can be off the screen.
- For numbers over time, use one bar per day or week, oldest first.

For anything the elements cannot do, return `node = function(ctx)` next to
`view`: the desktop app draws its nodes (`customizing/customizing-gui.md`), and
the terminal still draws `view`.

## Elements

Each is a table with a `kind`. `tone` is `normal`, `dim`, `accent`, `success`,
`warning` or `error`; there are no other colors.

| Kind | Fields |
|---|---|
| `column`, `row` | the elements inside, as a list |
| `section` | `title`, and the elements inside |
| `split` | two elements: a narrow left side and the rest (stacked under 48 columns) |
| `text` | `text`, `tone`, `strong`, `truncate` |
| `meter` | a bar: `value` from 0 to 1, `label`, `tone` |
| `badge` | `text`, `tone` |
| `button` | `label`, `primary`, `on_press` |
| `tabs` | `names`, `current`, `on_select(i)` |
| `list` | `items` of `{ text, detail, tone, depth, badges, on_press }`, `empty` |
| `checklist` | `items` of `{ text, state }`, state `todo`, `active` or `done` |
| `code`, `markdown` | `text` |
| `divider`, `hints` | nothing; `text` |
