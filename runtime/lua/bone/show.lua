local elements = require("bone.elements")

local KEEP_SECONDS = 7 * 24 * 60 * 60
local PHONE = bone.api_info().os == "android"

local function load_view(dir, chat)
  assert(type(chat) == "string" and chat ~= "", "ui.lua must pass this chat's ID to bone.show")
  local spec = assert(loadfile(dir .. "/view.lua"))()
  assert(type(spec) == "table" and type(spec.view) == "function",
    "view.lua must return { title = ..., view = function() ... end }")
  spec.size = spec.size or 48
  local tree = spec.view({ columns = spec.size, rows = 40, focused = false })
  local rows = {}
  for i, line in ipairs((elements.lines(tree, spec.size, {}, false))) do
    local spans = {}
    for _, s in ipairs(type(line) == "table" and type(line[1]) ~= "string" and line or { line }) do
      spans[#spans + 1] = type(s) == "string" and s or s[1] or ""
    end
    rows[i] = table.concat(spans)
  end
  local text = table.concat(rows, "\n")
  local unknown = text:match("unknown element [^\n]*")
  if unknown then error(unknown, 0) end
  return spec, text
end

local function expired(dir)
  for _, e in ipairs(bone.fs.list(dir) or {}) do
    if e.name == "view.lua" and e.modified then return os.time() - e.modified > KEEP_SECONDS end
  end
  return false
end

return function(chat)
  local me = bone.plugin.current()
  local dir = PHONE and "~/.bone/plugins/" .. me.name or me.dir
  if not PHONE and expired(dir) then
    bone.fs.remove_tree(dir)
    return
  end
  bone.on("session/deleted", function(ev)
    if ev.session_id == chat then bone.fs.remove_tree(dir) end
  end)

  local ok, spec, text = pcall(load_view, me.dir, chat)
  if not PHONE then
    bone.fs.write(dir .. "/panel.txt", (ok and text or "ERROR: " .. tostring(spec)) .. "\n")
  end
  if not ok then return end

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
      return { direction = "column", grow = 1, gap = 8,
        { shrink = 0, elements.node(head, ctx, st, false) }, spec.node(ctx) }
    end
  else
    opts.view = function(ctx)
      local new = spec.view(ctx)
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
