local EVENTS = {
  ["2026-12-24"] = "Family dinner",
  ["2026-12-31"] = "New Year's Eve",
  ["2027-01-15"] = "Power bill due",
}

local now = os.date("*t")
local year, month = now.year, now.month

local function move(by)
  local t = os.date("*t", os.time({ year = year, month = month + by, day = 1, hour = 12 }))
  year, month = t.year, t.month
end

local function days()
  local first = os.date("*t", os.time({ year = year, month = month, day = 1, hour = 12 })).wday
  local last = os.date("*t", os.time({ year = year, month = month + 1, day = 0, hour = 12 })).day
  local blank = (first + 5) % 7
  local out, line = { { "Mo  Tu  We  Th  Fr  Sa  Su", "dim" } }, { (" "):rep(blank * 4) }
  for day = 1, last do
    local today = day == now.day and month == now.month and year == now.year
    local event = EVENTS[("%04d-%02d-%02d"):format(year, month, day)]
    line[#line + 1] = { ("%2d"):format(day) .. (event and "•" or " ") .. " ", event and "warning" or today and "accent" or "normal" }
    if (day + blank) % 7 == 0 or day == last then out[#out + 1], line = line, {} end
  end
  return out
end

return { title = "Calendar", try = { "→", "Today" }, view = function()
  local items, prefix = {}, ("%04d-%02d-"):format(year, month)
  for date, text in pairs(EVENTS) do
    if date:sub(1, 8) == prefix then items[#items + 1] = { text = date:sub(9) .. "  " .. text } end
  end
  table.sort(items, function(a, b) return a.text < b.text end)
  return { kind = "column",
    { kind = "row",
      { kind = "button", label = "←", on_press = function() move(-1) end },
      { kind = "button", label = "Today", on_press = function() year, month = now.year, now.month end },
      { kind = "button", label = "→", on_press = function() move(1) end },
      { kind = "text", text = os.date("%B %Y", os.time({ year = year, month = month, day = 1, hour = 12 })), strong = true } },
    { kind = "draw", lines = days },
    { kind = "divider" },
    { kind = "list", items = items, empty = "nothing this month" } }
end }
