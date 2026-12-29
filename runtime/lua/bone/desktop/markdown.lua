local M = {}

local style = require("bone.nodes.style")
local inline = require("bone.inline")

M.text_size = style.size.text
M.small_size = style.size.caption
M.line_height = 22

local BAR = { width = 3, inset = 2 }

function M.text(spans, opts)
  opts = opts or {}
  return style.finish({
    spans = spans, size = opts.size, font = opts.font, hl = opts.hl, selectable = true,
    line_height = opts.line_height,
    margin = (opts.gap or 0) > 0 and { opts.gap, 0, 0, 0 } or nil,
    padding = (opts.indent or 0) > 0 and { 0, 0, 0, opts.indent } or nil,
  })
end

function M.band(spans, opts)
  opts = opts or {}
  local pad = opts.pad or 8
  local text = M.text(spans, { size = opts.size, font = opts.font or "mono" })
  if opts.scroll then
    text.wrap, text.shrink, text.margin = false, 0, { 0, 0, pad, 0 }
    text = { id = opts.scroll, direction = "row", overflow = "scroll", scrollbar = BAR, text }
  end
  return style.finish({
    bg = opts.bg or "CodeBlock", radius = opts.radius or style.radius.sm,
    padding = { pad, pad, opts.scroll and 0 or pad, pad },
    margin = { opts.gap or 0, 0, 0, opts.indent or 0 },
    text,
  })
end

function M.spans(list, group)
  local out = {}
  for _, s in ipairs(list or {}) do
    local hl = group
    if s.link then
      hl = "MdLink"
    elseif s.code then
      hl = "MdCode"
    elseif s.bold then
      hl = "MdBold"
    elseif s.italic then
      hl = "MdItalic"
    end
    out[#out + 1] = { text = s.text, hl = hl, color = s.color, bold = s.bold, italic = s.italic, code = s.code,
      link = s.link }
  end
  return out
end

local function table_widths(rows, size)
  local function px(text, code, bold)
    return #text * size * (code and 0.6 * 0.9 or bold and 0.56 or 0.52)
  end
  local widths = {}
  for i, row in ipairs(rows) do
    for j, cell in ipairs(row) do
      local w = widths[j] or { word = 24, full = 24 }
      widths[j] = w
      local full = 0
      for _, s in ipairs(cell) do
        local text = s.text or ""
        local bold = s.bold or i == 1
        full = full + px(text, s.code, bold)
        for word in text:gmatch("%S+") do
          w.word = math.max(w.word, px(word, s.code, bold) + (s.code and 8 or 0))
        end
      end
      w.full = math.max(w.full, full + 8)
    end
  end
  for _, w in pairs(widths) do
    w.word = math.ceil(w.word * 1.08)
    w.full = math.max(w.word, math.ceil(math.min(w.full * 1.08, 480)))
  end
  return widths
end

local pictures = {}
local PIC_W, PIC_H = 480, 360
local RETRY_MS = 5000
local IMAGE_EXT = { png = true, jpg = true, jpeg = true, webp = true }

local function is_local(src)
  return type(src) == "string" and (src:find("^~?/") or src:find("^%a:[/\\]")) ~= nil
end

local function bare_text(spans)
  local t = ""
  for _, s in ipairs(spans) do
    if s.link then return "" end
    t = t .. (s.text or "")
  end
  return t:match("^%s*(.-)%s*$")
end

local function bare_path(t)
  if not is_local(t) or t:find("%s") then return nil end
  local ext = t:match("%.(%w+)$")
  return ext and IMAGE_EXT[ext:lower()] and t or nil
end

