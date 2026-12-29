local M = {}

local style = require("bone.nodes.style")

local function extend(node, o)
  for k, v in pairs(o or {}) do
    if type(k) ~= "number" then node[k] = v end
  end
  for _, child in ipairs(o or {}) do node[#node + 1] = child end
  return node
end
M.extend = extend

function M.press(node, click, _, hover)
  node.on_click = click
  node.cursor = node.cursor or "pointer"
  node.transition = node.transition or style.motion.base
  if hover ~= false and node.hover == nil then node.hover = { bg = style.hover() } end
  return style.finish(node)
end

function M.title(text)
  return style.finish({
    text = text, hl = "Normal", bold = true, size = style.size.lead, letter_spacing = -0.1,
    padding = { 2, style.inset }, margin = style.margin(0, 6),
  })
end

function M.note(text, margin, hl)
  local m = margin or { 10, 0 }
  return style.finish({
    text = text, hl = hl or "Dim", size = style.size.small,
    padding = { 4, style.inset }, margin = style.margin(m[1], m[2]),
  })
end

function M.heading(text)
  return style.finish({
    text = text, hl = "Dim", medium = true, size = style.size.small,
    padding = { 2, style.inset }, margin = style.margin(6, 2),
  })
end

local MARK = { done = { "check", "DiffAdd" }, failed = { "close", "ErrorMsg" }, active = { "chevron_right", "Accent" } }
function M.mark(state, hl)
  local m = MARK[state]
  return {
    width = 14, height = 16, shrink = 0, direction = "row", justify = "center", align = "center",
    m and require("bone.nodes.icons").node(m[1], { size = 12, hl = hl or m[2], width = 2 })
      or { width = 4, height = 4, radius = 2, bg = style.alpha(hl or "Dim", "ff", "fg", "#7a7a7a") },
  }
end

function M.link(text, click, o)
  return M.press(extend({
    text = text, hl = "Accent", size = style.size.caption, hover = { opacity = 0.75 },
  }, o), click)
end

function M.pill(text, o)
  return style.finish(extend({
    text = text, size = style.size.micro, medium = true, hl = "Muted", bg = "Selection",
    radius = style.radius.sm, padding = { 2, 7 }, wrap = false,
  }, o))
end

function M.divider(o)
  return style.finish(extend({
    height = 1, bg = style.alpha("PromptBorder", "", "fg", "#3a3a3a"), margin = { 6, 0, 6, 0 },
  }, o))
end

function M.surface(o)
  return style.finish(extend({
    direction = "column", bg = "Panel", border = 1, border_color = "PromptBorder",
    radius = style.radius.xl,
  }, o))
end

function M.card(o)
  return style.finish(extend({
    direction = "column", bg = "InputBackground", border = 1, border_color = "PromptBorder",
    radius = style.radius.round, shadow = style.shadow.bubble,
  }, o))
end

function M.entry(on, children, click)
  local node = {
    direction = "column", bg = on and "Selection" or nil, radius = style.radius.lg,
    padding = { 5, 10 },
    transition = style.motion.base,
    hover = click and not on and { bg = style.hover() } or nil,
  }
  for _, c in ipairs(children) do node[#node + 1] = c end
  if click then M.press(node, click, nil, false) end
  return style.finish(node)
end

function M.button(label, click, primary, on, o)
  local fill = primary and style.alpha("Normal", "ff", "fg", "TextSelection") or "Selection"
  local ink = primary and style.alpha("Normal", "ff", "bg", nil) or nil
  return style.finish(M.press(extend({
    text = label, size = style.size.body, medium = true, hl = (primary and not ink) and "Accent" or "Normal",
    color = ink, bg = fill, radius = style.radius.lg, padding = { 7, 14 },
    border = 1, border_color = on and (primary and "PromptBorder" or "Muted") or "transparent",
    transition = style.motion.slow, hover = { opacity = 0.85 },
  }, o), click, nil, false))
end

function M.delete_button(hints, click)
  local word = (" · " .. (hints or "")):match(" · del (%a+)") or "delete"
  return M.button(word:sub(1, 1):upper() .. word:sub(2), click, false, false, { hl = "ErrorMsg", shrink = 0 })
end

function M.icon_button(glyph, label, click, o)
  o = o or {}
  local box = o.box or 22
  local icons = require("bone.nodes.icons")
  local mark = icons.has(glyph) and icons.node(glyph, { size = o.size or 16, hl = o.hl or "Dim" })
    or { text = glyph, size = o.size or style.size.caption, hl = o.hl or "Dim" }
  local node = {
    width = box, height = box, radius = o.radius or style.radius.sm,
    direction = "row", justify = "center", align = "center",
    tooltip = label, transition = style.motion.fast,
    hover = { bg = "Selection", color = "Normal" },
    mark,
  }
  o = extend({}, o)
  o.box, o.size, o.hl = nil, nil, nil
  return style.finish(M.press(extend(node, o), click, nil, false))
end

local copied_at = {}

M.copied_ms = 1500

function M.copied(key)
  local at = copied_at[key]
  if at and bone.now() - at < M.copied_ms then return true end
  copied_at[key] = nil
  return false
end

function M.copy_button(text, key, redraw, o)
  o = extend({}, o or {})
  redraw = redraw or function() bone.gui.invalidate() end
  local label = o.label or "Copy"
  o.label = nil
  local done = M.copied(key)
  if done then o.hl, o.hover = "DiffAdd", { bg = "Selection" } end
  return M.icon_button(done and "check" or "copy", done and "Copied" or label, function()
    bone.clipboard.copy(type(text) == "function" and text() or text)
    copied_at[key] = bone.now()
    redraw()
    bone.defer(M.copied_ms + 20, redraw)
  end, o)
end

function M.switch(on, click)
  local fill = on and style.alpha("Normal", "ff", "fg", "TextSelection") or style.alpha("PromptBorder", "ff", "fg", "Selection")
  local knob = on and style.alpha("Normal", "ff", "bg", "Normal") or style.alpha("Dim", "ff", "fg", "Normal")
  local node = style.finish({
    width = 30, height = 18, radius = 9, padding = 2, shrink = 0, bg = fill,
    direction = "row", justify = on and "end" or "start", align = "center",
    transition = style.motion.slow,
    { width = 14, height = 14, radius = 7, bg = knob },
  })
  if click then M.press(node, click, nil, false) end
  return node
end

function M.checkbox(on, o)
  local fill = on and style.alpha("Normal", "ff", "fg", "TextSelection") or nil
  return style.finish(extend({
    width = 14, height = 14, radius = 4, shrink = 0, bg = fill, justify = "center", align = "center",
    border = 1, border_color = fill or "Muted",
    on and require("bone.nodes.icons").node("check", { size = 10, width = 2.4,
      hl = style.alpha("Normal", "ff", "bg", "#000000") }) or nil,
  }, o))
end

function M.checklist(items, o)
  local list = extend({ direction = "column", gap = 3 }, o)
  for _, it in ipairs(items) do
    local done, active = it.state == "done", it.state == "active"
    list[#list + 1] = {
      direction = "row", gap = 6, align = "start",
      M.mark(it.state),
      { text = tostring(it.text or ""), hl = done and "Dim" or "Normal", size = style.size.body,
        bold = active or nil, strike = done or nil, grow = 1, width = 0 },
    }
  end
  return style.finish(list)
end

local function segment(text, on, pick, o)
  return style.finish(M.press(extend({
    text = text, size = style.size.small, medium = on, hl = on and "Normal" or "Muted",
    padding = { 4, 10 }, radius = style.radius.sm, bg = on and "Selection" or nil,
    hover = not on and { color = "Normal" } or nil,
    transition = style.motion.slow,
  }, o), function() if not on then pick() end end, nil, false))
end

function M.segmented(names, current, pick, o)
  local item = o and o.item
  local row = extend({
    direction = "row", gap = 2, padding = 2, radius = style.radius.md, bg = "Normal",
    border = 1, border_color = "WinSeparator", align_self = "start",
  }, o)
  row.item = nil
  for i, name in ipairs(names) do
    row[#row + 1] = segment(name, i == current, function() pick(i) end, item)
  end
  return style.finish(row)
end

function M.tabs(names, current, pick, o)
  local seg = M.segmented(names, current, function(i) pick(i) end, o)
  local margin = seg.margin
  seg.margin = nil
  return { direction = "row", margin = margin or style.margin(0, 6), padding = { 0, style.inset - 2 }, seg }
end

function M.dialog_head(title, o)
  o = o or {}
  return style.finish({
    direction = "row", align = "center", gap = style.space.md, shrink = 0, min_height = 30, margin = { 0, 0, 6, 0 },
    { text = title, hl = "Normal", bold = true, size = style.size.lead, grow = 1, width = 0, wrap = false,
      text_overflow = "ellipsis", padding = { 0, style.inset } },
    o.tabs and M.segmented(o.tabs, o.tab, o.pick) or nil,
    o.close and M.icon_button("close", "Close (esc)", o.close, { box = 28, size = 15, radius = style.radius.md }) or nil,
  })
end

function M.search_box(query, o)
  local shown = o.typing and (query .. "▏") or (query ~= "" and query or (o.placeholder or "Search"))
  return M.press({
    direction = "row", align = "center", gap = 8, shrink = 0, height = 32, margin = { 0, 0, 6, 0 },
    padding = { 0, style.inset }, bg = "InputBackground", radius = style.radius.md, border = 1,
    border_color = o.typing and "Muted" or "PromptBorder", cursor = "text",
    require("bone.nodes.icons").node("search", { size = 15, hl = "Dim" }),
    { text = shown, hl = (o.typing or query ~= "") and "Normal" or "Dim", size = style.size.body, grow = 1, width = 0,
      wrap = false, text_overflow = "ellipsis" },
    (query ~= "" and o.clear) and M.icon_button("close", "Clear the search", o.clear, { box = 20, size = 13 })
      or (o.key and not o.typing and M.keycap(o.key)) or nil,
  }, o.click, nil, false)
end

function M.field(label, value, o)
  o = o or {}
  local shown = o.editing and (value .. (o.selected and "" or "▏")) or (value ~= "" and value or (o.empty or ""))
  local box = style.finish({
    text = not o.input and shown or nil, size = style.size.body,
    hl = (value == "" and not o.editing and not o.input) and "Dim" or "Normal",
    bg = o.selected and "TextSelection" or "InputBackground", radius = style.radius.lg, padding = { 6, 12 },
    border = 1, border_color = o.on and "Accent" or "PromptBorder", transition = style.motion.base,
  })
  for k, v in pairs(o.input or {}) do box[k] = v end
  if o.input then box.text_input.placeholder, box.focus = o.empty, { border_color = "Accent" } end
  return style.finish({
    direction = "column", margin = { 0, 0, 9, 0 }, padding = { 0, style.inset },
    cursor = o.click and "pointer" or nil, on_click = o.click,
    style.finish({ text = label, size = style.size.small, hl = o.on and "Accent" or "Dim", margin = { 0, 0, 3, 0 } }),
    box,
    o.on and o.hint and style.finish({ text = o.hint, size = style.size.small, hl = "Dim", margin = { 4, 0, 0, 0 } }) or nil,
  })
end

function M.detail(content, hl)
  local node = { height = 2 * math.ceil(style.size.small * 1.35) + 8, padding = { 4, style.inset }, overflow = "hidden",
    direction = "column", justify = "center", shrink = 0 }
  if type(content) == "table" then
    node[1] = content
  elseif content and content ~= "" then
    local room = style.dialog.inner or style.dialog.width
    local fit = math.floor(2 * (room - 2 * style.inset - 40) / (style.size.small * 0.55))
    if #content > fit then
      content = content:sub(1, fit):gsub("%s+%S*$", "") .. "…"
    end
    node[1] = { text = content, hl = hl or "Dim", size = style.size.small }
  end
  return style.finish(node)
end

local KEYS = {
  enter = 1, esc = 1, space = 1, tab = 1, ["↑↓"] = 1, ["←→"] = 1, ["↑"] = 1, ["↓"] = 1, ["←"] = 1,
  ["→"] = 1, up = 1, down = 1, left = 1, right = 1, pageup = 1, pagedown = 1, home = 1, ["end"] = 1,
  backspace = 1, delete = 1, del = 1, wheel = 1,
}

local function is_key(k)
  return KEYS[k] ~= nil or #k == 1 or k:match("^%a+%+.+$") ~= nil or k:match("^[fF]%d%d?$") ~= nil
end

function M.keycap(key)
  if key ~= "↑↓" then
    key = require("bone.keylabel").format(key)
  end
  local cap = {
    text = key, size = style.size.micro, font = "mono", hl = "Dim", wrap = false,
    border = 1, border_color = "PromptBorder", radius = style.radius.sm - 2, padding = { 1, 5 },
  }
  if key == "↑↓" then
    local icons = require("bone.nodes.icons")
    cap.text, cap.direction, cap.align, cap.height = nil, "row", "center", 18
    cap[1], cap[2] = icons.node("arrow_up", { size = 10 }), icons.node("arrow_down", { size = 10 })
  end
  return style.finish(cap)
end

function M.hints(text, margin)
  local m = margin or { 8, 0 }
  local row = {
    direction = "row", flex_wrap = true, gap = 14, row_gap = 4, align = "center",
    padding = { 2, style.inset }, margin = style.margin(m[1], m[2]),
  }
  for part in (text .. " · "):gmatch("(.-) · ") do
    local key, what = part:match("^(%S+)%s+(.*)$")
    if key and is_key(key) then
      local esc = key:lower() == "esc"
      row[#row + 1] = {
        direction = "row", gap = 6, align = "center", grow = esc and 1 or nil, justify = esc and "end" or nil,
        M.keycap(key),
        { text = what, size = style.size.small, hl = "Dim" },
      }
    elseif part ~= "" then
      row[#row + 1] = { text = part, size = style.size.small, hl = "Dim" }
    end
  end
  return style.finish(row)
end

function M.diff(rows, o)
  o = o or {}
  if #rows == 0 then return nil end
  local shown, cut = rows, 0
  if o.cap and not o.expanded and #rows > o.cap then
    shown, cut = {}, #rows - o.cap
    for i = 1, o.cap do shown[i] = rows[i] end
  end
  local size = o.size or style.size.small
  local digits = 1
  if o.numbers then
    for _, r in ipairs(shown) do
      digits = math.max(digits, #tostring(r.old or ""), #tostring(r.new or ""))
    end
  end
  local block = { direction = "column", padding = { 6, 0 }, font = "mono", size = size }
  local function add(text, hl, bg, py)
    block[#block + 1] = style.finish({
      bg = bg, padding = { py or 1, 12 },
      { text = text, hl = hl, font = "mono", size = size, selectable = true },
    })
  end
  for _, r in ipairs(shown) do
    if r.separator then
      add("···", "Dim", nil, 6)
    elseif not r.sign then
      add(tostring(r.text or ""):gsub("\t", "    "), r.hl or "Dim", nil, 4)
    else
      local hl, mark = "Dim", " "
      if r.sign == "+" then hl, mark = "DiffAdd", "+" elseif r.sign == "-" then hl, mark = "DiffDelete", "-" end
      local bg = mark ~= " " and hl or nil
      local text = tostring(r.text or ""):gsub("\t", "    ")
      if o.numbers then
        block[#block + 1] = style.finish({
          direction = "row", align = "start", bg = bg, padding = { 1, 12 },
          { text = string.format("%" .. digits .. "s %" .. digits .. "s %s ", r.old or "", r.new or "", mark),
            hl = bg and hl or "Dim", font = "mono", size = size, wrap = false, shrink = 0 },
          { text = text, hl = hl, font = "mono", size = size, grow = 1, width = 0, selectable = true },
        })
      else
        add("  " .. mark .. " " .. text, hl, bg)
      end
    end
  end
  if cut > 0 then add("⋯ " .. cut .. " more line" .. (cut == 1 and "" or "s"), "Dim", nil, 4) end
  return style.finish(block)
end

local shown = {}

function M.footer(node)
  node.shrink = 0
  return { direction = "column", shrink = 0, margin = { 4, -style.inset - 4, 0, -style.inset - 4 },
    padding = { 6, style.inset + 4, 0, style.inset + 4 }, border = { 1, 0, 0, 0 }, border_color = "WinSeparator",
    node }
end

function M.list(id, items, selected, opts)
  opts = opts or {}
  if selected and shown[id] ~= selected then
    if bone.gui.scroll_item(id, selected, "nearest") then shown[id] = selected end
  end
  local list = {
    id = id, grow = 1, fit = opts.fit,
    padding = opts.footer and { 0, 10, not opts.fit and 24 or 0, 0 } or nil,
    list = { count = #items, estimate = opts.estimate or 56, key = id, item = function(i) return items[i] end, fit = opts.fit },
  }
  if not opts.footer then return list end
  opts.footer = M.footer(opts.footer)
  local clear, solid = style.alpha("Panel", "00", "bg"), style.alpha("Panel", "ff", "bg")
  if clear and solid and not opts.fit then
    list = { grow = 1, direction = "column", list,
      { position = "absolute", left = 0, right = 0, bottom = 0, height = 20, z = 1, gradient = { clear, solid } } }
  end
  return { grow = 1, direction = "column", fit = opts.fit, list, opts.footer }
end

M.spin = { dots = 10, interval = 100 }

function M.spinner(side, color)
  local s = M.spin
  local base = color or "Normal"
  local trail = {
    style.alpha(base, "cc", "fg", "Dim"), style.alpha(base, "88", "fg", "Dim"),
    style.alpha(base, "55", "fg", "Dim"),
  }
  local rest = style.alpha(base, "30", "fg", "Dim")
  local lead = color or "ToolRunning"
  return {
    width = side, height = side,
    canvas = {
      fps = 2000 / s.interval,
      draw = function(ctx)
        local draw, dots, count = bone.gui.draw, {}, s.dots
        local head = math.floor(ctx.time * 1000 / s.interval) % count
        local c, radius = side / 2, side * 0.34
        for i = 0, count - 1 do
          local angle = (i / count) * math.pi * 2 - math.pi / 2
          local behind = (head - i) % count
          dots[#dots + 1] = draw.circle({
            x = c + math.cos(angle) * radius,
            y = c + math.sin(angle) * radius,
            r = behind == 0 and 2.4 or 1.5,
            fill = behind == 0 and lead or trail[behind] or rest,
          })
        end
        return dots
      end,
    },
  }
end

local DOT = {
  waiting = { "SessionWaiting", "Waiting for you" },
  running = { "SessionRunning", "Running" },
  unread = { "SessionUnread", "New since you looked" },
}

function M.status_dot(state, o)
  local d = DOT[state]
  if not d then return nil end
  o = o or {}
  local size = o.size or 6
  local color = style.alpha(d[1], "", "fg", "#ededed")
  local function fill(a) return ("%s%02x"):format(color, math.floor(math.max(0, math.min(1, a)) * 255)) end
  local tooltip = o.tooltip == nil and d[2] or o.tooltip or nil
  local r = size / 2
  local animate = state == "waiting" or state == "running"
  return {
    width = size, height = size, shrink = 0, tooltip = tooltip,
    canvas = { fps = animate and 20 or nil, draw = function(ctx)
      local a = 1
      if state == "running" then a = 0.675 + 0.325 * math.sin(ctx.time * 3.5)
      elseif state == "waiting" then a = 0.6 + 0.4 * math.cos(ctx.time * 2 * math.pi / 1.4) end
      return { bone.gui.draw.circle({ x = r, y = r, r = r, fill = fill(a) }) }
    end },
  }
end

return M
