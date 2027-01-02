local elements = require("bone.elements")
local inline = require("bone.inline")

local KEEP_SECONDS = 7 * 24 * 60 * 60
local RUN_TIMEOUT = 30000
local PHONE = bone.api_info().os == "android"
local FASTEST = PHONE and 10 or 1
local NARROW, WIDE = 48, 72
local PAST = 120
local LOOK_AGAIN = 1000

local function across(spec) return spec.dock == "top" or spec.dock == "bottom" end

local function load_view(dir, chat)
  assert(type(chat) == "string" and chat ~= "", "ui.lua must pass this chat's ID to bone.show")
  local chunk, err = loadfile(dir .. "/view.lua")
  if not chunk then error(err .. " (this is Lua 5.1: no //, & or goto; use math.floor)", 0) end
  local spec = chunk()
  assert(type(spec) == "table" and type(spec.view) == "function",
    "view.lua must return { title = ..., view = function() ... end }")
  assert(spec.try == nil or type(spec.try) == "table", "try must be a list of names to press")
  assert(spec.run == nil or type(spec.run) == "string", "run must be a shell command")
  assert(spec.every == nil or type(spec.every) == "number", "every must be a number of seconds")
  assert(spec.run or not spec.every, "every needs run, the shell command to repeat; leave it out if nothing changes")
  if spec.inline then
    spec.size = spec.size or WIDE
  elseif across(spec) then
    spec.size = spec.size or 16
  end
  spec.columns = across(spec) and WIDE or spec.size
  return spec
end

local function refuse_plain(el)
  if type(el) ~= "table" then return end
  local function refuse(value, where, instead)
    if type(value) == "string" or type(value) == "number" then
      error(("%s has %q on its own; write %s"):format(where, tostring(value), instead), 0)
    end
  end
  local kind = tostring(el.kind or "column")
  for _, child in ipairs(elements.children(el)) do
    refuse(child, "a " .. kind, '{ kind = "text", text = ... }')
    refuse_plain(child)
  end
  for _, item in ipairs(el.items or {}) do refuse(item, "items of a " .. kind, "{ text = ... }") end
  for _, row in ipairs(kind == "table" and el.rows or {}) do refuse(row, "rows of a table", "a list of cells") end
end

