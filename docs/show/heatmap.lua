local UNIT = "commits"
local DAYS = {}
for back = 0, 180 do DAYS[os.date("%Y-%m-%d", os.time() - back * 86400)] = (back * 7 + back % 5) % 11 end

local SHADES = { "░░", "▒▒", "▓▓", "██" }
local NAMES = { "Mon ", "    ", "Wed ", "    ", "Fri ", "    ", "Sun " }

local function lines(width)
  local t = os.date("*t")
  local weeks, most = math.floor((width - 4) / 2), 1
  for _, n in pairs(DAYS) do most = math.max(most, n) end
  local function date(week, day)
    return os.time({ year = t.year, month = t.month, day = t.day - (t.wday + 5) % 7 + day - 1 - 7 * (weeks - week), hour = 12 })
  end
  local top, col, last = "    ", 4, nil
  for week = 1, weeks do
    local name = os.date("%b", date(week, 1))
    if name ~= last and col + 2 * (week - 1) >= #top and week < weeks then top = top .. (" "):rep(col + 2 * (week - 1) - #top) .. name .. " " end
    last = name
  end
  local out = { { top, "dim" } }
  for day = 1, 7 do
    local line = { { NAMES[day], "dim" } }
    for week = 1, weeks do
      local at = date(week, day)
      local n = DAYS[os.date("%Y-%m-%d", at)] or 0
      local shade = SHADES[math.max(1, math.ceil(n / most * #SHADES))]
      line[#line + 1] = at > os.time() + 43200 and "  " or n > 0 and { shade, "accent" } or { "· ", "dim" }
    end
    out[#out + 1] = line
  end
  return out
end

return { title = "Activity", view = function()
  local sum = 0
  for _, n in pairs(DAYS) do sum = sum + n end
  return { kind = "column",
    { kind = "draw", lines = lines },
    { kind = "text", text = sum .. " " .. UNIT .. "   less ░▒▓█ more", tone = "dim" } }
end }