local function take_images(spans)
  local rest, found, i = {}, {}, 1
  while i <= #spans do
    local s, nx = spans[i], spans[i + 1]
    if nx and nx.link and is_local(nx.link) and not s.link and not s.code and (s.text or ""):sub(-1) == "!" then
      if #s.text > 1 then
        local copy = {}
        for k, v in pairs(s) do copy[k] = v end
        copy.text = s.text:sub(1, -2)
        rest[#rest + 1] = copy
      end
      found[#found + 1] = { src = nx.link, alt = nx.text }
      i = i + 2
    else
      rest[#rest + 1] = s
      i = i + 1
    end
  end
  local any = false
  for _, s in ipairs(rest) do any = any or (s.text or ""):match("%S") ~= nil end
  return any and rest or {}, found
end

local function picture(src, alt, redraw)
  local p = pictures[src]
  if p and p.error and bone.now() - (p.at or 0) > RETRY_MS then p = nil end
  if not p then
    p = { waiting = {} }
    pictures[src] = p
    bone.rpc.call("image/attach", { path = src }, function(ref, err)
      if type(ref) == "table" and ref.id then
        p.ref = ref
      else
        p.error = type(err) == "table" and tostring(err.message or "no picture") or tostring(err or "no picture")
        p.at = bone.now()
      end
      local waiting = p.waiting
      p.waiting = nil
      for _, r in ipairs(waiting) do pcall(r) end
      bone.gui.invalidate()
    end)
  end
  if p.waiting and redraw then p.waiting[#p.waiting + 1] = redraw end
  local name = (alt ~= nil and alt ~= "") and alt or src
  local ref = p.ref
  local w, h = ref and tonumber(ref.width) or 0, ref and tonumber(ref.height) or 0
  if ref and w > 0 and h > 0 then
    local k = math.min(1, PIC_W / w, PIC_H / h)
    return style.finish({
      width = math.max(1, math.floor(w * k)), max_width = "100%", aspect_ratio = w / h, shrink = 1,
      radius = style.radius.md, cursor = "pointer",
      on_click = function() bone.gui.preview({ id = ref.id, name = name, width = w, height = h }) end,
      image = { id = ref.id, width = w, height = h, fit = "contain" },
    })
  end
  local say = p.error and ("[Image: " .. name .. " · " .. p.error .. "]") or ("Loading image: " .. name .. "…")
  return { text = say, hl = "Dim", size = M.small_size, selectable = true }
end

local function paragraphs(text, group, id, width, redraw, images)
  group = group or "Normal"
  local out, gap, scrolls = {}, 0, 0
  local function scroll_id()
    scrolls = scrolls + 1
    return id and (id .. ":" .. scrolls)
  end
  local function add(p)
    p.gap = (p.gap or 0) + gap
    gap = 0
    out[#out + 1] = p
  end
  local last
  for _, b in ipairs(bone.markdown.parse(text)) do
    local k = b.kind
    local found
    if images and (k == "paragraph" or k == "item" or k == "quote") then
      b.spans, found = take_images(b.spans or {})
      local alone = k == "paragraph" and #found == 0 and bare_text(b.spans) or ""
      local path, panel = bare_path(alone), inline.at(alone)
      if panel then
        add({ node = panel.node(width), gap = 6 })
        k = "images"
      end
      if path then b.spans, found = {}, { { src = path, alt = "" } } end
      if #b.spans == 0 and #found > 0 then k = "images" end
    end
    if k == "images" then
    elseif k == "paragraph" and last == "paragraph" and #out > 0 then
      local prev = out[#out].spans
      prev[#prev + 1] = { text = " ", hl = group }
      for _, s in ipairs(M.spans(b.spans, group)) do prev[#prev + 1] = s end
    elseif k == "paragraph" then
      local heads = #b.spans == 1 and b.spans[1].bold
      add({ spans = M.spans(b.spans, group), gap = #out > 0 and (heads and 12 or 4) or 0, prose = true })
    elseif k == "heading" then
      local size = ({ 22, 19, 17 })[b.level] or M.text_size + 1
      add({ spans = M.spans(b.spans, "MdHeading"), size = size, gap = #out > 0 and 18 or 0 })
    elseif k == "item" then
      local marker = b.ordered and b.marker or "•"
      local indent = 10 + 16 * math.floor((b.indent or 0) / 2)
      local body = { { text = "\u{200B}", hl = group } }
      for _, s in ipairs(M.spans(b.spans, group)) do body[#body + 1] = s end
      add({ gap = 2, node = {
        direction = "row", align = "start", padding = { 0, 0, 0, indent }, line_height = M.line_height,
        { text = marker, hl = "MdBullet", size = M.text_size, width = b.ordered and (#marker * 9 + 6) or 14,
          shrink = 0, wrap = false },
        style.finish({ spans = body, size = M.text_size, selectable = true, grow = 1, width = 0 }),
      } })
    elseif k == "quote" then
      add({ spans = M.spans(b.spans, "MdQuote"), indent = 14, gap = 4, prose = true })
    elseif k == "code" then
      local body = {}
      local colored = require("bone.code").highlight(b.lang, b.lines or {})
      for n, l in ipairs(b.spans or {}) do
        if n > 1 then body[#body + 1] = { text = "\n", hl = "MdCodeBlock" } end
        for _, s in ipairs(colored and colored[n] or l) do
          body[#body + 1] = { text = s.text or s[1], hl = s[2] or "MdCodeBlock", color = s.color }
        end
      end
      if #body == 0 then body[1] = { text = "", hl = "MdCodeBlock" } end
      local lang = type(b.lang) == "string" and b.lang ~= "" and b.lang ~= "text" and b.lang or nil
      add({ spans = body, size = M.small_size, band = true, gap = 6, scroll = scroll_id(),
        code = { text = table.concat(b.lines or {}, "\n"), lang = lang } })
    elseif k == "table" then
      local col = style.finish({ direction = "column", border = 1, border_color = "WinSeparator",
        radius = style.radius.md, overflow = "hidden" })
      local widths = table_widths(b.rows or {}, M.small_size)
      local numeric = {}
      for j in pairs(widths) do
        local any, all = false, true
        for i, row in ipairs(b.rows or {}) do
          if not (b.header and i == 1) and row[j] then
            local t = ""
            for _, sp in ipairs(row[j]) do t = t .. (sp.text or "") end
            t = t:gsub("^%s+", ""):gsub("%s+$", "")
            if t ~= "" and t ~= "—" and t ~= "-" then
              any = true
              all = all and t:match("^[~≈<>%+%-]?[%d][%d.,]*%s*[%%kKmMbB]?$") ~= nil
            end
          end
        end
        numeric[j] = any and all
      end
      local count = #(b.rows or {})
      for i, row in ipairs(b.rows or {}) do
        local head = b.header and i == 1
        local line = style.finish({ direction = "row", gap = 16, align = "start", padding = { 7, 12 },
          bg = head and "InputBackground" or nil,
          border = i < count and { 0, 0, 1, 0 } or nil, border_color = i < count and "WinSeparator" or nil })
        for j, cell in ipairs(row) do
          local spans = M.spans(cell, head and "Dim" or "MdTable")
          if head then
            for _, s in ipairs(spans) do s.medium, s.hl = true, s.code and s.hl or "Dim" end
          end
          table.insert(spans, 1, { text = "\u{200B}", hl = "MdTable" })
          local node = {
            spans = spans,
            size = M.small_size, selectable = true,
          }
          local w = widths[j]
          node.width, node.grow, node.max_width, node.shrink = w.word, w.full - w.word, w.full, 1
          if numeric[j] then node.text_align = "right" end
          line[#line + 1] = node
        end
        col[#col + 1] = line
      end
      local least = 0
      for j, w in pairs(widths) do least = least + w.word + (j > 1 and 16 or 0) end
      least = least + 2 * 12 + 2
      col.grow, col.width, col.min_width, col.margin = 1, 0, least, { 0, 0, 8, 0 }
      local node = { id = scroll_id(), direction = "row", overflow = "scroll", scrollbar = BAR, col }
      local clear, solid = style.alpha("Normal", "00", "bg"), style.alpha("Normal", "ff", "bg")
      if width and least > width and clear and solid then
        col.margin[2], node.grow, node.width = 24, 1, 0
        node = { direction = "row", node, { position = "absolute", top = 0, right = 0, bottom = 8, width = 24,
          gradient = { angle = 90, stops = { clear, solid } } } }
      end
      add({ node = node, gap = 6 })
    elseif k == "rule" then
      add({ spans = { { text = "———", hl = "Dim" } }, gap = 6 })
    elseif k == "blank" then
      gap = gap + 6
    end
    for _, f in ipairs(found or {}) do
      add({ node = picture(f.src, f.alt, redraw), gap = 6 })
      k = "images"
    end
    last = k
  end
  return out
end

local function corner(code, key, redraw)
  local widgets = require("bone.nodes.widgets")
  local copied = widgets.copied(key)
  local node = {
    position = "absolute", top = 4, right = 4, z = 1,
    direction = "row", align = "center", gap = 4, padding = { 0, 0, 0, code.lang and 8 or 0 },
    bg = "CodeBlock", radius = style.radius.sm,
    opacity = copied and 1 or 0.6, group_hover = { opacity = 1 }, hover = { opacity = 1 }, focus = { opacity = 1 },
    transition = style.motion.base,
  }
  if code.lang then
    node[#node + 1] = { text = code.lang, size = style.size.micro, font = "mono", hl = "Dim", wrap = false }
  end
  node[#node + 1] = widgets.copy_button(code.text, key, redraw,
    { label = "Copy the code", box = 24, size = 14, hl = "Dim", radius = style.radius.sm })
  return style.finish(node)
end

function M.nodes(text, group, opts)
  opts = opts or {}
  local out = {}
  for _, p in ipairs(paragraphs(text, group, opts.id, opts.width, opts.redraw, opts.images)) do
    if p.node then
      p.node.margin = { p.gap or 0, 0, 0, opts.indent or 0 }
      out[#out + 1] = style.finish(p.node)
    else
      local o = { size = opts.size or p.size, font = p.font, gap = p.gap, scroll = p.scroll,
        indent = (p.indent or 0) + (opts.indent or 0),
        line_height = p.prose and not opts.size and M.line_height or nil }
      local node = p.band and M.band(p.spans, o) or M.text(p.spans, o)
      if p.code and p.code.text:match("%S") then
        node.cursor = "text"
        node[#node + 1] = corner(p.code, p.scroll or ("code:" .. p.code.text), opts.redraw)
      end
      out[#out + 1] = node
    end
  end
  return out
end

function M.spans_of(n)
  return n.spans or (n[1] and n[1].spans)
end

return M
