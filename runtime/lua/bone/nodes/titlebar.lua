local M = {}

local style = require("bone.nodes.style")

M.height = 34
M.mac_inset = 78
M.button_width = 46
M.merged = false

local hovered = nil

local function group(field)
  return (bone.hl.get("TitleBar") or {})[field]
end

local function text_hl()
  return group("fg") and "TitleBar" or "Dim"
end

local function glyph_color(name)
  if hovered == name and name == "close" then return "#ffffff" end
  if hovered == name then return group("fg") and "TitleBar" or "Normal" end
  return text_hl()
end

local function glyph(name, maximized)
  local draw = bone.gui.draw
  return function(ctx)
    local c = glyph_color(name)
    local x, y = math.floor(ctx.width / 2) - 5, math.floor(ctx.height / 2) - 5
    if name == "min" then
      return { draw.line({ x1 = x, y1 = y + 5.5, x2 = x + 10, y2 = y + 5.5, color = c, width = 1 }) }
    elseif name == "max" and maximized then
      return {
        draw.rect({ x = x + 0.5, y = y + 2.5, w = 7, h = 7, stroke = c, width = 1, radius = 1 }),
        draw.polyline({ points = { { x + 2.5, y + 2.5 }, { x + 2.5, y + 0.5 }, { x + 9.5, y + 0.5 },
          { x + 9.5, y + 7.5 }, { x + 7.5, y + 7.5 } }, color = c, width = 1 }),
      }
    elseif name == "max" then
      return { draw.rect({ x = x + 0.5, y = y + 0.5, w = 9, h = 9, stroke = c, width = 1, radius = 1.5 }) }
    end
    return {
      draw.line({ x1 = x, y1 = y, x2 = x + 10, y2 = y + 10, color = c, width = 1 }),
      draw.line({ x1 = x + 10, y1 = y, x2 = x, y2 = y + 10, color = c, width = 1 }),
    }
  end
end

local function caption_button(name, maximized)
  return {
    width = M.button_width, height = M.height, shrink = 0,
    window_control = name,
    hover = { bg = name == "close" and "#c42b1c" or style.hover() },
    active = { bg = name == "close" and "#c42b1cd0" or style.hover() },
    on_hover = function(on)
      local was = hovered
      if on then hovered = name elseif hovered == name then hovered = nil end
      if hovered ~= was then bone.gui.invalidate() end
    end,
    canvas = { draw = glyph(name, maximized) },
  }
end

function M.offset()
  return M.merged and bone.gui.window_info().titlebar == "mac" and M.height or 0
end

function M.frame(bar, covered)
  local kind = bone.gui.window_info().titlebar
  if kind ~= "mac" and kind ~= "windows" then return bar end
  bar.height = M.height
  bar.bg = group("bg") and "TitleBar" or bar.bg
  if kind == "windows" then
    bar.padding[2] = bar.padding[2] + 3 * M.button_width
  else
    bar.on_double_click = function() bone.gui.window({ titlebar_double_click = true }) end
    if not covered then bar.padding[4] = M.mac_inset end
  end
  return bar
end

function M.node()
  local info = bone.gui.window_info()
  if info.titlebar ~= "windows" then return nil end
  return style.finish({
    id = "titlebar", position = "absolute", top = 0, right = 0, z = 9, direction = "row",
    caption_button("min"), caption_button("max", info.maximized), caption_button("close"),
  })
end

return M
