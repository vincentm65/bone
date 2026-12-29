local M = {}

function M.number(n, most)
  local text = ("%.14g"):format(n)
  local sign, whole, rest = text:match("^(-?)(%d+)(%.?%d*)$")
  if not whole or #whole < 4 or math.max(math.abs(n), most or 0) < 10000 then return text end
  return sign .. whole:reverse():gsub("(%d%d%d)", "%1,"):reverse():gsub("^,", "") .. rest
end

return M
