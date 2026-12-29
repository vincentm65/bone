local E = require("bone.elements")
local chart_of = require("bone.elements.chart")
local drawing = require("bone.elements.drawing")
local style = require("bone.nodes.style")
local widgets = require("bone.nodes.widgets")
local M = {}

local group = E.group

local function cursor(node, on)
  if on and node.bg == nil then node.bg = style.alpha("Normal", "14", "fg", "Selection") end
  return node
end

local function one_line(text)
  return (tostring(text):gsub("%s*\n%s*", " "))
end

local function target(node, F, el, i)
  node.id = node.id or F.id(F.n(el, i))
  return node
end

local draw

local kinds = {}

function kinds.text(el)
  local strong = el.strong and (el.tone == nil or el.tone == "normal")
  local node = {
    text = tostring(el.text or ""), hl = group(el.tone), bold = strong or nil, size = style.size.body,
  }
  if el.truncate then node.wrap, node.text_overflow = false, "ellipsis" end
  return style.finish(node)
end

local function children(node, el, ctx, F)
  for _, child in ipairs(E.children(el)) do node[#node + 1] = draw(child, ctx, F) end
  return node
end

function kinds.column(el, ctx, F)
  return children({ direction = "column", gap = style.space.sm }, el, ctx, F)
end

function kinds.row(el, ctx, F)
  local one_line = false
  local node = { direction = "row", gap = style.space.md, align = "center" }
  for _, child in ipairs(E.children(el)) do
    local n = draw(child, ctx, F)
    if n and child.kind == "text" and child.truncate then
      n.grow, n.width, one_line = 1, 0, true
    end
    node[#node + 1] = n
  end
  node.flex_wrap = not one_line or nil
  return node
end

function kinds.section(el, ctx, F)
  local node = { direction = "column", gap = style.space.sm, margin = style.margin(style.space.sm, 0) }
  if el.title then
    node[1] = style.finish({ text = tostring(el.title), hl = "Dim", bold = true, size = style.size.small })
  end
  return children(node, el, ctx, F)
end

function kinds.split(el, ctx, F)
  local kids = E.children(el)
  return {
    direction = "row", gap = style.space.lg, align = "start",
    { width = 240, shrink = 0, direction = "column", draw(kids[1], ctx, F) },
    { grow = 1, width = 0, direction = "column", draw(kids[2], ctx, F) },
  }
end

function kinds.list(el, ctx, F)
  local items = el.items or {}
  if #items == 0 then
    return el.empty and widgets.note(tostring(el.empty), { 0, 0 }) or nil
  end
  local owned = E.controlled(el)
  local marks = false
  for _, it in ipairs(items) do marks = marks or it.on ~= nil end
  local list = { direction = "column" }
  for i, it in ipairs(items) do
    local line = { direction = "row", gap = style.space.md, align = "center" }
    if marks then
      line[#line + 1] = { text = it.on and "●" or "", hl = "Accent", size = style.size.small, width = 10, shrink = 0 }
    end
    line[#line + 1] = { text = one_line(it.text or ""), hl = group(it.tone), size = style.size.body, grow = 1, width = 0,
      wrap = false, text_overflow = "ellipsis" }
    for _, b in ipairs(it.badges or {}) do
      line[#line + 1] = widgets.pill(tostring(b.text or ""), { hl = group(b.tone, "Dim"), bg = "Selection" })
    end
    if it.detail then
      line[#line + 1] = { text = one_line(it.detail), hl = "Dim", size = style.size.small, wrap = false,
        text_overflow = "ellipsis", shrink = 1, max_width = "50%", overflow = "hidden" }
    end
    local on = owned and i == el.selected
    local node = widgets.entry(on, { line }, F.press(el, i))
    if (it.depth or 0) > 0 then
      local pad = node.padding or { 5, 10 }
      node.padding = { pad[1], pad[2], pad[1], pad[2] + it.depth * 16 }
    end
    list[#list + 1] = target(cursor(node, F.at(el, i)), F, el, i)
    if F.more(it) then list[#list + 1] = { direction = "column", padding = { 2, 10, 8, 18 }, draw(F.more(it), ctx, F) } end
  end
  return list
end

local STATES = { todo = "todo", active = "active", done = "done" }

function kinds.checklist(el, _, F)
  local items = {}
  for i, it in ipairs(el.items or {}) do
    items[i] = { text = tostring(it.text or ""), state = STATES[it.state] or "todo" }
  end
  local node = widgets.checklist(items)
  for i, row in ipairs(node) do
    local click = F.press(el, i)
    if click then
      widgets.press(row, click)
      target(cursor(row, F.at(el, i)), F, el, i)
      row.radius = style.radius.sm
    end
  end
  return node
end

function kinds.button(el, _, F)
  return target(widgets.button(tostring(el.label or ""), F.press(el), el.primary, F.at(el)), F, el)
end

function kinds.tabs(el, _, F)
  local node = widgets.segmented(el.names or {}, el.current, function(i)
    local click = F.press(el, i)
    if click then click() end
  end, { align_self = "start" })
  for i, tab in ipairs(node) do target(cursor(tab, F.at(el, i)), F, el, i) end
  return node
end

local function input_id(el, F)
  return F.scroll_id .. ":field:" .. tostring(el.label)
end

local function input(el, F)
  if not (el.on_change and F.scroll_id) then return nil end
  local id = input_id(el, F)
  local typing = bone.gui.focused() == id
  if typing and bone.ui.panel.focused() then
    bone.defer(0, function() bone.ui.panel.focus(nil) end)
  end
  local function leave() bone.gui.focus(nil) end
  return {
    id = id,
    text_input = {
      value = typing and bone.gui.input_text(id) or F.field(el),
      on_change = function(text)
        E.change(el, text)
        bone.gui.invalidate()
      end,
      on_submit = leave,
    },
    on_key = function(key)
      if key == "esc" then leave() end
      return key == "esc"
    end,
  }
end

function kinds.field(el, _, F)
  local value, editing = F.field(el)
  return target(widgets.field(tostring(el.label or ""), value, {
    editing = editing, on = F.at(el) or editing, hint = el.hint, empty = el.empty, click = F.press(el),
    input = input(el, F),
  }), F, el)
end

function kinds.diff(el)
  local rows = {}
  for i, r in ipairs(el.rows or {}) do
    if r.sign or r.separator then
      rows[i] = r
    else
      rows[i] = { text = r.text, hl = group(r.tone, "Dim") }
    end
  end
  return widgets.diff(rows, { numbers = el.numbers, cap = el.cap, expanded = el.expanded })
end

function kinds.code(el)
  return style.finish({
    text = tostring(el.text or ""), font = "mono", size = style.size.small, hl = "MdCodeBlock",
    bg = "CodeBlock", radius = style.radius.md, padding = style.pad(6, 10), selectable = true,
  })
end

function kinds.markdown(el)
  local md = require("bone.desktop.markdown")
  local node = { direction = "column", size = md.text_size }
  for _, n in ipairs(md.nodes(tostring(el.text or "")) or {}) do node[#node + 1] = n end
  return node
end

function kinds.image(el, ctx, F)
  local w, h = tonumber(el.width) or 0, tonumber(el.height) or 0
  local room = { math.max(0, math.floor(tonumber(ctx and ctx.width) or 0)),
    math.max(0, math.floor(tonumber(ctx and ctx.height) or 0)) }
  local node = {
    align_self = "center", max_width = "100%",
    radius = style.radius.md, bg = "Selection", overflow = "hidden",
    border = 1, border_color = F.at(el) and "Accent" or "transparent",
    image = { path = el.path and tostring(el.path), fit = "contain",
      width = w > 0 and w or nil, height = h > 0 and h or nil },
  }
  if w > 0 and h > 0 then
    local k = math.min(1, room[1] > 0 and room[1] * 0.9 / w or 1, room[2] > 0 and room[2] * 0.8 / h or 1)
    node.width = math.max(1, math.floor(w * k))
  else
    node.aspect_ratio = 1
    if room[1] > 0 then node.width = math.floor(room[1] * 0.9) end
    node.max_height = room[2] > 0 and math.floor(room[2] * 0.8) or nil
  end
  local click = F.press(el)
  if click then widgets.press(node, click) end
  return target(style.finish(node), F, el)
end

function kinds.badge(el)
  return widgets.pill(tostring(el.text or ""), { hl = group(el.tone, "Accent") })
end

function kinds.meter(el)
  local v = math.max(0, math.min(1, tonumber(el.value) or 0))
  local fill = style.alpha(group(el.tone, "Accent"), "ff", "fg", "Accent")
  return {
    direction = "row", gap = style.space.md, align = "center",
    style.finish({
      width = 80, height = 4, radius = 2, bg = "Selection", shrink = 0, direction = "row",
      style.finish({ width = string.format("%d%%", math.floor(v * 100 + 0.5)), radius = 2, bg = fill }),
    }),
    el.label and { text = tostring(el.label), hl = "Dim", size = style.size.small, wrap = false } or nil,
  }
end

function kinds.bars(el, ctx, F)
  local rows, names, labels = E.bars(el), 0, 0
  for _, r in ipairs(rows) do
    names = math.max(names, bone.text.width(r.text))
    labels = math.max(labels, bone.text.width(r.label))
  end
  local room = tonumber(ctx and ctx.width) or 0
  names = math.ceil(names * style.size.body * 0.58)
  if room > 0 then names = math.min(names, math.floor(room * 0.4)) end
  labels = math.ceil((labels + 1) * style.size.small * 0.62)
  local node = { direction = "column" }
  for i, r in ipairs(rows) do
    local fill = style.alpha(group(r.tone, "Accent"), "ff", "fg", "Accent")
    local row = {
      direction = "row", gap = style.space.md, align = "center", padding = { 3, 6 }, radius = style.radius.sm,
      { text = r.text, hl = "Normal", bold = r.on or nil, size = style.size.body, width = names, shrink = 0,
        wrap = false, text_overflow = "ellipsis", tooltip = r.text },
      style.finish({
        grow = 1, width = 0, height = 8, radius = 4, bg = "Selection", direction = "row",
        r.part > 0 and style.finish({
          width = string.format("%.1f%%", r.part * 100), min_width = 2, radius = 4, bg = fill }) or nil,
      }),
      { text = r.label, hl = r.on and "Normal" or "Dim", size = style.size.small, width = labels, shrink = 0,
        wrap = false, text_align = "right" },
    }
    local click = F.press(el, i)
    if click then target(cursor(widgets.press(row, click), F.at(el, i)), F, el, i) end
    node[i] = style.finish(row)
  end
  return node
end

function kinds.table(el, _, F)
  local t = F.table(el)
  local function row(cells_of)
    local node = { direction = "row", gap = style.space.lg, align = "center", padding = { 4, 6 }, radius = style.radius.sm }
    for c, col in ipairs(t.columns) do
      local box = cells_of(c)
      box.wrap, box.text_overflow = false, "ellipsis"
      box.text_align = col.number and "right" or nil
      if c == t.widest then
        box.grow, box.width = 1, 0
      else
        box.width, box.shrink = math.ceil(col.width * style.size.body * 0.62), 0
      end
      node[c] = box
    end
    return node
  end
  local node = { direction = "column", row(function(c)
    local col, i = t.columns[c], "column" .. c
    local box = { text = col.text .. (col.arrow or ""), hl = col.arrow and "Accent" or "Dim", size = style.size.small }
    local click = F.press(el, i)
    return click and target(cursor(widgets.press(box, click), F.at(el, i)), F, el, i) or box
  end) }
  for _, r in ipairs(t.rows) do
    local line = row(function(c)
      return { text = r[c].text, hl = group(r[c].tone), bold = r.i == el.current or nil, size = style.size.body }
    end)
    if r.i == el.current then line.bg = "Selection" end
    local click = F.press(el, r.i)
    if click then target(cursor(widgets.press(line, click), F.at(el, r.i)), F, el, r.i) end
    node[#node + 1] = style.finish(line)
  end
  if #t.rows == 0 and el.empty then node[2] = widgets.note(tostring(el.empty), { 0, 0 }) end
  return node
end

function kinds.chart(el)
  local chart = chart_of(el)
  local names = { direction = "row", gap = style.space.lg, flex_wrap = true }
  for _, s in ipairs(chart.series) do
    if s.title then
      names[#names + 1] = { direction = "row", gap = style.space.sm, align = "center",
        { text = "●", hl = group(s.tone), size = style.size.small },
        { text = s.title, hl = "Dim", size = style.size.small, wrap = false } }
    end
  end
  local size = style.size.micro
  local function measure(text) return bone.text.width(text) * size * 0.62 end
  local top, bottom = chart.top, chart.bottom
  local left = math.ceil(math.max(measure(top), measure(bottom))) + 8
  local foot = #chart.labels > 0 and size + 10 or 4
  local plot = { width = "100%", height = math.max(2, tonumber(el.height) or 8) * 16 + foot, canvas = { draw = function(box)
    local draw, out = bone.gui.draw, {}
    local w, h = math.max(1, box.width - left - 4), math.max(1, box.height - foot - 8)
    local dim = style.alpha("Dim", "ff", "fg", "Dim")
    local function text(x, y, s) out[#out + 1] = draw.text({ x = x, y = y, text = s, size = size, color = dim, baseline = "top" }) end
    for _, y in ipairs({ 4, 4 + h }) do
      out[#out + 1] = draw.line({ x1 = left, y1 = y, x2 = left + w, y2 = y, color = style.alpha("Dim", "40", "fg", "Dim"), width = 1 })
    end
    text(0, 0, top)
    text(0, h - size + 4, bottom)
    for _, s in ipairs(chart.series) do
      local points, color = {}, style.alpha(group(s.tone), "ff", "fg", "Accent")
      local function flush()
        if #points > 1 then out[#out + 1] = draw.polyline({ points = points, color = color, width = 2 }) end
        if #points == 1 then out[#out + 1] = draw.circle({ x = points[1][1], y = points[1][2], r = 2, fill = color }) end
        points = {}
      end
      for i = 1, chart.count do
        local x = chart.count > 1 and (i - 1) / (chart.count - 1) or 0
        local part = chart.part(s.values[i])
        if part then points[#points + 1] = { left + x * w, 4 + (1 - part) * h } else flush() end
      end
      flush()
    end
    for _, t in ipairs(chart.ticks(w, measure, 10)) do text(left + t.x, h + 10, t.text) end
    return out
  end } }
  return { direction = "column", gap = style.space.sm, #names > 0 and names or nil, plot }
end

function kinds.draw(el, ctx)
  if el.node then return el.node(ctx) end
  local cell = (bone.gui.window_info() or {}).cell or { w = 8, h = 18 }
  local node = { direction = "column", overflow = "hidden" }
  for i, line in ipairs(drawing(el, math.max(1, math.floor((ctx.width or 0) / cell.w)))) do
    local spans = {}
    for s, part in ipairs(line) do
      spans[s] = { text = part[1], hl = part[2], bg = part[2] ~= "Normal" and part[2] or nil }
    end
    node[i] = { height = cell.h, line_height = cell.h, font = "mono", size = bone.o.font_size or 14, wrap = false,
      spans = #spans > 0 and spans or { " " } }
  end
  return node
end

function kinds.spinner()
  return widgets.spinner(14)
end

function kinds.divider()
  return widgets.divider()
end

function kinds.hints(el)
  return widgets.hints(tostring(el.text or ""), { 0, 0 })
end

function draw(el, ctx, F)
  if type(el) ~= "table" then return nil end
  local k = el.kind
  if k == nil then return kinds.column(el, ctx, F) end
  local fn = kinds[k]
  if not fn then
    return { text = "unknown element " .. tostring(k), hl = "ErrorMsg", size = style.size.small }
  end
  return fn(el, ctx, F)
end

function M.render(tree, ctx, F)
  if F.scroll_id then
    F.type_in = function(el) bone.gui.focus(input_id(el, F)) end
  end
  local node = draw(tree, ctx, F)
  if not node or not F.scroll_id then return node end
  return { id = F.scroll_id, grow = 1, direction = "column", overflow = "scroll", node }
end

return M
