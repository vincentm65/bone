local M = {}

M.size = {
  micro = 11,
  small = 12,
  caption = 13,
  body = 13,
  text = 15,
  lead = 15,
  title = 20,
  display = 26,
}

M.radius = {
  sm = 6,
  md = 8,
  lg = 8,
  xl = 14,
  round = 20,
}

M.space = { xs = 2, sm = 4, md = 8, lg = 12, xl = 16 }

M.inset = 10

local shadows = {}
M.shadow = setmetatable({}, { __index = function()
  local dark = M.dark()
  local s = shadows[dark]
  if not s then
    s = { blur = 48, dy = 18, color = dark and "#000000b3" or "#00000024" }
    shadows[dark] = s
  end
  return s
end })

M.dialog = { width = 680, height = 540 }

function M.as_dialog(node)
  node.max_width, node.max_height = M.dialog.width, M.dialog.height
  return node
end

M.scrim = { dialog = "#0000009e", image = "#000000d8" }

M.motion = { fast = 120, base = 150, slow = 200 }

function M.appear(dy, dx)
  local from = (dy or dx) and { dx = dx or 0, dy = dy or 0 } or true
  return { duration = M.motion.slow, easing = "ease-out", enter = from }
end

local function rgb(color)
  local r, g, b = tostring(color or ""):match("^#(%x%x)(%x%x)(%x%x)$")
  if not r then return nil end
  return tonumber(r, 16), tonumber(g, 16), tonumber(b, 16)
end

function M.dark()
  local r, g, b = rgb((bone.hl.get("Normal") or {}).bg)
  if not r then return true end
  return (0.299 * r + 0.587 * g + 0.114 * b) < 128
end

function M.hover()
  return M.dark() and "#ffffff0a" or "#0000000a"
end

function M.alpha(name, aa, field, fallback)
  local g = bone.hl.get(name) or {}
  local c = g[field or "fg"]
  if rgb(c) then return c .. aa end
  return fallback
end

function M.pad(vertical, horizontal)
  return { vertical, horizontal, vertical, horizontal }
end

function M.margin(above, below)
  return { above or 0, 0, below or 0, 0 }
end

M.plain = false

local keep_bg = { Normal = true, Selection = true, TextSelection = true }

function M.finish(node)
  if type(node) ~= "table" or not M.plain then return node end
  node.radius, node.shadow, node.text_shadow, node.transition, node.margin = nil, nil, nil, nil, nil
  if node.id ~= "prompt" and not (node.id or ""):match("^prompt:") then
    node.border, node.border_color = nil, nil
  end
  local floating = node.position == "absolute" and (node.z or 0) > 0
  if not floating and not keep_bg[node.bg] then node.bg = nil end
  return node
end

return M
