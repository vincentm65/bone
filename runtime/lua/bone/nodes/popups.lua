local M = {}

local style = require("bone.nodes.style")
local widgets = require("bone.nodes.widgets")

M.chrome = {
  bg = "Panel",
  border = 1,
  border_color = "PromptBorder",
  radius = style.radius.xl,
  shadow = style.shadow.card,
  pad = 14,
  z = 20,
}

M.align_to_prompt = true

for _, name in ipairs({ "title", "note", "entry", "button", "field", "hints", "list" }) do
  M[name] = widgets[name]
end

local function card(p, extra)
  local c = M.chrome
  local node = {
    position = "absolute", left = p.x, top = p.y, width = p.w, height = p.h, z = c.z + p.z,
    bg = c.bg, border = c.border, border_color = c.border_color, radius = c.radius,
    shadow = c.shadow, overflow = "hidden", block_input = true,
  }
  if style.plain then
    node.radius = 0
    node.shadow = nil
    node.border = 0
  end
  for k, v in pairs(extra) do node[k] = v end
  return node
end

local function lines_window(p, cell)
  local size = bone.o.font_size or 14
  local node = card(p, { direction = "column" })
  for _, spans in ipairs(p.lines) do
    local row = {}
    for i, s in ipairs(spans) do
      row[i] = { text = s.text, hl = s.hl, bg = s.hl ~= "Normal" and s.hl or nil }
    end
    node[#node + 1] = {
      height = cell.h, line_height = cell.h, font = "mono", size = size, wrap = false,
      spans = #row > 0 and row or { " " },
    }
  end
  return node
end

local CONTENT_W, CONTENT_H = 880, 680

local function node_window(p)
  local c = M.chrome
  local inner_w, inner_h
  if p.bounds then
    inner_w = math.max(0, math.min(p.w - 2 * c.pad, math.max(CONTENT_W, p.want_w or 0)))
    inner_h = math.max(0, math.min(p.h - 2 * c.pad, math.max(CONTENT_H, p.want_h or 0)))
  else
    inner_w = p.w - 2 * c.pad
    inner_h = p.h - 2 * c.pad
  end
  local prompt = p.bounds and M.align_to_prompt and bone.gui.rect("prompt")
  if not (prompt and prompt.w >= 320 and prompt.x >= p.x and prompt.x + prompt.w <= p.x + p.w) then
    prompt = nil
  end
  if prompt and (p.want_w or 0) > math.max(CONTENT_W, prompt.w) then prompt = nil end
  if prompt then inner_w = prompt.w - 2 * c.pad end
  style.dialog.inner = prompt and inner_w or nil
  local ok, content = pcall(p.node, { width = inner_w, height = inner_h })
  style.dialog.inner = nil
  if not ok then
    content = { text = tostring(content), hl = "ErrorMsg", selectable = true }
  end
  local inner = content and { grow = 1, direction = "column", content } or nil
  if p.bounds then
    local want_w = content and tonumber(content.max_width) or inner_w
    local want_h = content and tonumber(content.max_height) or inner_h
    local card_w = math.min(p.w, math.min(inner_w, want_w) + 2 * c.pad)
    local card_h = math.min(p.h, math.min(inner_h, want_h) + 2 * c.pad)
    if prompt then
      if content then content.max_width = nil end
      local box = card({ x = 0, y = 0, w = prompt.w, h = card_h, z = 0 },
        { direction = "column", padding = c.pad, inner })
      box.position, box.left, box.top, box.z = nil, nil, nil, nil
      box.margin = { 0, 0, 0, prompt.x - p.x }
      if content and content.fit then
        box.height, box.max_height = nil, card_h
      end
      return {
        position = "absolute", left = p.x, top = p.y, width = p.w, height = p.h, z = c.z + p.z,
        direction = "column", justify = "center", align = "start", box,
      }
    end
    local box = card({ x = 0, y = 0, w = card_w, h = card_h, z = 0 },
      { direction = "column", padding = c.pad, inner })
    box.position, box.left, box.top, box.z = nil, nil, nil, nil
    if content and content.fit then
      box.height = nil
      box.width = card_w
      box.max_width = card_w
      box.max_height = card_h
    end
    return {
      position = "absolute", left = p.x, top = p.y, width = p.w, height = p.h, z = c.z + p.z,
      direction = "column", justify = "center", align = "center", box,
    }
  end
  local box = card(p, { direction = "column", padding = c.pad, inner })
  if not (content and content.fit) then return box end
  box.position, box.left, box.top, box.width, box.height, box.z = nil, nil, nil, nil, nil, nil
  box.max_height = p.h
  return {
    position = "absolute", left = p.x, top = p.y, width = p.w, height = p.h, z = c.z + p.z,
    direction = "column", justify = "center", box,
  }
