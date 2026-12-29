local E = require("bone.elements")

local function span(s)
  if type(s) ~= "table" then s = { s } end
  local hl = E.tones[s[2]] or type(s[2]) == "string" and s[2] or "Normal"
  return { tostring(s[1] or ""):gsub("\t", "    "):gsub("\n", " "), hl }
end

return function(el, width)
  if not el.lines then return { { { "drawn in the desktop app only", "Dim" } } } end
  local lines = type(el.lines) == "function" and el.lines(width) or el.lines
  if type(lines) == "string" then
    local text = lines
    lines = {}
    for line in (text:gsub("\n$", "") .. "\n"):gmatch("(.-)\n") do lines[#lines + 1] = line end
  end
  local out = {}
  for i, line in ipairs(lines) do
    if type(line) ~= "table" or E.tones[line[2]] then line = { line } end
    out[i] = {}
    for s, part in ipairs(line) do out[i][s] = span(part) end
  end
  return out
end
