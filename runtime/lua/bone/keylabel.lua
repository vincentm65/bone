-- OS-aware shortcut bindings and display labels.
-- On macOS, desktop app shortcuts use Cmd (super) and display with ⌘ ⌥ ⌃ ⇧.
-- On Windows, Super displays as Win; on Linux, Super displays as Super.
local M = {}

function M.os()
  if type(bone) == "table" and type(bone.api_info) == "function" then
    local info = bone.api_info()
    if type(info) == "table" and type(info.os) == "string" then return info.os end
  end
  return "linux"
end

function M.is_gui()
  if type(bone) == "table" then
    if type(bone.api_info) == "function" then
      local info = bone.api_info()
      if type(info) == "table" and info.side then return info.side == "gui" end
    end
    if type(bone.has_capability) == "function" then
      return bone.has_capability("gui.nodes")
    end
  end
  return false
end

-- Named desktop actions: { macos, other }.
local ACTIONS = {
  sessions     = { "super+o",       "ctrl+o" },
  new_chat     = { "super+n",       "ctrl+n" },
  tool_detail  = { "super+t",       "ctrl+t" },
  reasoning    = { "super+r",       "ctrl+r" },
  next_model   = { "super+shift+m", "alt+m" },
  archive_chat = { "super+shift+a", "ctrl+shift+a" },
  pin_chat     = { "super+t",       "ctrl+t" },
  rename_chat  = { "f2",            "f2" },
  undo         = { "super+z",       "ctrl+z" },
  redo         = { "super+shift+z", "ctrl+shift+z" },
  paste        = { "super+v",       "ctrl+v" },
  copy         = { "super+c",       "ctrl+c" },
  select_all   = { "super+a",       "ctrl+a" },
  delete_word  = { "alt+backspace", "alt+backspace" },
  quit         = { "super+q",       "alt+f4" },
  zoom_in      = { "super+=",       "ctrl+=" },
  zoom_out     = { "super+-",       "ctrl+-" },
  zoom_reset   = { "super+0",       "ctrl+0" },
  focus_next   = { "f6",            "f6" },
  focus_prev   = { "shift+f6",      "shift+f6" },
  interrupt    = { "ctrl+c",        "ctrl+c" },
  cancel       = { "esc",           "esc" },
  help         = { "f1",            "f1" },
}

--- Return the key spec to bind for a named action on `os_name` (defaults to current OS).
function M.binding(action, os_name)
  local pair = ACTIONS[action]
  if not pair then return action end
  local target = os_name or M.os()
  return target == "macos" and pair[1] or pair[2]
end

local KEY_NAMES = {
  esc = "Esc",
  escape = "Esc",
  enter = "Enter",
  ["return"] = "Enter",
  tab = "Tab",
  space = "Space",
  backspace = "Backspace",
  delete = "Delete",
  del = "Delete",
  home = "Home",
  ["end"] = "End",
  pageup = "PgUp",
  pagedown = "PgDn",
  up = "↑",
  down = "↓",
  left = "←",
  right = "→",
  wheel = "Wheel",
}

local function format_key_atom(atom, has_mod)
  local low = atom:lower()
  if KEY_NAMES[low] then return KEY_NAMES[low] end
  if low:match("^f%d%d?$") then return low:upper() end
  if #atom == 1 then
    if has_mod and atom:match("^%a$") then return atom:upper() end
    return atom
  end
  if atom:match("^%a") then
    return atom:sub(1, 1):upper() .. atom:sub(2)
  end
  return atom
end

local function format_one(spec, os_name, app_shortcut)
  if not spec or spec == "" then return "" end
  if spec == "↑↓" or spec == "←→" then return spec end

  local parts = {}
  local i, n = 1, #spec
  while i <= n do
    local plus = spec:find("+", i, true)
    if not plus then
      parts[#parts + 1] = spec:sub(i)
      break
    elseif plus == n then
      -- Trailing literal '+' (e.g. "ctrl++").
      parts[#parts + 1] = "+"
      break
    elseif plus == i then
      -- Leading literal '+'.
      parts[#parts + 1] = "+"
      i = plus + 1
    else
      parts[#parts + 1] = spec:sub(i, plus - 1)
      i = plus + 1
    end
  end

  if #parts == 1 then
    return format_key_atom(parts[1], false)
  end

  local key = parts[#parts]
  local mods = {}
  for idx = 1, #parts - 1 do
    mods[#mods + 1] = parts[idx]:lower()
  end

  if os_name == "macos" then
    local sym = {
      ctrl = app_shortcut and "⌘" or "⌃",
      control = app_shortcut and "⌘" or "⌃",
      alt = "⌥",
      option = "⌥",
      shift = "⇧",
      super = "⌘",
      cmd = "⌘",
      meta = "⌘",
    }
    local out = {}
    for _, m in ipairs(mods) do
      out[#out + 1] = sym[m] or format_key_atom(m, false)
    end
    out[#out + 1] = format_key_atom(key, true)
    return table.concat(out, "")
  end

  local super_name = os_name == "windows" and "Win" or "Super"
  local names = {
    ctrl = "Ctrl",
    control = "Ctrl",
    alt = "Alt",
    option = "Alt",
    shift = "Shift",
    super = super_name,
    cmd = super_name,
    meta = super_name,
  }
  local out = {}
  for _, m in ipairs(mods) do
    out[#out + 1] = names[m] or format_key_atom(m, false)
  end
  out[#out + 1] = format_key_atom(key, true)
  return table.concat(out, " ")
end

--- Format a key spec (or ` / `-separated alternatives) for display on the current OS.
--- `opts`: `{ os = "macos"|"windows"|"linux", app = boolean }`.
function M.format(spec, opts)
  if type(spec) ~= "string" or spec == "" then return "" end
  local os_name = (opts and opts.os) or M.os()
  local app_shortcut = opts and opts.app or false
  if spec:find(" / ", 1, true) then
    local formatted = {}
    for alt in (spec .. " / "):gmatch("(.-) / ") do
      formatted[#formatted + 1] = format_one(alt, os_name, app_shortcut)
    end
    return table.concat(formatted, " / ")
  end
  return format_one(spec, os_name, app_shortcut)
end

--- Format a named action (or raw key spec if unknown) for display on the current OS.
function M.for_action(action, opts)
  local os_name = (opts and opts.os) or M.os()
  local spec = M.binding(action, os_name)
  return M.format(spec, opts)
end

return M