end

function M.menu(spec)
  local selected = spec.selected or 1
  local id, armed
  local function items()
    return type(spec.items) == "function" and spec.items() or spec.items
  end
  local function draw()
    local list = items()
    local rows = { M.title(spec.title) }
    if spec.note then rows[#rows + 1] = M.note(spec.note, { 0, 6 }) end
    local at
    for i, it in ipairs(list) do
      local heading = {
        direction = "row", justify = "between", align = "center",
        { text = it.label, size = style.size.body, bold = i == selected, hl = "Normal" },
        it.badge and widgets.pill(it.badge) or nil,
        spec.delete and armed == i and widgets.delete_button(spec.hints, function()
          armed = nil
          spec.delete(i)
          selected = math.max(1, math.min(selected, #items()))
          bone.ui.update(id, {})
        end) or nil,
      }
      local row = M.entry(i == selected, {
        heading,
        it.detail and { text = it.detail, size = style.size.small, hl = "Dim", margin = { 2, 0, 0, 0 } } or nil,
      }, function() spec.choose(i) end)
      row.on_secondary = spec.delete and function() armed = i bone.ui.update(id, {}) end or nil
      rows[#rows + 1] = row
      if i == selected then at = #rows end
    end
    if #list == 0 then rows[#rows + 1] = M.note(spec.empty or "Nothing here.", { 4, 0 }) end
    local view = M.list("menu:" .. id, rows, at,
      { fit = true, estimate = 44, footer = spec.hints and M.hints(spec.hints) or nil })
    view.max_width = 640
    return view
  end
  id = bone.ui.popup({
    node = draw,
    on_key = function(k)
      local n = #items()
      if k == "esc" or k == "q" then bone.ui.close(id)
      elseif n == 0 then return false
      elseif k == "up" or k == "k" then selected = (selected - 2) % n + 1 bone.ui.update(id, {})
      elseif k == "down" or k == "j" then selected = selected % n + 1 bone.ui.update(id, {})
      elseif k == "enter" then spec.choose(selected)
      elseif k == "delete" and spec.delete then
        spec.delete(selected)
        selected = math.max(1, math.min(selected, #items()))
        bone.ui.update(id, {})
      else return false end
      return true
    end,
  })
  return id
end

function M.nodes()
  local out = {}
  local placed = bone.gui.popups()
  local dimmed = false
  local function add(node, id)
    node.id, node.transition = "win:" .. id, not style.plain and style.appear(8) or nil
    out[#out + 1] = node
  end
  for _, p in ipairs(placed) do
    if p.node then
      if not dimmed and not style.plain then
        dimmed = true
        add({ position = "absolute", left = 0, top = 0, right = 0, bottom = 0,
          z = M.chrome.z + p.z - 1, bg = style.scrim.dialog }, "scrim")
      end
      add(node_window(p), p.id)
    elseif #p.lines > 0 then
      add(lines_window(p, placed.cell), p.id)
    end
  end
  return out
end

return M