local function as_text(tree, size, st)
  refuse_plain(tree)
  local rows = {}
  for i, line in ipairs((elements.lines(tree, size, st or {}, false))) do
    local spans = {}
    for _, s in ipairs(type(line) == "table" and type(line[1]) ~= "string" and line or { line }) do
      local span = type(s) == "string" and s or s[1] or ""
      spans[#spans + 1] = s[2] == "Accent" and span:gsub("^ (.*%S.*) $", "[%1]") or span
    end
    rows[i] = table.concat(spans):gsub("%s+$", "")
  end
  local text = table.concat(rows, "\n")
  local unknown = text:match("unknown element [^\n]*")
  if unknown then
    local kinds = {}
    for kind in pairs(elements.kinds) do kinds[#kinds + 1] = kind end
    table.sort(kinds)
    error(unknown .. "; the kinds are " .. table.concat(kinds, ", "), 0)
  end
  return text
end

local function name_of(target)
  local el, i = target.el, target.i
  if el.kind == "table" then
    local first = type(i) == "number" and el.rows[i][1]
    return tostring(type(first) == "table" and first.text or first or el.columns[tonumber(tostring(i):match("%d+"))])
  end
  return tostring(i and (el.names and el.names[i] or (el.items or {})[i].text) or el.label or el.alt or "")
end

local function width_for(tree)
  local function breaks(text) return select(2, text:gsub("\n", "")) end
  local narrow = as_text(tree, NARROW)
  local cut = narrow:find("…", 1, true) or breaks(as_text(tree, WIDE)) < breaks(narrow)
  return cut and WIDE or NARROW
end

local function try(spec, output, past)
  local shown, st = {}, {}
  local ctx = { columns = spec.columns, rows = 40, focused = false, past = past }
  for _, name in ipairs(spec.try or {}) do
    name = tostring(name)
    local field, text = name:match("^(.-)%s*=%s*(.*)$")
    local found, starts, names = nil, nil, {}
    elements.lines(spec.view(ctx, output), spec.columns, st, false)
    for _, t in ipairs(st.targets) do
      local called = name_of(t)
      names[#names + 1] = called
      if t.fn and called == name then found = found or t.fn end
      if t.fn and called:sub(1, #name) == name then starts = starts or t.fn end
      if t.el.on_change and called == field then found = found or function() elements.change(t.el, text) end end
    end
    found = found or starts
    if not found then
      error("try: nothing to press is called " .. name .. "; there is " .. table.concat(names, ", "), 0)
    end
    found()
    shown[#shown + 1] = "\n\n--- after " .. name .. "\n" .. as_text(spec.view(ctx, output), spec.columns, st)
  end
  if #shown > 0 then return table.concat(shown) end
  elements.lines(spec.view(ctx, output), spec.columns, st, false)
  local first = st.targets[1]
  if not first then return "" end
  local name = name_of(first) .. (first.el.on_change and " = " .. tostring(first.el.value or "") or "")
  return ("\n\n--- not checked: nothing was pressed. Add try = { %q } to see what a press does"):format(name)
end

local function file(dir, name)
  for _, e in ipairs(bone.fs.list(dir) or {}) do
    if e.name == name then return e end
  end
  return {}
end

local function written(dir) return file(dir, "view.lua").modified end

local function failure(r, err)
  if err then return tostring(err) end
  if r.timed_out then return "run took longer than " .. RUN_TIMEOUT / 1000 .. " seconds" end
  if r.code ~= 0 then return ((r.stderr or ""):match("[^\r\n]+") or "no message") .. " (run exited " .. tostring(r.code) .. ")" end
end

return function(chat)
  local me = bone.plugin.current()
  local dir = PHONE and "~/.bone/plugins/" .. me.name or me.dir
  local temporary = me.name:find("^tmp%-") ~= nil
  local stamp = written(me.dir)
  inline.panels[me.name] = nil
  local ok, spec = pcall(load_view, me.dir, chat)
  local lasting = ok and spec.inline and not spec.run
  if temporary and not PHONE and not lasting and stamp and os.time() - stamp > KEEP_SECONDS then
    bone.fs.remove_tree(dir)
    return
  end
  bone.on("session/deleted", function(ev)
    if temporary and ev.session_id == chat then bone.fs.remove_tree(dir) end
  end)

  local reported
  local function report(text)
    if text == reported or written(dir) ~= stamp then return end
    reported = text
    bone.fs.write(dir .. "/panel.txt", text .. "\n")
  end
  if not ok then return PHONE or report("ERROR: " .. tostring(spec)) end

  local apps = bone.has_capability("gui.window_nodes")
  local kept = bone.plugin.carried("run") or {}
  local output, problem, ran_at, past = kept.output, kept.problem, kept.ran_at, kept.past or {}
  bone.plugin.carry("run", function()
    return { output = output, problem = problem, ran_at = ran_at, past = past }
  end)
  local running, waiting, seen, tried, panel
  local function look(ctx)
    if spec.run and not output then
      return { kind = "text", text = problem or "Reading…", tone = problem and "error" or "dim" }
    end
    ctx.past = past
    local tree = spec.view(ctx, output)
    if type(tree) ~= "table" then error("view must return an element", 0) end
    return problem and { kind = "column", { kind = "text", text = problem, tone = "error" }, tree } or tree
  end
  local function check(tree)
    seen = tree
    if PHONE then return true end
    if problem then return report("ERROR: " .. problem) end
    if spec.run and not output then return end
    local drawn, text = pcall(function()
      if not spec.size then
        spec.size = width_for(tree)
        spec.columns = spec.size
        if panel then bone.ui.panel.update(me.name, { size = spec.size }) end
      end
      local now = as_text(tree, spec.columns)
      if apps then elements.node(tree, { width = spec.columns * 8, height = 400 }, {}, false) end
      tried = tried or { pcall(function()
        local copy = load_view(me.dir, chat)
        copy.columns = spec.columns
        return try(copy, output, past)
      end) }
      if not tried[1] then error(tried[2], 0) end
      return now .. tried[2] .. (spec.inline
        and "\n\n--- to show it, put this on a line of its own in your answer:\n" .. dir or "")
    end)
    report(drawn and text or "ERROR: " .. tostring(text))
    return drawn
  end
  local function draw(ctx)
    if across(spec) and ctx.columns > 0 and ctx.columns ~= spec.columns then
      spec.columns, seen, tried = ctx.columns, nil, nil
    end
    local drawn, tree = pcall(look, ctx)
    if not drawn then
      if not PHONE then report("ERROR: " .. tostring(tree)) end
      return { kind = "text", text = tostring(tree), tone = "error" }, false
    end
    return tree, tree == seen or check(tree)
  end
  local function first() return draw({ columns = spec.columns or NARROW, rows = 40, focused = false }) end

  local function answers()
    local found = {}
    for _, item in ipairs(bone.chat.items({ kind = "assistant" })) do
      if item.text:find(me.name, 1, true) then found[#found + 1] = item.index end
    end
    return found
  end
  local function redraw()
    for _, index in ipairs(answers()) do bone.chat.redraw(index) end
  end
  local function in_view(index)
    local view = bone.chat.view()
    return view.first ~= nil and index >= view.first and index <= view.last
  end

  local function run()
    if running then return end
    running = true
    bone.system(spec.run, { timeout = RUN_TIMEOUT }, function(r, err)
      running, ran_at = false, bone.now()
      problem = failure(r, err)
      if not problem then
        output = r.stdout or ""
        past[#past + 1] = output
        if #past > PAST then table.remove(past, 1) end
      end
      first()
      if spec.inline then redraw() end
      if bone.gui then bone.gui.invalidate() end
    end)
  end
  local function run_in(ms)
    waiting = true
    bone.defer(ms, function()
      waiting = false
      if not spec.inline then return run() end
      local found = answers()
      for _, index in ipairs(found) do
        if in_view(index) then return run() end
      end
      if #found > 0 then run_in(LOOK_AGAIN) end
    end)
  end
  local function keep_running()
    if not ran_at then return run() end
    if not spec.every or running or waiting then return end
    if PHONE and bone.gui.window_info().focused == false then return end
    run_in(math.max(0, ran_at + math.max(FASTEST, spec.every) * 1000 - bone.now()))
  end

  if output then
    first()
  elseif spec.run then
    if not PHONE then run() end
  else
    local _, good = first()
    if not good then return end
  end

  if spec.inline then
    local keyboard
    local st = { field_id = "inline:" .. me.name }
    function st.redraw()
      if keyboard and st.typing then keyboard:focus() end
      redraw()
    end
    local function focused() return keyboard ~= nil and bone.ui.panel.focused() == me.name end
    local function content(size)
      if spec.run then keep_running() end
      local tree = draw({ columns = size, rows = 40, focused = focused() })
      return spec.title and { kind = "column", { kind = "text", text = spec.title, strong = true }, tree } or tree
    end
    inline.panels[me.name] = {
      st = st,
      lines = function(width)
        local size = math.min(width, spec.size)
        return (elements.lines(content(size), size, st, focused()))
      end,
      takes_keys = function()
        for _, t in ipairs(st.targets or {}) do
          if t.el.on_change then return #answers() > 0 end
        end
        return false
      end,
      node = function(width)
        local ctx = { width = math.min(width or math.huge, spec.size * 8), height = 400 }
        return { direction = "column", width = ctx.width, max_width = "100%",
          elements.node(content(math.floor(ctx.width / 8)), ctx, st, false) }
      end,
    }
    if not apps then
      keyboard = bone.ui.panel.open({ id = me.name, dock = "bottom", size = "auto", lines = {},
        on_key = function(key)
          local typing = st.typing
          if not elements.key(st, key) then return false end
          if typing and not st.typing then bone.ui.panel.focus(nil) end
          redraw()
          return true
        end })
      elements.keep("panel:" .. me.name, st)
      local had = false
      bone.on("focus/changed", function(ev)
        local has = ev.panel == me.name
        if has == had then return end
        had = has
        redraw()
        local found = answers()
        local index = found[#found]
        if has and index and not in_view(index) then
          bone.chat.scroll_to(index, "center")
        end
      end)
    end
    bone.on("chat/shown", redraw)
    return redraw()
  end

  local name = spec.title or me.name
  local hidden = bone.plugin.carried("hidden")
  if hidden == nil then hidden = (file(me.dir, "hidden.txt").size or 0) > 0 end
  bone.plugin.carry("hidden", function() return hidden end)
  local chip, body, tree

  local function here() return (bone.chat.session() or {}).session_id == chat end
  local function follow()
    if not panel:is_open() then return end
    if here() and not hidden then panel:show() else panel:hide() end
    if chip then
      if here() and hidden then chip:show() else chip:hide() end
    end
  end
  local function set_hidden(now)
    hidden = now
    bone.fs.write(dir .. "/hidden.txt", now and "hidden\n" or "")
  end
  local function hide()
    set_hidden(true)
    bone.defer(0, follow)
  end
  local function reopen()
    set_hidden(false)
    bone.defer(0, function()
      follow()
      panel:focus()
    end)
  end
  local function remove()
    if temporary then assert(bone.fs.remove_tree(dir)) end
    bone.defer(0, function() panel:close() end)
  end

  local button = { kind = "row", { kind = "button", label = name, on_press = reopen } }
  if apps then
    local st = {}
    bone.gui.slots.add("composer.above", { id = me.name, node = function(ctx)
      if hidden and here() and panel:is_open() then
        return { padding = { 0, 0, 8, 0 }, elements.node(button, ctx, st, false) }
      end
    end })
  else
    chip = bone.ui.panel.open({ id = me.name .. "-hidden", dock = "bottom", hidden = true,
      view = function() return button end })
  end

  local head = { kind = "row",
    { kind = "text", text = PHONE and "" or name, strong = true, truncate = true },
    { kind = "button", label = "−", on_press = hide },
    { kind = "button", label = "×", on_press = remove } }
  local opts = {
    id = me.name,
    dock = spec.dock or "right",
    size = spec.size or NARROW,
    title = PHONE and name or nil,
    hidden = true,
    on_key = function(key)
      if key == "q" then hide() end
      return key == "q"
    end,
  }
  if spec.node and apps then
    local st = {}
    opts.node = function(ctx)
      if spec.run then keep_running() end
      return { direction = "column", grow = 1, gap = 8,
        { shrink = 0, elements.node(head, ctx, st, false) }, spec.node(ctx, output) }
    end
  else
    opts.view = function(ctx)
      if spec.run then keep_running() end
      local new = draw(ctx)
      if new ~= body then
        body = new
        tree = { kind = "column", head, new }
      end
      return tree
    end
  end
  panel = bone.ui.panel.open(opts)

  bone.on("chat/shown", follow)
  follow()
end
