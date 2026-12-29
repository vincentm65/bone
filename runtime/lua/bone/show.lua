local elements = require("bone.elements")

local KEEP_SECONDS = 7 * 24 * 60 * 60
local RUN_TIMEOUT = 30000
local PHONE = bone.api_info().os == "android"
local FASTEST = PHONE and 10 or 1

local function load_view(dir, chat)
  assert(type(chat) == "string" and chat ~= "", "ui.lua must pass this chat's ID to bone.show")
  local spec = assert(loadfile(dir .. "/view.lua"))()
  assert(type(spec) == "table" and type(spec.view) == "function",
    "view.lua must return { title = ..., view = function() ... end }")
  assert(spec.try == nil or type(spec.try) == "table", "try must be a list of names to press")
  assert(spec.run == nil or type(spec.run) == "string", "run must be a shell command")
  assert(spec.every == nil or type(spec.every) == "number" and spec.run, "every is the seconds between runs of run")
  spec.size = spec.size or 48
  return spec
end

local function as_text(tree, size)
  local rows = {}
  for i, line in ipairs((elements.lines(tree, size, {}, false))) do
    local spans = {}
    for _, s in ipairs(type(line) == "table" and type(line[1]) ~= "string" and line or { line }) do
      spans[#spans + 1] = type(s) == "string" and s or s[1] or ""
    end
    rows[i] = table.concat(spans):gsub("%s+$", "")
  end
  local text = table.concat(rows, "\n")
  local unknown = text:match("unknown element [^\n]*")
  if unknown then error(unknown, 0) end
  return text
end

local function name_of(target)
  local el, i = target.el, target.i
  return tostring(i and (el.names and el.names[i] or (el.items or {})[i].text) or el.label or el.alt or "")
end

local function try(spec, output)
  local shown = {}
  for _, name in ipairs(spec.try or {}) do
    local ctx, st, found = { columns = spec.size, rows = 40, focused = false }, {}, nil
    elements.lines(spec.view(ctx, output), spec.size, st, false)
    for _, t in ipairs(st.targets) do
      if t.fn and name_of(t) == name then found = found or t end
    end
    if not found then error("try: nothing to press is called " .. tostring(name), 0) end
    found.fn()
    shown[#shown + 1] = "\n\n--- after pressing " .. name .. "\n" .. as_text(spec.view(ctx, output), spec.size)
  end
  return table.concat(shown)
end

local function written(dir)
  for _, e in ipairs(bone.fs.list(dir) or {}) do
    if e.name == "view.lua" then return e.modified end
  end
end

local function failure(r, err)
  if err then return tostring(err) end
  if r.timed_out then return "run took longer than " .. RUN_TIMEOUT / 1000 .. " seconds" end
  if r.code ~= 0 then return ((r.stderr or ""):match("[^\n]+") or "no message") .. " (run exited " .. tostring(r.code) .. ")" end
end

return function(chat)
  local me = bone.plugin.current()
  local dir = PHONE and "~/.bone/plugins/" .. me.name or me.dir
  local stamp = written(me.dir)
  if not PHONE and stamp and os.time() - stamp > KEEP_SECONDS then
    bone.fs.remove_tree(dir)
    return
  end
  bone.on("session/deleted", function(ev)
    if ev.session_id == chat then bone.fs.remove_tree(dir) end
  end)

  local reported
  local function report(text)
    if text == reported or written(dir) ~= stamp then return end
    reported = text
    bone.fs.write(dir .. "/panel.txt", text .. "\n")
  end
  local ok, spec = pcall(load_view, me.dir, chat)
  if not ok then return PHONE or report("ERROR: " .. tostring(spec)) end

  local output, problem, running, waiting, ran_at
  local seen, tried
  local function look(ctx)
    if spec.run and not output then
      return { kind = "text", text = problem or "Reading…", tone = problem and "error" or "dim" }
    end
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
      local now = as_text(tree, spec.size)
      tried = tried or { pcall(function() return try(load_view(me.dir, chat), output) end) }
      if not tried[1] then error(tried[2], 0) end
      return now .. tried[2]
    end)
    report(drawn and text or "ERROR: " .. tostring(text))
    return drawn
  end
  local function draw(ctx)
    local drawn, tree = pcall(look, ctx)
    if not drawn then
      if not PHONE then report("ERROR: " .. tostring(tree)) end
      return { kind = "text", text = tostring(tree), tone = "error" }, false
    end
    return tree, tree == seen or check(tree)
  end
  local function first() return draw({ columns = spec.size, rows = 40, focused = false }) end

  local function run()
    if running then return end
    running = true
    bone.system(spec.run, { timeout = RUN_TIMEOUT }, function(r, err)
      running, ran_at = false, bone.now()
      problem = failure(r, err)
      if not problem then output = r.stdout or "" end
      first()
      if bone.gui then bone.gui.invalidate() end
    end)
  end
  local function keep_running()
    if not ran_at then return run() end
    if not spec.every or running or waiting then return end
    if PHONE and bone.gui.window_info().focused == false then return end
    waiting = true
    bone.defer(math.max(0, ran_at + math.max(FASTEST, spec.every) * 1000 - bone.now()), function()
      waiting = false
      run()
    end)
  end

  if spec.run then
    if not PHONE then run() end
  else
    local _, good = first()
    if not good then return end
  end

  local apps = bone.has_capability("gui.window_nodes")
  local name = spec.title or me.name
  local hidden = bone.plugin.carried("hidden") or false
  bone.plugin.carry("hidden", function() return hidden end)
  local panel, chip, body, tree

  local function here() return (bone.chat.session() or {}).session_id == chat end
  local function follow()
    if not panel:is_open() then return end
    if here() and not hidden then panel:show() else panel:hide() end
    if chip then
      if here() and hidden then chip:show() else chip:hide() end
    end
  end
  local function hide()
    hidden = true
    bone.defer(0, follow)
  end
  local function reopen()
    hidden = false
    bone.defer(0, function()
      follow()
      panel:focus()
    end)
  end
  local function remove()
    assert(bone.fs.remove_tree(dir))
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
    size = spec.size,
    title = PHONE and name or nil,
    hidden = true,
    keys = { q = hide },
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
