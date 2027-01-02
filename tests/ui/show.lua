local made = {}
local root = bone.config_dir .. "/plugins/"

local function plugin(name, chat, view)
  assert(bone.fs.write(root .. name .. "/view.lua", view))
  assert(bone.fs.write(root .. name .. "/ui.lua", ('require("bone.show")(%q)'):format(chat)))
  bone.plugin.load(name)
end

local function read(name)
  local f = assert(io.open(root .. name .. "/panel.txt"))
  local text = f:read("*a")
  f:close()
  return text
end

local function runs(name)
  local f = io.open(root .. name .. "/panel.txt")
  local text = f and f:read("*a") or ""
  if f then f:close() end
  return tonumber(text) or 0
end

local function counter(name, chat)
  plugin(name, chat, [[return { dock = "top", size = 3, every = 1, run = "echo x",
    view = function(ctx) return { kind = "text", text = tostring(#ctx.past) } end }]])
end

local function hidden(name) return bone.ui.panel.get(name):info().hidden end

for _, name in ipairs({ "good", "broken", "unknown", "tried", "lost", "typed", "unchecked", "long", "short", "past", "fails", "live", "clock", "inline", "inline-field" }) do
  bone.fs.mkdir(root .. "tmp-" .. name)
end
bone.request("session/create", {}, function(r) made.a = r.session_id end)
bone.request("session/create", {}, function(r) made.b = r.session_id end)

return {
  function()
    __wait = function() return made.a ~= nil and made.b ~= nil end
  end,
  function()
    bone.api.open_session(made.a)
    __wait = function() return (bone.chat.session() or {}).session_id == made.a end
  end,
  function()
    plugin("tmp-good", made.a, [[return { title = "Good", size = 24, view = function()
      return { kind = "text", text = "hello panel" }
    end }]])
    eq(read("tmp-good"), "hello panel\n", "the panel as text")
    eq(hidden("tmp-good"), false, "shown in its chat")

    plugin("tmp-broken", made.a, "return {")
    assert(read("tmp-broken"):find("^ERROR: .*view.lua:1:.*Lua 5.1"), "a syntax error is reported")
    eq(bone.ui.panel.get("tmp-broken"), nil, "and nothing opens")

    plugin("tmp-unknown", made.a, [[return { view = function() return { kind = "pie" } end }]])
    assert(read("tmp-unknown"):find("^ERROR: unknown element pie; the kinds are badge, button, chart, checklist, code, column, diff, divider, draw"), "so is an unknown element")

    local clicks = [[local picked = "none"
    return { try = { %q }, view = function() return { kind = "column",
      { kind = "list", items = { { text = "one" }, { text = "two" } },
        on_press = function(_, item) picked = item.text end },
      { kind = "text", text = "picked " .. picked } } end }]]
    plugin("tmp-tried", made.a, clicks:format("two"))
    local before, after = read("tmp-tried"):match("^(.*)\n\n%-%-%- after two\n(.*)$")
    assert(before and before:find("picked none", 1, true), "the panel as the user sees it")
    assert(after:find("picked two", 1, true), "and as it is after a press")
    plugin("tmp-lost", made.a, clicks:format("three"))
    eq(read("tmp-lost"), "ERROR: try: nothing to press is called three; there is one, two\n", "a name that is not there")

    plugin("tmp-typed", made.a, [[local find, tab = "", 1
    return { try = { "Search = qu", "Size", "Err" }, view = function() return { kind = "column",
      { kind = "field", label = "Search", value = find, on_change = function(s) find = s end },
      { kind = "text", text = "looking for " .. find },
      { kind = "table", columns = { "Name", "Size" }, rows = { { "small", 1 }, { "large", 2 } } },
      { kind = "tabs", names = { "All", "Errors" }, current = tab, on_select = function(i) tab = i end } } end }]])
    local typed = read("tmp-typed")
    assert(typed:find("looking for qu", 1, true), "try can type")
    assert(typed:find("after Size.*large.*small.*after Err"), "and sort a table")
    assert(typed:find("[All]  Errors", 1, true) and typed:find("All  [Errors]", 1, true), "the open tab is marked")

    plugin("tmp-unchecked", made.a, [[return { view = function()
      return { kind = "button", label = "Go", on_press = function() end } end }]])
    assert(read("tmp-unchecked"):find('not checked.*try = { "Go" }'), "a press nobody tried is pointed out")
    plugin("tmp-marks", made.a, [[return { view = function()
      return { kind = "list", items = { { text = "new", on = true }, { text = "old", on = false } } } end }]])
    eq(read("tmp-marks"), "● new\n  old\n", "an entry without a mark keeps its gap")
    local long = [[return { view = function() return { kind = "table", columns = { "Name" }, rows = { { %q } } } end }]]
    plugin("tmp-long", made.a, long:format(("x"):rep(60)))
    plugin("tmp-short", made.a, long:format("x"))
    assert(read("tmp-long"):find(("x"):rep(60), 1, true), "a panel is as wide as what it shows needs")
    eq(bone.ui.panel.get("tmp-long"):info().size, 72, "on the screen too")
    eq(bone.ui.panel.get("tmp-short"):info().size, 48, "and no wider")
    counter("tmp-past", made.a)
    plugin("tmp-across", made.a, [[return { dock = "bottom", view = function() return { kind = "table",
      columns = { "Program", "Memory" }, rows = { { "a-long-program-name", 123456 } } } end }]])
    assert(read("tmp-across"):find("a-long-program-name  123,456", 1, true), "a panel below the chat is not cut to its height")

    plugin("tmp-twins", made.a, [[local function sizes(a, b)
      return { kind = "table", columns = { "Name", "MB" }, rows = { { a, 1 }, { b, 2 } } } end
    return { try = { "MB" }, view = function() return { kind = "column", sizes("a1", "a2"), sizes("b1", "b2") } end }]])
    assert(read("tmp-twins"):find("after MB.*a2.*a1.*b1.*b2"), "tables with the same columns sort on their own")

    local plain = "return { view = function() return { kind = %q, %s } end }"
    plugin("tmp-plain-item", made.a, plain:format("list", 'items = { "one" }'))
    eq(read("tmp-plain-item"), 'ERROR: items of a list has "one" on its own; write { text = ... }\n', "a list item that is only text")
    plugin("tmp-plain-child", made.a, plain:format("column", '"one"'))
    eq(read("tmp-plain-child"), 'ERROR: a column has "one" on its own; write { kind = "text", text = ... }\n', "and a child that is")
    plugin("tmp-plain-row", made.a, plain:format("table", 'columns = { "Name" }, rows = { "one" }'))
    eq(read("tmp-plain-row"), 'ERROR: rows of a table has "one" on its own; write a list of cells\n', "and a row that is")

    plugin("my-board", made.a, [[return { view = function() return { kind = "text", text = "mine" } end }]])
    eq(read("my-board"), "mine\n", "a plugin of the user's own can show a panel")

    plugin("tmp-inline", made.a, [[local picked = "none"
    return { inline = true, title = "Sizes", try = { "two" }, view = function() return { kind = "column",
      { kind = "list", items = { { text = "one" }, { text = "two" } },
        on_press = function(_, item) picked = item.text end },
      { kind = "text", text = "picked " .. picked } } end }]])
    local path = read("tmp-inline"):match("on a line of its own in your answer:\n([^\n]*tmp%-inline)\n$")
    assert(path, "says how to show it")
    local at = require("bone.inline").at
    assert(at(path), "its path is found")
    assert(at("/home/John Smith/.bone/plugins/tmp-inline"), "with a space in it")
    assert(at("C:\\Users\\John Smith\\.bone\\plugins\\tmp-inline"), "and on Windows")
    eq(at("see ~/.bone/plugins/tmp-inline"), nil, "a sentence is not a path")
    local docked = bone.ui.panel.get("tmp-inline")
    eq(docked and docked:info().visible or false, false, "an inline panel does not dock")
    if not bone.has_capability("gui.window_nodes") then
      local function answer(text)
        local rows = bone.ui.views.assistant({ kind = "assistant", key = "e1", index = 1, text = text }, { width = 60 })
        local out = {}
        for i, row in ipairs(rows) do
          local parts = {}
          for _, s in ipairs(row) do parts[#parts + 1] = s[1] end
          out[i] = table.concat(parts)
        end
        return table.concat(out, "\n"), rows
      end
      local text, rows = answer("Before.\n" .. path .. "\nAfter.")
      assert(text:find("Before.*Sizes.*one.*two.*picked none.*After"), "it is drawn where its path stands")
      assert(not text:find("tmp-inline", 1, true), "in place of the path")
      for _, row in ipairs(rows) do
        if row.panel and row[#row][1]:find("two") then
          require("bone.elements").hit(row.panel.st, row.panel.line, 3)
        end
      end
      assert(answer(path):find("picked two", 1, true), "and takes a click")
      assert(answer("```\n~/.bone/plugins/tmp-inline\n```"):find("tmp-inline", 1, true), "a path in a code block stays text")
      assert(answer("see ~/.bone/plugins/tmp-inline"):find("tmp-inline", 1, true), "and so does one inside a sentence")
    end
    plugin("tmp-inline-field", made.a, [[local find = ""
    return { inline = true, try = { "Find = disk" }, view = function() return { kind = "column",
      { kind = "field", label = "Find", value = find, on_change = function(s) find = s end },
      { kind = "text", text = "looking for " .. find } } end }]])
    assert(read("tmp-inline-field"):find("after Find = disk.*looking for disk"), "a field works inline too")

    local fail = bone.api_info().os == "windows" and "[Console]::Error.WriteLine('no such disk'); exit 3"
      or "printf 'no such disk\\r\\n' >&2; exit 3"
    plugin("tmp-fails", made.a, ([[return { run = %q, view = function() end }]]):format(fail))
    __wait = function() return bone.fs.list(root .. "tmp-fails") and io.open(root .. "tmp-fails/panel.txt") ~= nil end
  end,
  function()
    eq(read("tmp-fails"), "ERROR: no such disk (run exited 3)\n", "a command that fails")
    counter("tmp-live", made.a)
    __wait = function() return runs("tmp-live") >= 2 and runs("tmp-past") >= 2 end
  end,
  function()
    bone.api.open_session(made.b)
    __wait = function() return hidden("tmp-good") and hidden("tmp-live") end
  end,
  function()
    made.ran = runs("tmp-live")
    made.started = bone.now()
    counter("tmp-clock", made.b)
    __wait = function() return runs("tmp-clock") >= 4 end
  end,
  function()
    assert(bone.now() - made.started >= 3000, "four runs a second apart take three seconds")
    assert(runs("tmp-live") <= made.ran + 1, "a hidden panel stops running its command")
    made.ran = runs("tmp-live")
    bone.api.open_session(made.a)
    __wait = function() return runs("tmp-live") > made.ran end
  end,
  function()
    bone.request("session/delete", { session_id = made.a }, function() end)
    __wait = function() return bone.fs.list(root .. "tmp-good") == nil and bone.fs.list(root .. "tmp-twins") == nil end
  end,
  function()
    eq(read("my-board"), "mine\n", "only a temporary panel is deleted with its chat")
  end,
}
