local E = require("bone.elements")
local side = bone.api_info().side

bone.hl.set("ConfDefault", { link = "Success", bold = true, default = true })
eq(bone.hl.get("ConfDefault").fg, bone.hl.get("Success").fg, "a default follows its link")
bone.colorscheme("black")
eq(bone.hl.get("ConfDefault").fg, bone.hl.get("Success").fg, "and keeps following it")
bone.hl.set("ConfDefault", { fg = "#123456" })
eq(bone.hl.get("ConfDefault").fg, "#123456", "a group set the usual way wins over a default")
bone.hl.reset()
eq(bone.hl.get("ConfDefault").bold, true, "a reset keeps the defaults")
bone.colorscheme("black")

local pressed, picked = {}, nil
local function tree()
  return {
    kind = "column",
    { kind = "tabs", names = { "One", "Two" }, current = picked or 1, on_select = function(i) picked = i end },
    { kind = "section", title = "Things",
      { kind = "checklist", items = {
        { text = "first", state = "done" }, { text = "second", state = "active" },
      }, on_press = function(i) pressed[#pressed + 1] = "check" .. i end },
      { kind = "list", items = { { text = "a", detail = "x", on = true }, { text = "b" } },
        on_press = function(i) pressed[#pressed + 1] = "list" .. i end },
    },
    { kind = "row", { kind = "badge", text = "new" }, { kind = "meter", value = 0.5, label = "half" },
      { kind = "button", label = "Go", on_press = function() pressed[#pressed + 1] = "go" end } },
    { kind = "diff", rows = { { sign = "+", text = "added" }, { separator = true }, { sign = "-", text = "gone" } } },
    { kind = "field", label = "Name", value = "", empty = "none" },
    { kind = "code", text = "x = 1" },
    { kind = "image", path = "photo.png", alt = "a photo", detail = "PNG · 1920×1200" },
    { kind = "divider" }, { kind = "spinner" }, { kind = "hints", text = "↑↓ move · enter press" },
  }
end

local st = {}
local lines = E.lines(tree(), 30, st, true)
eq(#st.targets, 7, "two tabs, two checks, two entries and a button are targets")
local text = {}
for _, l in ipairs(lines) do
  local row = {}
  for _, s in ipairs(l) do row[#row + 1] = type(s) == "table" and (s[1] or "") or s end
  text[#text + 1] = table.concat(row)
end
text = table.concat(text, "\n")
eq(text:find("✓ first", 1, true) ~= nil, true, "a done check")
eq(text:find("[\194\160Go\194\160]", 1, true) ~= nil, true, "a button (never broken across lines)")
eq(text:find("Name: none", 1, true) ~= nil, true, "an empty field")
eq(text:find("□ a photo", 1, true) ~= nil, true, "a picture, in words")
if side == "gui" then
  local node = E.node(tree(), { width = 300, height = 400 }, {}, true)
  eq(type(node), "table", "a node")
end

eq(E.key(st, "right"), true, "right on a tab")
eq(picked, 2, "picks the next tab")
E.lines(tree(), 30, st, true)
for _ = 1, 2 do E.key(st, "down") end
eq(E.key(st, "enter"), true, "enter")
eq(pressed[1], "check2", "presses the target the cursor is on")
for _ = 1, 9 do E.key(st, "down") end
E.key(st, "space")
eq(pressed[2], "go", "the cursor stops at the last target")
eq(E.key({ targets = {} }, "down"), false, "a view with no targets leaves the keys")

local function flat_text(lines)
  local all = {}
  for _, l in ipairs(lines) do
    for _, s in ipairs(l) do all[#all + 1] = type(s) == "table" and (s[1] or "") or s end
  end
  return table.concat(all)
end

local function picture(on_press)
  return { kind = "image", path = "photo.png", alt = "a photo", detail = "PNG · 1920×1200",
    on_press = on_press }
end
local pressed2 = {}
local ist = {}
local ilines = E.lines(picture(function() pressed2[#pressed2 + 1] = "picture" end), 40, ist, true)
local one = {}
for _, s in ipairs(ilines[1] or {}) do one[#one + 1] = type(s) == "table" and (s[1] or "") or s end
one = table.concat(one)
one = one:match("^%s*(.-)%s*$") or one
eq(one, "□ a photo  PNG · 1920×1200", "the fallback line")
eq(#ist.targets, 1, "a picture that can be pressed is a target")
if side == "gui" then
  local node = E.node(picture(nil), { width = 300, height = 400 }, {}, true)
  eq(node.image ~= nil and node.image.path == "photo.png", true, "the desktop draws the picture")
end

local sel, folded = 2, nil
local function picker()
  return { kind = "split",
    { kind = "list", selected = sel, on_select = function(i) sel = i end,
      on_key = function(key, i) if key == "left" then folded = i return true end end,
      items = { { text = "one" }, { text = "two", depth = 1, badges = { { text = "new" } } }, { text = "three" } } },
    { kind = "column", { kind = "text", text = "a long detail that does not fit", truncate = true },
      { kind = "markdown", text = "# Title\n\nsome *text*" } },
  }
end
local ps = {}
local plines = E.lines(picker(), 60, ps, true)
eq(ps.cursor, 2, "the cursor starts on the selection")
E.key(ps, "down")
eq(sel, 3, "moving selects")
E.lines(picker(), 60, ps, true)
eq(E.key(ps, "left"), true, "the list's keys")
eq(folded, 3, "with the entry the cursor is on")
eq(#plines >= 3, true, "two columns")
local narrow = E.lines({ kind = "text", text = "a long detail that does not fit", truncate = true }, 10, {}, true)
eq(#narrow, 1, "a truncated text keeps to one line")
local cut = E.lines({ kind = "list", truncate = true, items = { { text = "a long entry that does not fit" } } }, 10, {}, true)
eq(#cut, 1, "and so does each entry of a truncated list")

local kept = flat_text(E.lines({ kind = "list", truncate = true,
  items = { { text = "a long entry that does not fit", detail = "a.rs:1" } } }, 20, {}, true))
eq(kept:find("a.rs:1", 1, true) ~= nil, true, "which keeps its detail")
local shared = flat_text(E.lines({ kind = "list", truncate = true,
  items = { { text = "src/main.rs:120", detail = "a long detail that takes more than the whole line" } } }, 40, {}, true))
eq(shared:find("src/main.rs:120  a long", 1, true) ~= nil, true, "and a long detail leaves the text its half")

local inner
local function folds()
  return { kind = "list", items = { { text = "one", more = function()
    return { kind = "button", label = "In", on_press = function() inner = true end } end }, { text = "two" } } }
end
local mst = {}
eq(#E.lines(folds(), 30, mst, false), 2, "an entry with more is closed")
mst.targets[1].fn()
local open = E.lines(folds(), 30, mst, false)
eq(#open, 3, "a press opens it under the entry")
eq(flat_text({ open[2] }):find("In", 1, true) ~= nil, true, "with what is inside")
mst.targets[2].fn()
eq(inner, true, "which can be pressed too")
if side == "gui" then eq(#E.node(folds(), { width = 300, height = 300 }, mst, false), 3, "as nodes") end
mst.targets[1].fn()
eq(#E.lines(folds(), 30, mst, false), 2, "and a second press closes it")

local bar
local function bars(max)
  return { kind = "bars", max = max, current = 1, on_press = function(i, it) bar = i .. it.text end,
    items = { { text = "alpha", value = 10 }, { text = "b", value = 5, label = "five" }, { text = "c", value = 0 } } }
end
local function flat(lines)
  local rows = {}
  for i, l in ipairs(lines) do
    rows[i] = ""
    for _, s in ipairs(l) do rows[i] = rows[i] .. (type(s) == "table" and s[1] or s) end
  end
  return rows
end
local bst = {}
local chart = flat(E.lines(bars(), 30, bst, false))
eq(chart[1], "alpha " .. ("█"):rep(19) .. "   10", "the largest value fills its bar")
eq(chart[2], "b     " .. ("█"):rep(9) .. "▌" .. (" "):rep(10) .. "five", "the others are drawn to scale")
eq(chart[3], "c" .. (" "):rep(28) .. "0", "nothing has no bar")
bst.targets[2].fn()
eq(bar, "2b", "a bar can be pressed")
eq(select(2, flat(E.lines(bars(40), 30, {}, false))[1]:gsub("█", "")), 4, "max sets what fills a bar")
if side == "gui" then eq(#E.node(bars(), { width = 300, height = 300 }, {}, false), 3, "a bar chart as nodes") end
if side == "gui" then eq(type(E.node(picker(), { width = 400, height = 300 }, {}, true)), "table", "as nodes") end

local price, query, row = 400000, "", nil
local function form()
  return { kind = "column",
    { kind = "field", label = "Price", value = price, on_change = function(n) price = n end },
    { kind = "field", label = "Search", value = query, on_change = function(s) query = s end },
    { kind = "button", label = "Go", on_press = function() end } }
end
local fst = {}
local function draw_form() return table.concat(flat(E.lines(form(), 30, fst, true)), "\n") end
eq(draw_form():find("Price: 400,000", 1, true) ~= nil, true, "a number is grouped")
E.key(fst, "enter")
E.key(fst, "5")
eq(price, 4000005, "typing changes the value, as a number")
eq(draw_form():find("Price: 4000005▏", 1, true) ~= nil, true, "and shows where it goes")
E.key(fst, "ctrl+u")
eq(price, 4000005, "an empty number is not passed on")
E.key(fst, "tab")
draw_form()
for _, key in ipairs({ "q", "space", "j" }) do eq(E.key(fst, key), true, "a letter is typed") end
eq(query, "q j", "tab goes on to the next field")
E.key(fst, "enter")
eq(E.key(fst, "q"), false, "after enter the letters are keys again")
eq(draw_form():find("▏", 1, true), nil, "and the caret is gone")
if side == "gui" then eq(type(E.node(form(), { width = 300, height = 300 }, {}, true)), "table", "a form as nodes") end

local function sheet()
  return { kind = "table", columns = { "Crate", "Lines" }, current = 2, on_press = function(i) row = i end,
    rows = { { "core", 900 }, { "gui", 92496 }, { "ui", { value = 40, text = "forty", tone = "warning" } } } }
end
local tst = {}
local grid = flat(E.lines(sheet(), 40, tst, false))
eq(grid[1], "Crate    Lines", "the names of the columns")
eq(grid[3], "gui     92,496", "numbers line up on the right")
tst.targets[2].fn()
grid = flat(E.lines(sheet(), 40, tst, false))
eq(grid[1], "Crate   Lines▾", "a press on a column sorts by it")
eq(grid[2]:match("%a+") .. grid[4]:match("%a+"), "guiui", "the largest number first")
tst.targets[3].fn()
eq(row, 2, "a row says which one it was before sorting")
tst.targets[2].fn()
eq(flat(E.lines(sheet(), 40, tst, false))[2]:match("%a+"), "ui", "a second press turns it around")
tst.targets[2].fn()
eq(flat(E.lines(sheet(), 40, tst, false))[2]:match("%a+"), "core", "a third goes back to the order given")
local mixed = flat(E.lines({ kind = "table", columns = { "Lines" }, rows = { { 5354 }, { 92496 } } }, 40, {}, false))
eq(mixed[2]:match("%S+"), "5,354", "numbers of one column look alike")
eq(bone.text.width(flat(E.lines(sheet(), 12, {}, false))[3]) <= 12, true, "a table fits a narrow panel")
if side == "gui" then eq(#E.node(sheet(), { width = 300, height = 300 }, {}, false), 4, "a table as nodes") end

local lines_of = { kind = "chart", height = 4, labels = { "May", "Jun", "Jul" },
  series = { { name = "Rust", values = { 0, 50, 100 } }, { name = "Lua", values = { 100, 100, 100 } } } }
local plot = flat(E.lines(lines_of, 24, {}, false))
eq(plot[1], "● Rust 100  ● Lua 100", "the lines have names and their last value")
eq(plot[2]:find("^100 ") ~= nil and plot[5]:find("^  0 ") ~= nil, true, "the scale")
eq(plot[2]:find(" ", 5, true), nil, "a flat line at the top fills the top row")
eq(plot[6], "    May     Jun      Jul", "names under the line")
local years = { kind = "chart", values = {}, labels = {} }
for i = 1, 31 do years.values[i], years.labels[i] = i, i - 1 end
local named = {}
for year in flat(E.lines(years, 50, {}, false))[9]:gmatch("%d+") do named[#named + 1] = tonumber(year) end
eq(named[#named], 30, "the last name is always there")
eq(named[2] - named[1], named[#named] - named[#named - 1], "and the names are evenly apart")
eq(#flat(E.lines({ kind = "chart", values = {} }, 20, {}, false)), 8, "a chart of nothing")
if side == "gui" then
  local node = E.node(lines_of, { width = 300, height = 300 }, {}, false)
  eq(#node[2].canvas.draw({ width = 300, height = 150, time = 0 }) > 6, true, "a chart as a drawing")
end

local room
local drawn = { kind = "draw", lines = function(width)
  room = width
  return { "plain", { "all dim", "dim" }, { "a ", { "b", "error" }, { "c", "ErrorMsg" }, "d" }, {}, ("x"):rep(50) }
end }
local art = E.lines(drawn, 20, {}, false)
eq(room, 20, "a drawing knows its width")
eq(#art, 5, "each line is one line")
eq(art[2][1][2], "Dim", "a line with a tone")
eq(flat(art)[3], "a bcd", "a line of parts")
eq(art[3][2][2] .. art[3][3][2] .. art[3][4][2], "ErrorMsgErrorMsgNormal", "tones, groups and plain text")
eq(bone.text.width(flat(art)[5]) <= 20, true, "a long line is cut")
eq(#E.lines({ kind = "draw", lines = "one\ntwo\n" }, 20, {}, false), 2, "one text is split into lines")
local nicer = { kind = "draw", node = function(ctx) return { text = "wide " .. ctx.width } end }
eq(flat(E.lines(nicer, 40, {}, false))[1], "drawn in the desktop app only", "nodes only, in the terminal")
if side == "gui" then
  local node = E.node(drawn, { width = 300, height = 300 }, {}, false)
  eq(#node, 5, "the desktop shows the same lines")
  eq(node[3].spans[2].hl, "ErrorMsg", "in the same colors")
  eq(E.node(nicer, { width = 300, height = 300 }, {}, false).text, "wide 300", "or the nodes made for it")
end

local p = bone.ui.panel.open({ id = "conf_view", dock = "right", size = 24, view = tree, focus = true })
eq(p:info() ~= nil, true, "a panel opens from a view")
if side == "gui" then
  local draw = bone.gui.panel_node("conf_view")
  eq(type(draw), "function", "and docks as nodes")
  eq(type(draw({ id = "conf_view", width = 200, height = 300, focused = true })), "table", "drawn as a node")
end
local gone = {}
for _, act in ipairs({ "hide", "close" }) do
  gone[act] = bone.ui.panel.open({ id = "conf_" .. act, dock = "top", size = 1, view = function()
    return { kind = "button", label = act, on_press = function() gone[act][act](gone[act]) end }
  end })
end
local w = bone.ui.popup({ view = tree, title = "Elements", width = 40 })
eq(bone.ui.is_open(w), true, "a window opens from a view")

return {
  function()
    eq(bone.ui.update(w, { view = function() return { kind = "text", text = "changed" } end }), true, "a new view")
    bone.ui.close(w)
    p:close()
    eq(bone.ui.panel.get("conf_view"), nil, "closed")
    if side == "tui" then
      for act, panel in pairs(gone) do
        local ev = { button = "left", action = "down", panel = "conf_" .. act, panel_line = 1, x = panel:info().col }
        eq(E.mouse(ev), true, "a click may " .. act .. " its own panel")
        eq(bone.ui.panel.focused() == ev.panel, false, "which then has no focus")
      end
      eq(gone.hide:info().hidden, true, "hidden by its button")
      eq(bone.ui.panel.get("conf_close"), nil, "closed by its button")
    end
    for _, panel in pairs(gone) do panel:close() end
  end,
}
