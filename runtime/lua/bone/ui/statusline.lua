local function elapsed(secs)
  return bone.util.duration(secs)
end

local tokens = bone.util.tokens
local agents = require("bone.agents")

local function items_width(items)
  local w = 0
  for _, it in ipairs(items) do
    w = w + bone.strwidth(type(it) == "table" and (it[1] or it.text or "") or it)
  end
  return w
end

local usage = require("bone.usage")
local chats = require("bone.chats")

local made = {}
local function on_line(name, from)
  local bg = (bone.hl.get("StatusLine") or {}).bg
  if made[name] ~= tostring(bg) then
    made[name] = tostring(bg)
    bone.hl.set(name, { link = from, bg = bg, bold = true })
  end
  return name
end

local function blink()
  local t = bone.now() % 1200
  if bone.ui.refresh_in then bone.ui.refresh_in(t < 700 and 700 - t or 1200 - t) end
  return t < 700
end

local keylabel = require("bone.keylabel")

local hits = {}

local function doing()
  local tools = bone.chat.items({ kind = "tool", running = true })
  if #tools > 1 then return "running " .. #tools .. " tools" end
  if #tools == 1 and tools[1].name then return "running " .. bone.text.truncate(tools[1].name, 24) end
  return "thinking"
end

function bone.ui.statusline(ctx)
  local tui = not keylabel.is_gui()
  local sep = tui and " · " or " | "
  local clicks = {}
  local function clickable(item, command)
    if tui and bone.cmd.find(command) then clicks[item] = command end
    return item
  end
  local left = {}
  local s = ctx.session
  local session_id = s and s.session_id
  local total = usage.of(session_id)
  if total.model then
    left[#left + 1] = clickable({ require("bone.models").label(total.provider, total.model), "StatusLine" }, "model")
  end
  left[#left + 1] = clickable({ (tui and "ctx " or "curr ") .. tokens(total.curr), "StatusLineDim" }, "context")
  left[#left + 1] = clickable({ (tui and "session " or "total ") .. tokens(total.input + total.output), "StatusLineDim" }, "context")
  left[#left + 1] = clickable({ "cache " .. (total.input > 0 and string.format("%.0f%%", total.cached / total.input * 100) or "0%"), "StatusLineDim" }, "context")
  local spent = session_id and agents.top(session_id) == session_id and agents.spend(session_id) or 0
  if spent > 0 then
    left[#left + 1] = { "agents " .. tokens(spent), "StatusLineDim" }
  end
  local keep = {}
  if s and s.incognito then
    keep[#keep + 1] = { "◐ incognito", on_line("StatusLineIncognito", "Special") }
  end
  if session_id and chats.waiting(session_id) then
    keep[#keep + 1] = { "● waiting for you", blink() and on_line("StatusLineWaiting", "SessionWaiting") or "StatusLineDim" }
  elseif s and s.running then
    local spinner = ctx.spinner or ""
    local time = s.elapsed and (" " .. elapsed(s.elapsed)) or ""
    local text = spinner .. " " .. (tui and doing() or "thinking") .. time
    local stop = tui and not ctx.popup and not ctx.panel
    if stop and bone.strwidth(text) + #" . esc stop " > (ctx.width or 1) then
      text = spinner .. time
    end
    keep[#keep + 1] = { text, "StatusLine" }
    if stop then
      keep[#keep + 1] = { "esc stop", "StatusLineDim" }
    end
  end
  local other = chats.elsewhere()
  if other.waiting > 0 then
    local on = blink()
    keep[#keep + 1] = { "● " .. other.waiting .. (other.waiting == 1 and " chat waits" or " chats wait") .. " (ctrl+o)",
      on and on_line("StatusLineWaiting", "SessionWaiting") or "StatusLineDim" }
  end
  if other.unread > 0 then
    keep[#keep + 1] = { "● " .. other.unread .. " new", on_line("StatusLineUnread", "SessionUnread") }
  end

  local function joined(list)
    local out = {}
    for i, it in ipairs(list) do
      if i > 1 then
        out[#out + 1] = { sep, "StatusLineDim" }
      end
      out[#out + 1] = it
    end
    out[#out + 1] = " "
    return out
  end
  local function fits(extra)
    local n = #left + #extra
    return items_width(left) + items_width(extra) <= math.max((ctx.width or 1) - 3 * (n - 1) - 1, 1)
  end
  while #left > 1 and not fits(keep) do
    table.remove(left)
  end
  for _, it in ipairs(keep) do left[#left + 1] = it end
  while #left > 1 and not fits({}) do
    table.remove(left, 1)
  end
  local out = joined(left)
  hits = {}
  local col = 1
  for _, it in ipairs(out) do
    local w = items_width({ it })
    if clicks[it] then hits[#hits + 1] = { col, col + w - 1, clicks[it] } end
    col = col + w
  end
  local dir = tui and s and s.cwd and bone.util.short_dir(s.cwd)
  if dir and dir ~= "" and items_width(out) + 2 + bone.strwidth(dir) + 1 <= (ctx.width or 0) then
    table.insert(out, #out, "%=")
    table.insert(out, #out, { dir, "StatusLineDim" })
  end
  return out
end

bone.on("mouse", function(ev)
  if ev.region ~= "statusline" or ev.button ~= "left" or ev.action ~= "down"
      or bone.keymap.current() == "popup" then
    return
  end
  for _, hit in ipairs(hits) do
    if (ev.col or 0) >= hit[1] and ev.col <= hit[2] then
      bone.cmd(hit[3])
      return true
    end
  end
end)

function bone.ui.divider(ctx)
  return { { fill = "─", hl = "WinSeparator" } }
end
