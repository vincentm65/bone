-- /theme: the colorschemes, previewed as the selection moves. Enter keeps one
-- (settings.json's tui.colorscheme), esc puts the old one back. Terminal only:
-- the desktop app has its own looks.

local M = {}

local OPTION = "colorscheme"

local function apply(name)
  local ok, e = pcall(bone.colorscheme, name)
  if not ok then
    local why = tostring(e):gsub("^runtime error: ", ""):gsub("\nstack traceback:.*$", "")
    bone.notify("theme " .. name .. " did not load: " .. why .. " · /theme to pick another", "error")
  end
  return ok
end

--- The tui.colorscheme option. Defined with the commands, before saved
--- settings apply, so the kept theme loads at start.
function M.define()
  if pcall(bone.o.info, OPTION) then return end
  bone.o.define(OPTION, bone.api.colors_name() or "black", {
    desc = "colorscheme (/theme previews them)",
    on_change = function(name) apply(name) end,
  })
end

--- Every colorscheme bone.colorscheme() can load, by name: your own, loaded
--- plugins', the library's and the built-in ones.
function M.names()
  local dirs = { bone.config_dir .. "/colors" }
  for _, p in ipairs(bone.plugin.list()) do
    if p.loaded and p.dir then dirs[#dirs + 1] = p.dir .. "/colors" end
  end
  local info = bone.library.info()
  if info.dir and info.active ~= "standard" and info.active ~= "bare" then
    dirs[#dirs + 1] = info.dir .. "/" .. info.active .. "/colors"
  end
  local seen, names = {}, {}
  local function add(name)
    if name and not seen[name] then
      seen[name] = true
      names[#names + 1] = name
    end
  end
  for _, dir in ipairs(dirs) do
    for _, e in ipairs(bone.fs.list(dir) or {}) do
      add(e.type ~= "dir" and e.name:match("^([^%.]+)%.lua$") or nil)
    end
  end
  add("black")
  add("graphite")
  add("ansi")
  table.sort(names)
  return names
end

--- Use `name` now and from now on.
function M.keep(name)
  if not apply(name) then return end
  M.define()
  bone.o[OPTION] = name
  bone.settings.set("tui." .. OPTION, name, function(_, err)
    if err then
      return bone.notify("theme " .. name .. " is on but was not saved: " .. tostring(err) .. " · /theme to try again",
        "error")
    end
    bone.notify("theme saved: " .. name .. " · /theme to change it")
  end)
end

function M.open()
  local names = M.names()
  local before = bone.api.colors_name() or "black"
  local sel, first, rows = 1, 1, #names
  for i, name in ipairs(names) do
    if name == before then sel = i end
  end
  local function preview(to)
    to = math.max(1, math.min(to, #names))
    if to ~= sel then
      sel = to
      apply(names[sel])
    end
  end

  local function render(ctx)
    local w = math.max(10, math.min(44, ctx.width))
    local inner = w - 4
    rows = math.max(1, math.min(#names, ctx.height - 4))
    first = math.max(1, math.min(first, #names - rows + 1))
    if sel < first then first = sel end
    if sel > first + rows - 1 then first = sel - rows + 1 end
    local body = {}
    for i = first, first + rows - 1 do
      local on = i == sel
      local text = (on and "› " or "  ") .. names[i] .. (names[i] == before and "  (current)" or "")
      text = bone.text.truncate(text, inner)
      body[#body + 1] = { { text .. string.rep(" ", inner - bone.text.width(text)), on and "Selection" or "Normal" } }
    end
    -- The exit hint stays when there is no room for the rest.
    local hint = "↑↓ preview · enter keep · esc cancel"
    if bone.text.width(hint) > inner then hint = "enter keep · esc cancel" end
    if bone.text.width(hint) > inner then hint = "esc cancel" end
    body[#body + 1] = { { hint, "Dim" } }
    return bone.ui.box(body, { title = ("theme %d/%d"):format(sel, #names), width = w })
  end

  local id
  local function on_key(k)
    if k == "up" or k == "ctrl+p" or k == "wheelup" then
      preview(sel - 1)
    elseif k == "down" or k == "ctrl+n" or k == "wheeldown" then
      preview(sel + 1)
    elseif k == "pageup" or k == "pagedown" then
      preview(sel + (k == "pageup" and -rows or rows))
    elseif k == "home" then
      preview(1)
    elseif k == "end" then
      preview(#names)
    elseif k == "enter" then
      bone.ui.close(id)
      M.keep(names[sel])
    elseif k == "esc" or k == "ctrl+c" then
      bone.ui.close(id)
      apply(before)
    else
      return false
    end
    return true
  end
  id = bone.ui.popup({ lines = render, on_key = on_key })
  return id
end

return M
