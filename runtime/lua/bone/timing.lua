local M = {}
local kinds = { "user", "reasoning", "assistant", "tool", "notice" }

os.setlocale("", "time")
local probe = 1700003200
local marker = os.date("%p", probe)
local clock = marker ~= "" and os.date("%X", probe):find(marker, 1, true) and "%I:%M %p" or "%H:%M"

function M.finished(item, ctx)
  if not ctx or ctx.region ~= "chat" then return end
  if item.streaming or (item.kind == "tool" and item.done == false) then return end
  local data = bone.chat.item(item.index)
  local user = data and bone.chat.items({ turn = data.turn, kind = "user", first = 1 })[1]
  if not user or not user.duration_ms then return end
  local last = bone.chat.items({ turn = data.turn, kind = kinds, last = 1 })[1]
  if not last or last.index ~= item.index then return end
  local at = os.date(clock, math.floor((user.started_at + user.duration_ms) / 1000))
  if clock == "%I:%M %p" then at = at:gsub("^0", "") end
  return { secs = user.duration_ms / 1000, at = at }
end

function M.footer(item, ctx)
  local t = M.finished(item, ctx)
  if not t then return end
  local took = bone.util.duration(t.secs)
  local data = bone.chat.item(item.index) or {}
  local err = item.error or data.error
  if err then
    return "Failed after " .. took .. " · " .. t.at
  end
  if (item.kind or data.kind) == "notice" and (item.text or data.text) == "cancelled" then
    return "Stopped after " .. took .. " · " .. t.at
  end
  return "Worked for " .. took .. " · Finished at " .. t.at
end

return M
