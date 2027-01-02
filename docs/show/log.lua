local COMMAND = [[printf '%s\n' '10:01:02 INFO server started' '10:01:09 WARN slow query: 812 ms' \
  '10:02:44 ERROR payment failed: card declined' '10:03:10 INFO request done']]
local ROWS = 25

local find, tab = "", 1

local function tone(line)
  local text = line:lower()
  return (text:find("error") or text:find("fatal") or text:find("panic")) and "error" or text:find("warn") and "warning" or "normal"
end

return { title = "Log", every = 2, run = COMMAND, try = { "Errors", "Find = card" }, view = function(_, out)
  local items, errors, lines = {}, 0, {}
  for line in out:gmatch("[^\n]+") do
    lines[#lines + 1] = line
    if tone(line) == "error" then errors = errors + 1 end
  end
  for i = #lines, 1, -1 do
    local line = lines[i]
    if #items < ROWS and (tab == 1 or tone(line) == "error") and line:lower():find(find:lower(), 1, true) then
      items[#items + 1] = { text = line, tone = tone(line), more = { kind = "text", text = line } }
    end
  end
  return { kind = "column",
    { kind = "tabs", names = { "All " .. #lines, "Errors " .. errors }, current = tab, on_select = function(i) tab = i end },
    { kind = "field", label = "Find", value = find, on_change = function(text) find = text end },
    { kind = "text", text = "newest first; press a line to read all of it", tone = "dim" },
    { kind = "list", items = items, truncate = true, empty = "no lines here" } }
end }
