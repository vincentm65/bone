local numbers = require("bone.elements.numbers")
local table_of = require("bone.elements.table")
local M = {}

M.kinds = {
  text = true, row = true, column = true, section = true, split = true, list = true,
  checklist = true, button = true, tabs = true, field = true, diff = true, code = true,
  markdown = true, image = true, badge = true, meter = true, table = true, chart = true,
  draw = true, spinner = true, divider = true, hints = true,
}

M.tones = {
  normal = "Normal", dim = "Dim", accent = "Accent", success = "Success",
  warning = "WarningMsg", error = "ErrorMsg",
}
function M.group(tone, fallback)
  return M.tones[tone] or fallback or "Normal"
end

function M.children(el)
  local out = {}
  for i = 1, table.maxn(el) do
    if el[i] ~= nil then out[#out + 1] = el[i] end
  end
  return out
end

function M.controlled(el)
  return el.kind == "list" and el.selected ~= nil and el.on_select ~= nil
end

function M.change(el, text)
  if type(el.value) ~= "number" then return el.on_change(text) end
  local n = tonumber((text:gsub("[,%s$%%]", "")))
  if n then el.on_change(n) end
end

bone.hl.set("ElementStrong", { link = "Normal", bold = true, default = true })
bone.hl.set("ElementDone", { link = "Dim", strikethrough = true, default = true })

local states = {}

function M.focus(tree, st, focused)
  local list, index, owned, tables, same, opened = {}, {}, {}, {}, {}, {}
  st.open = st.open or {}
  local F = { focused = focused, line = nil, hits = {}, scroll_id = st.key and ("elements:" .. st.key),
    redraw = st.redraw }
  F.field_id = st.field_id or F.scroll_id
  st.hits = F.hits
  function F.type_in(el)
    st.typing, st.cache = { label = el.label, text = tostring(el.value or "") }, nil
  end
  local function add(el, i, fn, tab)
    list[#list + 1] = { el = el, i = i, fn = fn, tab = tab }
    index[el] = index[el] or {}
    index[el][i or 0] = #list
  end
  st.editing = false
  local function walk(el)
    if type(el) ~= "table" then return end
    local k = el.kind
    if k == "field" and el.editing then st.editing = true end
    if k == "button" or k == "field" or k == "image" then
      if el.on_press then
        add(el, nil, el.on_press)
      elseif k == "field" and el.on_change then
        add(el, nil, function() F.type_in(el) end)
      end
    elseif k == "table" then
      local t = table_of(el, st, same)
      tables[el] = t
      for c in ipairs(#t.rows > 1 and t.columns or {}) do add(el, "column" .. c, function() t.order(c) end) end
      for _, r in ipairs(el.on_press and t.rows or {}) do
        add(el, r.i, function() el.on_press(r.i, el.rows[r.i]) end)
      end
    elseif k == "list" or k == "checklist" then
      local controlled, first = M.controlled(el), #list + 1
      for i, it in ipairs(el.items or {}) do
        local fn = it.on_press or (el.on_press and function() el.on_press(i, it) end)
        if it.more then
          local key = tostring(it.text) .. "\0" .. tostring(it.detail)
          local press = fn
          fn = function()
            st.open[key], st.cache = not st.open[key], nil
            if press then press() end
          end
          if st.open[key] then opened[it] = type(it.more) == "function" and it.more() or it.more end
        end
        if fn or controlled then add(el, i, fn) end
        if opened[it] then walk(opened[it]) end
      end
      if controlled and #list >= first then owned[#owned + 1] = { el = el, first = first, last = #list } end
    elseif k == "tabs" then
      for i in ipairs(el.names or {}) do
        if el.on_select then add(el, i, function() el.on_select(i) end, true) end
      end
    else
      for _, child in ipairs(M.children(el)) do walk(child) end
    end
  end
  walk(tree)
  st.targets = list
  for _, o in ipairs(owned) do
    local at = o.first + math.max(0, math.min(o.el.selected - 1, o.last - o.first))
    if st.cursor == nil or (st.cursor >= o.first and st.cursor <= o.last) then st.cursor = at end
  end
  local typing = focused and st.typing
  st.typing = nil
  for n, t in ipairs(typing and list or {}) do
    if t.el.kind == "field" and t.el.on_change and t.el.label == typing.label then
      st.typing, st.cursor = typing, n
    end
  end
  if #list == 0 then
    st.cursor = nil
  else
    st.cursor = math.max(1, math.min(st.cursor or 1, #list))
  end
  function F.hit(line, n, from, to)
    if not n then return end
    local h = F.hits[line] or {}
    h[#h + 1] = { from or 1, to or math.huge, n }
    F.hits[line] = h
    if n == st.cursor and not F.line then F.line = line end
  end
  function F.table(el) return tables[el] end
  function F.more(it) return opened[it] end
  function F.field(el)
    local typed = el.on_change and st.typing and st.typing.label == el.label and st.typing.text
    local value = el.on_change and type(el.value) == "number" and numbers.number(el.value) or el.value
    return typed or tostring(value or ""), typed and true or el.editing
  end
  function F.n(el, i)
    return index[el] and index[el][i or 0]
  end
  function F.at(el, i)
    return focused and st.cursor ~= nil and F.n(el, i) == st.cursor
  end
  function F.next_field(el)
    local after = list[F.n(el) + 1]
    return after and after.el.kind == "field" and after.el.on_change and after.el or nil
  end
  function F.id(n)
    return n and F.scroll_id and (F.scroll_id .. ":" .. n) or nil
  end
  function F.press(el, i)
    local n = F.n(el, i)
    if not n then return nil end
    local t = list[n]
    if t.i and M.controlled(t.el) and t.i ~= t.el.selected then
      return function()
        st.cursor = n
        t.el.on_select(t.i, (t.el.items or {})[t.i])
        if st.redraw then st.redraw() end
      end
    end
    if not t.fn then return nil end
    return function()
      st.cursor = n
      t.fn()
      if st.redraw then st.redraw() end
    end
  end
  return F
end

local function typed(st, text)
  st.typing.text, st.cache = text, nil
  M.change(st.targets[st.cursor].el, text)
end

function M.paste(ev)
  local st = ev.context ~= "popup" and states["panel:" .. tostring(bone.ui.panel.focused())]
  if not st or not st.typing then return end
  typed(st, st.typing.text .. ev.text:gsub("%s+", " "):gsub("%c", ""))
  if st.redraw then st.redraw() end
end

local function typing(st, key)
  local list, n = st.targets, st.cursor
  local text = bone.text.edit(st.typing.text, key)
  if text then
    typed(st, text)
  elseif key == "enter" or key == "esc" or key == "tab" then
    st.typing = nil
    local after = key == "tab" and list[n + 1]
    if after and after.el.kind == "field" and after.fn then
      st.cursor = n + 1
      after.fn()
    end
  else
    return false
  end
  st.cache = nil
  return true
end

function M.key(st, key)
  if st.typing then return typing(st, key) end
  local list, n = st.targets or {}, st.cursor
  if #list == 0 or not n or st.editing then return false end
  key = key == "j" and "down" or key == "k" and "up" or key
  local t = list[n]
  if key == "up" or key == "down" then
    local next = n + (key == "up" and -1 or 1)
    if next < 1 or next > #list then return false end
    st.cursor, st.moved = next, true
    local to = list[next]
    if to.i and M.controlled(to.el) and to.i ~= to.el.selected then
      to.el.on_select(to.i, (to.el.items or {})[to.i])
    end
    return true
  end
  if t.el.on_key and t.el.on_key(key, t.i, t.i and (t.el.items or {})[t.i] or nil) then return true end
  if (key == "left" or key == "right") and t.tab then
    local names = t.el.names or {}
    local i = math.max(1, math.min(#names, (t.el.current or t.i) + (key == "left" and -1 or 1)))
    if i ~= t.el.current then
      t.el.on_select(i)
      st.cursor = n - t.i + i
    end
    return true
  end
  if (key == "enter" or key == "space") and t.fn then
    t.fn()
    return true
  end
  return false
end

local function view_ctx(ctx, gui)
  local cell = gui and (ctx.cell or (bone.gui.window_info() or {}).cell) or nil
  local w, h = ctx.width or 0, ctx.height or 0
  return {
    focused = ctx.focused,
    columns = cell and math.floor(w / math.max(cell.w or 8, 1)) or w,
    rows = cell and math.floor(h / math.max(cell.h or 18, 1)) or h,
  }
end

local function build(st, ctx, gui)
  local ok, tree = pcall(st.view, view_ctx(ctx, gui))
  if not ok then
    return { kind = "text", text = tostring(tree), tone = "error" }
  end
  return tree
end

function M.hit(st, line, col)
  for _, h in ipairs(st and st.hits and st.hits[line] or {}) do
    if col >= h[1] and col <= h[2] and st.targets[h[3]] then
      local t = st.targets[h[3]]
      local press
      if t.i and M.controlled(t.el) and t.i ~= t.el.selected then
        press = function() t.el.on_select(t.i, (t.el.items or {})[t.i]) end
      else
        press = t.fn
      end
      st.cursor = h[3]
      if press then press() end
      if st.redraw then st.redraw() end
      return true
    end
  end
  return false
end

function M.mouse(ev)
  if ev.button ~= "left" or ev.action ~= "down" then return false end
  if ev.popup then
    local st = states["win:" .. tostring(ev.popup)]
    if not st or not ev.popup_row then return false end
    return M.hit(st, ev.popup_row - 1 + (st.top or 0), (ev.popup_col or 1) - 2)
  end
  if not ev.panel then return false end
  local st = states["panel:" .. ev.panel]
  local hits = st and st.hits and st.hits[ev.panel_line]
  local panel = hits and bone.ui.panel.get(ev.panel)
  local info = panel and panel:info()
  if not info then return false end
  local col = info.col and ev.x and ev.x - info.col + 1 or 1
  if M.hit(st, ev.panel_line, col) then
    info = panel:info()
    if info and not info.hidden and info.focusable ~= false then panel:focus() end
    return true
  end
  return false
end

function M.lines(tree, width, st, focused, spinner)
  local F = M.focus(tree, st, focused)
  F.spinner = spinner
  return require("bone.elements.lines").render(tree, width, F), F
end

function M.node(tree, ctx, st, focused)
  local F = M.focus(tree, st, focused)
  return require("bone.elements.nodes").render(tree, ctx, F)
end

local function gui()
  return bone.has_capability("gui.window_nodes")
end

local function scroller(st)
  local id = "elements:" .. tostring(st.key)
  return id, st.key and bone.gui.scroll_info(id)
end

local STEP = { up = -40, down = 40, wheelup = -60, wheeldown = 60 }

local function page(st, key)
  local id, info = scroller(st)
  if not info then return false end
  if key == "home" or key == "end" then
    bone.gui.scroll(id, key == "home" and "top" or "end")
    return true
  end
  local dy = STEP[key] or (info.viewport or 240) * 0.9 * (key == "pageup" and -1 or 1)
  bone.gui.scroll(id, math.max(0, (info.offset or 0) + dy))
  return true
end

local function reveal(st)
  local id, info = scroller(st)
  local r, c = bone.gui.rect(id .. ":" .. tostring(st.cursor)), bone.gui.rect(id)
  if not (info and r and c) then return end
  local offset, pad = info.offset or 0, 8
  if r.y < c.y then
    bone.gui.scroll(id, math.max(0, offset - (c.y - r.y) - pad))
  elseif r.y + r.h > c.y + c.h then
    bone.gui.scroll(id, offset + (r.y + r.h - c.y - c.h) + pad)
  end
end

local function scroll_window(st, key)
  local room, total = st.rows or 0, st.total or 0
  if total <= room then return false end
  local by = ({ up = -1, down = 1, wheelup = -3, wheeldown = 3, pageup = -room, pagedown = room })[key]
  if key == "home" then by = -total elseif key == "end" then by = total end
  if not by then return false end
  st.top = math.max(0, math.min(total - room, (st.top or 0) + by))
  return true
end

local PAGE = { pageup = true, pagedown = true, home = true, ["end"] = true, up = true, down = true }

local function hook_keys(spec, st, window)
  st.on_key = spec.on_key or st.on_key
  spec.on_key = function(key, ...)
    if M.key(st, key) then
      if st.moved and gui() then reveal(st) end
      return true
    end
    if st.on_key and st.on_key(key, ...) then return true end
    if gui() then
      if PAGE[key] then return page(st, key) end
    elseif window then
      return scroll_window(st, key)
    end
    return false
  end
end

function M.panel_spec(spec, st)
  st = st or {}
  st.view = spec.view
  spec.view = nil
  M.drawer_title(spec, st)
  spec.render = function(ctx)
    local tree, moved = build(st, ctx), st.moved
    st.moved = nil
    local c = st.cache
    if c and c.tree == tree and c.width == ctx.width and c.cursor == st.cursor and c.focused == ctx.focused
      and c.spinner == ctx.spinner and not moved then
      return c.lines
    end
    local lines, F = M.lines(tree, ctx.width or 0, st, ctx.focused, ctx.spinner)
    if st.drawer and type(st.title) == "string" then
      local hl = ctx.focused and "PanelTitleFocus" or "PanelTitle"
      local head = { {}, { { st.title, hl }, { fill = " ", hl = hl } } }
      for i, l in ipairs(lines) do head[i + 2] = l end
      local hits = {}
      for line, h in pairs(st.hits or {}) do hits[line + 2] = h end
      lines, st.hits, F.line = head, hits, F.line and F.line + 2
    end
    st.cache = { tree = tree, width = ctx.width, cursor = st.cursor, focused = ctx.focused, spinner = ctx.spinner, lines = lines }
    if moved and F.line and ctx.height and ctx.top then
      local id, top, line = ctx.id, ctx.top, F.line
      local delta = line <= top and line - top - 1 or line > top + ctx.height and line - top - ctx.height or 0
      if delta ~= 0 then
        bone.defer(0, function()
          local p = bone.ui.panel.get(id)
          if p then p:scroll(delta) end
        end)
      end
    end
    return lines
  end
  spec.lines = nil
  if gui() then
    spec.node = function(ctx)
      return M.node(build(st, ctx, true), ctx, st, ctx.focused)
    end
  end
  hook_keys(spec, st)
  return st
end

function M.drawer_title(spec, st)
  if gui() then return end
  st.drawer = (spec.dock or st.dock_side) == "bottom"
  st.dock_side = spec.dock or st.dock_side
  if st.drawer and spec.title ~= nil then
    st.title, spec.title = spec.title, false
    st.cache = nil
  end
end

function M.win_spec(spec, st)
  st = st or {}
  st.view = spec.view
  st.title = spec.title or st.title
  spec.view, spec.title = nil, nil
  local focused = spec.focus ~= false
  local width, height = spec.width, spec.height
  spec.lines = function(ctx)
    local w = math.min(width or 64, ctx.width or 64)
    local all, F = M.lines(build(st, ctx), math.max(w - 4, 1), st, focused)
    local most = math.max(1, (ctx.height or (#all + 2)) - 2)
    local rows = math.max(1, math.min(height and height - 2 or #all, most))
    st.rows, st.total = rows, #all
    if st.moved and F.line then
      local top = st.top or 0
      if F.line <= top then st.top = F.line - 1 elseif F.line > top + rows then st.top = F.line - rows end
    end
    st.moved = nil
    st.top = math.max(0, math.min(st.top or 0, #all - rows))
    local shown = {}
    for i = st.top + 1, math.min(#all, st.top + rows) do shown[#shown + 1] = all[i] end
    while height and #shown < rows do shown[#shown + 1] = {} end
    return bone.ui.box(shown, { title = st.title, width = w })
  end
  if gui() then
    spec.node = function(ctx)
      local node = M.node(build(st, ctx, true), ctx, st, focused)
      if st.title then
        local widgets = require("bone.nodes.widgets")
        node = { direction = "column", grow = 1, widgets.title(st.title), node }
      end
      if node and not height then node.fit = true end
      return node
    end
  end
  hook_keys(spec, st, true)
  return st
end

function M.keep(key, st)
  if st then st.key = key end
  states[key] = st
end
function M.state(key)
  return states[key]
end

return M
