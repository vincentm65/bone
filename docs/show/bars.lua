local PARTS = { "Rent", "Food", "Travel" }
local ITEMS = {
  { "January", 1200, 420, 80 },
  { "February", 1200, 380, 310 },
  { "March", 1250, 455, 0 },
}
local TONES = { "accent", "success", "warning", "error" }

local function lines(width)
  local names, most, sums, numbers = 0, 0, {}, 0
  for i, item in ipairs(ITEMS) do
    sums[i] = 0
    for p = 2, #item do sums[i] = sums[i] + item[p] end
    names, most = math.max(names, bone.text.width(item[1])), math.max(most, sums[i])
    numbers = math.max(numbers, #tostring(sums[i]))
  end
  local room, out = math.max(4, width - names - numbers - 2), {}
  for i, item in ipairs(ITEMS) do
    local line = { item[1] .. (" "):rep(names - bone.text.width(item[1]) + 1) }
    local sum, drawn = 0, 0
    for p = 2, #item do
      sum = sum + item[p]
      local to = most > 0 and math.floor(sum / most * room + 0.5) or 0
      line[#line + 1] = { ("█"):rep(to - drawn), TONES[(p - 2) % #TONES + 1] }
      drawn = to
    end
    line[#line + 1] = (" "):rep(room - drawn + 1 + numbers - #tostring(sums[i])) .. sums[i]
    out[i] = line
  end
  local legend = {}
  for p, name in ipairs(#PARTS > 1 and PARTS or {}) do
    legend[#legend + 1] = { "■ ", TONES[(p - 1) % #TONES + 1] }
    legend[#legend + 1] = name .. "  "
  end
  if #legend > 0 then table.insert(out, 1, legend) end
  return out
end

return { title = "Spending", view = function() return { kind = "draw", lines = lines } end }
