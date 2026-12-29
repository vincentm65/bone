local M = {}

function M.number(n, most)
  local text = ("%.14g"):format(n)
  local sign, whole, rest = text:match("^(-?)(%d+)(%.?%d*)$")
  if not whole or #whole < 4 or math.max(math.abs(n), most or 0) < 10000 then return text end
  return sign .. whole:reverse():gsub("(%d%d%d)", "%1,"):reverse():gsub("^,", "") .. rest
end

function M.short(n)
  for _, unit in ipairs({ { 1e9, "B" }, { 1e6, "M" }, { 1e4, "k", 1e3 } }) do
    if math.abs(n) >= unit[1] then return ("%.3g"):format(n / (unit[3] or unit[1])) .. unit[2] end
  end
  return ("%.4g"):format(n)
end

return M
