local M = {}

local MARK = { ok = { "✓ ", "DiffAdd" }, warn = { "! ", "WarningMsg" }, error = { "✗ ", "ErrorMsg" },
  skip = { "· ", "Dim" } }

local CLI_LOGIN = { claude_code = "Claude CLI login" }

local function core_items(items)
  local login
  for _, it in ipairs(items) do
    local kind = it.name == "reachable" and tostring(it.message):match("^not checked: the (%S+) provider is Lua")
    login = login or (kind and CLI_LOGIN[kind])
  end
  local out = {}
  for i, it in ipairs(items) do
    out[i] = it
    if login and it.name == "api key" and it.status == "warn" then
      out[i] = { name = it.name, status = "skip", message = "not needed (" .. login .. ")" }
    end
  end
  return out
end

local function health_lines(title, items, out)
  out[#out + 1] = { { title, "Accent" } }
  for _, it in ipairs(items) do
    local m = MARK[it.status] or MARK.warn
    if it.status == "ok" and tostring(it.message):find("^not checked") then m = MARK.skip end
    local rows = {}
    for line in (tostring(it.message) .. "\n"):gmatch("(.-)\n") do
      rows[#rows + 1] = line
    end
    out[#out + 1] = { m, { it.name .. ": ", "Normal" }, { rows[1] or "", "Dim" } }
    for i = 2, #rows do
      out[#out + 1] = { { "    " .. rows[i], "Dim" } }
    end
  end
  out[#out + 1] = {}
end

function M.setup(opts)
  opts = opts or {}
  if opts.show_reasoning ~= nil then
    bone.o.show_reasoning = opts.show_reasoning
  end
  if not opts.colorscheme then
    bone.colorscheme("black")
  else
    bone.colorscheme(opts.colorscheme)
  end
  require("bone.ui.views")
  require("bone.ui.turn_timing")
  require("bone.ui.statusline")
  require("bone.ui.tray")
  require("bone.ui.sessions")
  require("bone.ui.layout").setup(opts)
  function bone.ui.sessions()
    return require("bone.ui.sessions").open()
  end

  function bone.ui.help(topic)
    local help = require("bone.help")
    if topic and topic:match("%S") then
      return help.topic(topic)
    end
    return help.open()
  end

  function bone.ui.suggestions(ctx)
    local name_w, desc_w = 0, 0
    for _, it in ipairs(ctx.items) do
      name_w = math.max(name_w, bone.text.width(it.name) + 1)
      desc_w = math.max(desc_w, bone.text.width(it.desc))
    end
    local lines = {}
    for i, it in ipairs(ctx.items) do
      local hl = i == ctx.selected and "Selection" or "InputBackground"
      local prefix = "  "
      local name = ctx.argument and it.name or "/" .. it.name
      local name_text = prefix .. name
      local used = bone.text.width(prefix) + name_w + 1 + desc_w
      lines[i] = {
        { name_text .. string.rep(" ", name_w + 1 - bone.text.width(name)), hl },
        { it.desc .. string.rep(" ", desc_w - bone.text.width(it.desc)), hl },
        { string.rep(" ", math.max(0, ctx.width - used)), hl },
      }
    end
    return lines
  end

  function bone.ui.health()
    local mine = bone.api.health()
    for _, it in ipairs(bone._run_health()) do
      mine[#mine + 1] = it
    end
    local lines = {}
    health_lines(bone.api_info().side:upper(), mine, lines)
    local waiting = { unpack(lines) }
    waiting[#waiting + 1] = { { "Core: checking…", "Dim" } }
    local pager = bone.ui.pager(waiting, { title = "Health" })
    bone.request("health/check", {}, function(core, err)
      local all = { unpack(lines) }
      if err then
        health_lines("Core", { { name = "core", status = "error", message = err } }, all)
      else
        health_lines("Core", core_items(core or {}), all)
      end
      pager:set(all)
    end)
  end
  return M
end

return M
