local numbers = require("bone.elements.numbers")

local LINES = { "accent", "success", "warning", "error", "normal" }

return function(el)
  local chart = { series = {}, count = 0, labels = el.labels or {} }
  local low, high
  for s, from in ipairs(el.series or { { values = el.values, tone = el.tone } }) do
    local line = { name = from.name, tone = from.tone or LINES[(s - 1) % #LINES + 1], values = {} }
    for i = 1, table.maxn(from.values or {}) do
      local v = tonumber(from.values[i])
      line.values[i] = v
      if v then
        low, high = math.min(low or v, v), math.max(high or v, v)
        line.last, chart.count = v, math.max(chart.count, i)
      end
    end
    chart.series[s] = line
  end
  for _, line in ipairs(chart.series) do
    line.title = line.name and tostring(line.name) .. (#chart.series > 1 and line.last and " " .. numbers.short(line.last) or "")
  end
  chart.low = tonumber(el.min) or math.min(0, low or 0)
  chart.high = tonumber(el.max) or high or 1
  if chart.high <= chart.low then chart.high = chart.low + 1 end
  chart.top, chart.bottom = numbers.short(chart.high), numbers.short(chart.low)
  function chart.part(v)
    return v and math.max(0, math.min(1, (v - chart.low) / (chart.high - chart.low)))
  end
  function chart.at(line, part)
    local x = 1 + part * (chart.count - 1)
    local i = math.floor(x)
    local a, b = line.values[i], line.values[i + 1]
    return chart.part(a and (x == i and a or b and a + (b - a) * (x - i)) or nil)
  end
  function chart.ticks(room, measure, gap)
    local all = {}
    for i = 1, chart.count do
      if chart.labels[i] and chart.labels[i] ~= "" then
        local text = tostring(chart.labels[i])
        local w = measure(text)
        local at = chart.count > 1 and (i - 1) / (chart.count - 1) * room or 0
        all[#all + 1] = { text = text, w = w, x = math.floor(math.max(0, math.min(room - w, at - w / 2))) }
      end
    end
    for step = 1, #all do
      local shown, free = {}, 0
      for i = (#all - 1) % step + 1, #all, step do
        if all[i].x < free then break end
        shown[#shown + 1], free = all[i], all[i].x + all[i].w + gap
      end
      if shown[#shown] == all[#all] then return shown end
    end
    return {}
  end
  return chart
end
