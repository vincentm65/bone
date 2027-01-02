local LAYERS = { { "Request" }, { "Cache", "Database" }, { "Response" } }
local ARROWS = { { "Request", "Cache" }, { "Request", "Database" }, { "Cache", "Response" }, { "Database", "Response" } }
local COLORS = { Cache = "success", Database = "accent" }

local UP, RIGHT, DOWN, LEFT = 1, 2, 4, 8
local PIPES = { [1] = "│", [3] = "└", [4] = "│", [5] = "│", [6] = "┌", [7] = "├", [9] = "┘", [10] = "─", [11] = "┴",
  [12] = "┐", [13] = "┤", [14] = "┬", [15] = "┼" }

local function lines(width)
  local out, boxes = {}, {}
  for l, layer in ipairs(LAYERS) do
    local slot = math.floor(width / #layer)
    local top, middle, bottom, col = {}, {}, {}, 0
    for i, name in ipairs(layer) do
      local text = bone.text.truncate(name, math.max(1, slot - 5))
      local w = bone.text.width(text) + 4
      local x = math.floor((i - 0.5) * slot - w / 2)
      local gap, tone = (" "):rep(x - col), COLORS[name] or "normal"
      top[i] = { gap .. "┌" .. ("─"):rep(w - 2) .. "┐", tone }
      middle[i] = { gap .. "│ " .. text .. " │", tone }
      bottom[i] = { gap .. "└" .. ("─"):rep(w - 2) .. "┘", tone }
      boxes[name], col = { layer = l, x = x + math.floor(w / 2) + 1 }, x + w
    end
    local cells, heads = {}, {}
    local function add(x, side) cells[x] = (cells[x] or 0) + (math.floor((cells[x] or 0) / side) % 2 == 0 and side or 0) end
    for _, arrow in ipairs(ARROWS) do
      local from, to = boxes[arrow[1]], boxes[arrow[2]]
      if to and to.layer == l then
        assert(from and from.layer == l - 1, arrow[1] .. " must be in the layer above " .. arrow[2])
        add(from.x, UP)
        add(to.x, DOWN)
        for x = math.min(from.x, to.x), math.max(from.x, to.x) - 1 do
          add(x, RIGHT)
          add(x + 1, LEFT)
        end
        heads[to.x] = "▼"
      end
    end
    if l > 1 then
      local pipes, tips = {}, {}
      for x = 1, width do pipes[x], tips[x] = PIPES[cells[x]] or " ", heads[x] or " " end
      out[#out + 1], out[#out + 2] = { table.concat(pipes), "dim" }, { table.concat(tips), "dim" }
    end
    out[#out + 1] = top
    out[#out + 1] = middle
    out[#out + 1] = bottom
  end
  return out
end

return { title = "Flow", view = function() return { kind = "draw", lines = lines } end }
