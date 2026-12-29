local E = require("bone.elements")
local chart_of = require("bone.elements.chart")
local drawing = require("bone.elements.drawing")
local M = {}

local group = E.group
local NBSP = "\194\160"

local function wrap(spans, width, opts)
  return bone.text.wrap(spans, math.max(width, 1), opts)
end

local function add(out, lines)
  for _, l in ipairs(lines) do out[#out + 1] = l end
end

local function cells(spans)
  local w = 0
  for _, s in ipairs(spans) do w = w + bone.text.width(s[1] or "") end
  return w
end

local function fit(line, w)
  local spans, fill = {}, nil
  for _, s in ipairs(line) do
    if type(s) == "string" then s = { s, "Normal" } end
    if s.fill then fill = s else spans[#spans + 1] = s end
  end
  if cells(spans) > w then spans = bone.text.clip(spans, w) end
  local used = cells(spans)
  if fill and used < w then
    spans[#spans + 1] = { string.rep(fill.fill, w - used), fill.hl or "Normal" }
    used = w
  end
  if used < w then spans[#spans + 1] = { string.rep(" ", w - used), "Normal" } end
  return spans
end

local inline = {}

function inline.text(el)
  local hl = el.strong and (el.tone == nil or el.tone == "normal") and "ElementStrong" or group(el.tone)
  return { { tostring(el.text or ""), hl } }
end

function inline.badge(el)
  return { { "[" .. tostring(el.text or ""):gsub(" ", NBSP) .. "]", group(el.tone, "Accent") } }
end

function inline.button(el, F)
  local hl = F.at(el) and "Selection" or el.primary and "Accent" or "Normal"
  local label = tostring(el.label or ""):gsub(" ", NBSP)
  return { { "[" .. NBSP .. label .. NBSP .. "]", hl } }, F.n(el)
end

function inline.spinner(_, F)
  return { { F.spinner or "…", "Accent" } }
end

function inline.meter(el)
  local v = math.max(0, math.min(1, tonumber(el.value) or 0))
  local width = 10
  local full = math.floor(v * width + 0.5)
  local spans = {
    { string.rep("█", full), group(el.tone, "Accent") },
    { string.rep("░", width - full), "Dim" },
  }
  if el.label then spans[#spans + 1] = { " " .. tostring(el.label), "Dim" } end
  return spans
end

function inline.hints(el)
  return { { tostring(el.text or ""), "Dim" } }
end

local block = {}

local function draw(el, width, F, out)
  if type(el) ~= "table" then return end
  local k = el.kind
  local start = #out
  if block[k] then
    block[k](el, width, F, out)
  elseif inline[k] then
    local spans, n = inline[k](el, F)
    add(out, wrap(spans, width))
    F.hit(start + 1, n)
  elseif k == nil then
    block.column(el, width, F, out)
  else
    out[#out + 1] = { { "unknown element " .. tostring(k), "ErrorMsg" } }
  end
end

function block.text(el, width, _, out)
  if el.truncate then
    out[#out + 1] = bone.text.clip(inline.text(el), math.max(width, 1))
  else
    add(out, wrap(inline.text(el), width))
  end
end

function block.column(el, width, F, out)
  for _, child in ipairs(E.children(el)) do draw(child, width, F, out) end
end

function block.row(el, width, F, out)
  local parts, one_line = {}, false
  local function flush()
    if #parts == 0 then return end
    if one_line then
      local others = 2 * (#parts - 1)
      for _, p in ipairs(parts) do
        if not p.cut then others = others + cells(p.spans) end
      end
      for _, p in ipairs(parts) do
        if p.cut then
          local room = math.max(1, width - others)
          p.spans = { { bone.text.truncate(p.spans[1][1], room), p.spans[1][2] } }
        end
      end
    end
    local spans, hits, col = {}, {}, 0
    for i, p in ipairs(parts) do
      if i > 1 then
        spans[#spans + 1] = { "  ", "Normal" }
        col = col + 2
      end
      local w = cells(p.spans)
      if p.n then hits[#hits + 1] = { col + 1, col + w, p.n } end
      for _, s in ipairs(p.spans) do spans[#spans + 1] = s end
      col = col + w
    end
    local line = #out + 1
    if one_line then
      out[#out + 1] = bone.text.clip(spans, math.max(width, 1))
    else
      add(out, wrap(spans, width))
    end
    for _, h in ipairs(hits) do F.hit(line, h[3], h[1], h[2]) end
    parts, one_line = {}, false
  end
  for _, child in ipairs(E.children(el)) do
    if type(child) == "table" and inline[child.kind] then
      local spans, n = inline[child.kind](child, F)
      local cut = child.kind == "text" and child.truncate
      parts[#parts + 1] = { spans = spans, n = n, cut = cut }
      one_line = one_line or cut
    else
      flush()
      draw(child, width, F, out)
    end
  end
  flush()
end

function block.section(el, width, F, out)
  if #out > 0 then out[#out + 1] = {} end
  if el.title then add(out, wrap({ { tostring(el.title), "ElementStrong" } }, width)) end
  block.column(el, width, F, out)
end

local function shifted(F, line, col, last)
  return setmetatable({
    hit = function(l, n, from, to)
      from, to = (from or 1) + col, to and (to + col) or math.huge
      F.hit(l + line, n, from, last and math.min(to, last) or to)
    end,
  }, { __index = F })
end

function block.split(el, width, F, out)
  local kids = E.children(el)
  local side, main = kids[1], kids[2]
  if width < 48 then
    draw(side, width, F, out)
    draw(main, width, F, out)
    return
  end
  local lw = math.min(32, math.floor(width * 0.35))
  local rw = width - lw - 3
  local left, right = {}, {}
  draw(side, lw, shifted(F, #out, 0, lw), left)
  draw(main, rw, shifted(F, #out, lw + 3, nil), right)
  for i = 1, math.max(#left, #right) do
    local line = fit(left[i] or {}, lw)
    line[#line + 1] = { " │ ", "WinSeparator" }
    for _, s in ipairs(fit(right[i] or {}, rw)) do line[#line + 1] = s end
    out[#out + 1] = line
  end
end

local function entry(el, i, first, spans, width, F, out, on)
  on = on or F.at(el, i)
  if on then
    for _, s in ipairs(first) do s[2] = "Selection" end
    for _, s in ipairs(spans) do s[2] = "Selection" end
  end
  local start = #out
  if el.truncate then spans = bone.text.clip(spans, math.max(width - cells(first), 1)) end
  local rest = { { string.rep(" ", cells(first)), on and "Selection" or "Normal" } }
  add(out, wrap(spans, width, { first = #first > 0 and first or nil, rest = #first > 0 and rest or nil,
    pad = on and "Selection" or nil }))
  for line = start + 1, #out do F.hit(line, F.n(el, i)) end
end

function block.list(el, width, F, out)
  local items = el.items or {}
  if #items == 0 then
    if el.empty then add(out, wrap({ { tostring(el.empty), "Dim" } }, width)) end
    return
  end
  local marks = false
  for _, it in ipairs(items) do marks = marks or it.on ~= nil end
  local owned = E.controlled(el)
  for i, it in ipairs(items) do
    local first = {}
    if (it.depth or 0) > 0 then first[#first + 1] = { string.rep("  ", it.depth), "Normal" } end
    if marks then first[#first + 1] = { it.on and "● " or "  ", "Accent" } end
    local rest = {}
    for _, b in ipairs(it.badges or {}) do
      rest[#rest + 1] = { " " .. inline.badge(b)[1][1], group(b.tone, "Dim") }
    end
    if it.detail then rest[#rest + 1] = { "  " .. tostring(it.detail), "Dim" } end
    local text = tostring(it.text or "")
    if el.truncate then
      local room = width - cells(first)
      text = bone.text.truncate(text, math.max(8, math.floor(room / 2), room - cells(rest)))
    end
    local spans = { { text, group(it.tone) } }
    add(spans, rest)
    entry(el, i, first, spans, width, F, out, owned and i == el.selected)
    if F.more(it) then
      local inside = {}
      draw(F.more(it), math.max(width - 2, 1), shifted(F, #out, 2, nil), inside)
      for _, line in ipairs(inside) do
        local moved = { { "  ", "Normal" } }
        add(moved, line)
        out[#out + 1] = moved
      end
    end
  end
end

local CHECK = {
  todo = { "· ", "Dim", "Normal" },
  active = { "▸ ", "Accent", "ElementStrong" },
  done = { "✓ ", "Success", "ElementDone" },
}

function block.checklist(el, width, F, out)
  for i, it in ipairs(el.items or {}) do
    local c = CHECK[it.state] or CHECK.todo
    entry(el, i, { { c[1], c[2] } }, { { tostring(it.text or ""), c[3] } }, width, F, out)
  end
end

local EIGHTHS = { "▏", "▎", "▍", "▌", "▋", "▊", "▉" }

function block.bars(el, width, F, out)
  local rows, names, labels = E.bars(el), 0, 0
  for _, r in ipairs(rows) do
    names = math.max(names, bone.text.width(r.text))
    labels = math.max(labels, bone.text.width(r.label))
  end
  names = math.min(names, math.max(8, math.floor(width * 0.4)))
  local room = math.max(1, width - names - labels - 2)
  for i, r in ipairs(rows) do
    local eighths = r.part > 0 and math.max(1, math.floor(r.part * room * 8 + 0.5)) or 0
    local bar = string.rep("█", math.floor(eighths / 8)) .. (EIGHTHS[eighths % 8] or "")
    local spans = fit({ { bone.text.truncate(r.text, names), r.on and "ElementStrong" or "Normal" } }, names)
    spans[#spans + 1] = { " ", "Normal" }
    for _, s in ipairs(fit({ { bar, group(r.tone, "Accent") } }, room)) do spans[#spans + 1] = s end
    spans[#spans + 1] = { string.rep(" ", labels - bone.text.width(r.label) + 1) .. r.label, r.on and "Normal" or "Dim" }
    if F.at(el, i) then
      for _, s in ipairs(spans) do s[2] = "Selection" end
    end
    out[#out + 1] = bone.text.clip(spans, math.max(width, 1))
    F.hit(#out, F.n(el, i))
  end
end

function block.table(el, width, F, out)
  local t = F.table(el)
  local widths, used = {}, -2
  for c, col in ipairs(t.columns) do
    widths[c], used = col.width, used + col.width + 2
  end
  if used > width and widths[t.widest] then widths[t.widest] = math.max(6, widths[t.widest] - (used - width)) end
  local function line(cells_of, hl_of, n_of)
    local spans, col = {}, 0
    for c, w in ipairs(widths) do
      local text = bone.text.truncate(cells_of(c), w)
      local pad = string.rep(" ", w - bone.text.width(text))
      if c > 1 then spans[#spans + 1], col = { "  ", "Normal" }, col + 2 end
      spans[#spans + 1] = { t.columns[c].number and pad .. text or text .. pad, hl_of(c) }
      if n_of then F.hit(#out + 1, n_of(c), col + 1, col + w) end
      col = col + w
    end
    out[#out + 1] = bone.text.clip(spans, math.max(width, 1))
  end
  line(function(c) return t.columns[c].text .. (t.columns[c].arrow or "") end,
    function(c) return F.at(el, "column" .. c) and "Selection" or t.columns[c].arrow and "Accent" or "Dim" end,
    function(c) return F.n(el, "column" .. c) end)
  for _, r in ipairs(t.rows) do
    local on = F.at(el, r.i)
    line(function(c) return r[c].text end, function(c)
      return on and "Selection" or r.i == el.current and "ElementStrong" or group(r[c].tone)
    end)
    F.hit(#out, F.n(el, r.i))
  end
  if #t.rows == 0 and el.empty then add(out, wrap({ { tostring(el.empty), "Dim" } }, width)) end
end

local DOTS = { { 1, 2, 4, 64 }, { 8, 16, 32, 128 } }

local function legend(chart)
  local spans = {}
  for _, s in ipairs(chart.series) do
    if s.title then
      spans[#spans + 1] = { (#spans > 0 and "  " or "") .. "● ", group(s.tone) }
      spans[#spans + 1] = { s.title, "Dim" }
    end
  end
  return spans
end

function block.chart(el, width, _, out)
  local chart = chart_of(el)
  local names = legend(chart)
  if #names > 0 then add(out, wrap(names, width)) end
  local top, bottom = chart.top, chart.bottom
  local gutter = math.max(#top, #bottom)
  local w, h = math.max(4, width - gutter - 1), math.max(2, math.floor(tonumber(el.height) or 8))
  local grid = {}
  for row = 1, h do grid[row] = {} end
  for _, s in ipairs(chart.series) do
    local last
    for x = 0, chart.count > 0 and w * 2 - 1 or -1 do
      local part = chart.at(s, x / (w * 2 - 1))
      local y = part and math.floor((1 - part) * (h * 4 - 1) + 0.5)
      local from = y and last and (last < y and last + 1 or last > y and last - 1) or y
      for at = y and math.min(from, y) or 1, y and math.max(from, y) or 0 do
        local row, col = grid[math.floor(at / 4) + 1], math.floor(x / 2) + 1
        row[col] = row[col] or {}
        row[col][DOTS[x % 2 + 1][at % 4 + 1]], row[col].hl = true, group(s.tone)
      end
      last = y
    end
  end
  for row = 1, h do
    local name = row == 1 and top or row == h and bottom or ""
    local spans = { { string.rep(" ", gutter - #name) .. name .. " ", "Dim" } }
    for col = 1, w do
      local c, dots = grid[row][col], 0
      for dot in pairs(c or {}) do dots = dots + (tonumber(dot) or 0) end
      spans[#spans + 1] = c and { "\226" .. string.char(160 + math.floor(dots / 64), 128 + dots % 64), c.hl } or { " ", "Normal" }
    end
    out[#out + 1] = spans
  end
  local axis = string.rep(" ", gutter + 1)
  local ticks = chart.ticks(w, bone.text.width, 2)
  for _, t in ipairs(ticks) do axis = axis .. string.rep(" ", t.x + gutter + 1 - bone.text.width(axis)) .. t.text end
  if #ticks > 0 then out[#out + 1] = bone.text.clip({ { axis, "Dim" } }, math.max(width, 1)) end
end

function block.draw(el, width, _, out)
  for _, line in ipairs(drawing(el, width)) do out[#out + 1] = bone.text.clip(line, math.max(width, 1)) end
end

function block.tabs(el, width, F, out)
  local spans, col, line = {}, 0, #out + 1
  for i, name in ipairs(el.names or {}) do
    if i > 1 then
      spans[#spans + 1] = { " ", "Normal" }
      col = col + 1
    end
    local hl = F.at(el, i) and "Selection" or i == el.current and "Accent" or "Dim"
    local text = " " .. tostring(name) .. " "
    local w = bone.text.width(text)
    F.hit(line, F.n(el, i), col + 1, col + w)
    spans[#spans + 1] = { text, hl }
    col = col + w
  end
  add(out, wrap(spans, width))
end

function block.field(el, width, F, out)
  local on = F.at(el)
  local value, editing = F.field(el)
  local shown, hl = value, "Normal"
  if editing then
    shown = value .. "▏"
  elseif value == "" then
    shown, hl = tostring(el.empty or ""), "Dim"
  end
  local start = #out
  local label = { { tostring(el.label or "") .. ": ", on and "Selection" or "Dim" } }
  local first = true
  for text in (shown .. "\n"):gmatch("(.-)\n") do
    local spans = { { text, on and "Selection" or hl } }
    local rest = { { string.rep(" ", cells(label)), on and "Selection" or "Normal" } }
    add(out, wrap(spans, width, { first = first and label or rest, rest = rest, pad = on and "Selection" or nil }))
    first = false
  end
  for line = start + 1, #out do F.hit(line, F.n(el)) end
  if (on or editing) and el.hint then add(out, wrap({ { "  " .. tostring(el.hint), "Dim" } }, width)) end
end

function block.diff(el, width, _, out)
  local rows = el.rows or {}
  local shown, cut = rows, 0
  if el.cap and not el.expanded and #rows > el.cap then
    shown, cut = {}, #rows - el.cap
    for i = 1, el.cap do shown[i] = rows[i] end
  end
  local digits = 1
  if el.numbers then
    for _, r in ipairs(shown) do
      digits = math.max(digits, #tostring(r.old or ""), #tostring(r.new or ""))
    end
  end
  local numbers = el.numbers and width >= 24 + 2 * digits
  for _, r in ipairs(shown) do
    if r.separator then
      out[#out + 1] = { { "···", "Dim" } }
    elseif not r.sign then
      add(out, wrap({ { tostring(r.text or ""):gsub("\t", "    "), group(r.tone, "Dim") } }, width))
    else
      local hl, mark = "Dim", " "
      if r.sign == "+" then hl, mark = "DiffAdd", "+" elseif r.sign == "-" then hl, mark = "DiffDelete", "-" end
      local gutter = mark .. " "
      if numbers then
        gutter = string.format("%" .. digits .. "s %" .. digits .. "s %s ", r.old or "", r.new or "", mark)
      end
      local text = tostring(r.text or ""):gsub("\t", "    ")
      local band = mark ~= " " and hl or nil
      add(out, wrap({ { text, hl } }, width, {
        first = { { gutter, band or "Dim" } },
        rest = { { string.rep(" ", bone.text.width(gutter)), band or "Dim" } },
        pad = band,
      }))
    end
  end
  if cut > 0 then
    out[#out + 1] = { { "⋯ " .. cut .. " more line" .. (cut == 1 and "" or "s"), "Dim" } }
  end
end

function block.code(el, width, _, out)
  for line in (tostring(el.text or "") .. "\n"):gmatch("(.-)\n") do
    out[#out + 1] = { { bone.text.truncate(line:gsub("\t", "    "), width), "MdCodeBlock" } }
  end
end

function block.markdown(el, width, _, out)
  add(out, bone.ui.markdown(tostring(el.text or ""), math.max(width, 1), ""))
end

function block.image(el, width, F, out)
  local on = F.at(el)
  local start = #out
  local spans = { { "□ " .. tostring(el.alt or ""), on and "Selection" or group(el.tone, "Dim") } }
  if el.detail then spans[#spans + 1] = { "  " .. tostring(el.detail), on and "Selection" or "Dim" } end
  add(out, wrap(spans, width, { pad = on and "Selection" or nil }))
  for line = start + 1, #out do F.hit(line, F.n(el)) end
end

function block.divider(_, width, _, out)
  out[#out + 1] = { { string.rep("─", math.max(width, 1)), "WinSeparator" } }
end

function M.render(tree, width, F)
  local out = {}
  draw(tree, width, F, out)
  return out
end

return M
