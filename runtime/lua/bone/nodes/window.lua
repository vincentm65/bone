local M = {}

local nodes = require("bone.nodes")
local composer = require("bone.nodes.composer")
local statusbar = require("bone.nodes.statusbar")
local overlays = require("bone.nodes.overlays")
local style = require("bone.nodes.style")
local widgets = require("bone.nodes.widgets")
local tray = require("bone.desktop.tray")
local keylabel = require("bone.keylabel")

local function slot(name, ctx) return bone.gui.slots.nodes(name, ctx) end

bone.hl.set("WinSeparatorFocus", { link = "Accent", default = true })

M.max_width = 1280
M.chat_scrollbar_inset = 14

M.embedded = {}

M.attach_panel = nil

function M.embed(id)
  local owner = {}
  M.embedded[id] = owner
  bone.gui.invalidate()
  return function()
    if M.embedded[id] ~= owner then return end
    M.embedded[id] = nil
    bone.gui.invalidate()
  end
end

function M.panel(id, ctx)
  local panel = bone.ui.panel.get(id)
  local info = panel and panel:info()
  local draw = info and not info.hidden and bone.gui.panel_node(id)
  if not draw then return nil end
  ctx = ctx or {}
  local stable = 'panel:' .. id
  local rect = not ctx.auto and bone.gui.rect(stable)
  local width, height = rect and rect.w or ctx.width or 0, rect and rect.h or ctx.height or 0
  local ok, content = pcall(draw, {
    id = id, dock = info.dock, width = width, height = height,
    cell = ctx.cell, focused = bone.ui.panel.focused() == id,
  })
  if not ok then content = { text = tostring(content), hl = "ErrorMsg", selectable = true } end
  return {
    id = stable, grow = not ctx.auto and 1 or nil, height = not ctx.auto and 0 or nil,
    direction = "column", overflow = "hidden",
    on_press = info.focusable and function() bone.ui.panel.focus(id) end or nil,
    content and { grow = not ctx.auto and 1 or nil, direction = "column", content } or nil,
  }
end

local function heading(title)
  if type(title) ~= "string" or title == "" then return nil end
  return style.finish({
    text = title, hl = "Normal", bold = true, size = style.size.body, wrap = false,
    text_overflow = "ellipsis", padding = { 0, 4 }, margin = { 2, 0, 10, 0 }, shrink = 0,
  })
end

M.dock_inset = 0
M.dock_pad = { 12, 12 }

local function chrome(sideways, flush)
  return 2 * (sideways and M.dock_pad[2] or M.dock_pad[1]) + (flush and 2 or 1)
end

local EDGE = { left = { 0, 1, 0, 0 }, right = { 0, 0, 0, 1 }, top = { 0, 0, 1, 0 }, bottom = { 1, 0, 0, 0 } }

M.dock_px = {}

local function size_key(id)
  return "dock-size." .. tostring(id):gsub("[^%w_%-%.]", "_")
end
M.dock_min, M.chat_min = 160, 320

local function dragged_size(id)
  if M.dock_px[id] == nil then
    M.dock_px[id] = tonumber(bone.state.load(size_key(id))) or false
  end
  return M.dock_px[id] or nil
end

local function shown(info)
  return not info.hidden and not M.embedded[info.id] and bone.gui.panel_node(info.id)
end

local function dock_size(info, ctx, sideways, flush, free)
  local cell = ctx.cell or bone.gui.window_info().cell or { w = 8, h = 18 }
  local room = sideways and ctx.width or ctx.height
  local px = info.size ~= "auto" and dragged_size(info.id)
  local most = sideways and math.min(room, math.max(M.dock_min, free - M.chat_min)) or room
  if px then return math.max(0, math.min(most, px)) end
  local size = tonumber(info.size)
  if size and size < 1 then return math.max(0, math.min(most, room * size)) end
  local cells = size or tonumber(info.max) or (sideways and 30 or 10)
  return math.max(0, math.min(most, cells * (sideways and cell.w or cell.h) + chrome(sideways, flush)))
end

local function edge(side, info, room)
  local id, sideways = info.id, side == "left" or side == "right"
  local grab = 0
  local handle = { position = "absolute", z = 1, cursor = sideways and "col-resize" or "row-resize" }
  local thick = 6
  if side == "right" then handle.left, handle.top, handle.bottom, handle.width = 0, 0, 0, thick
  elseif side == "left" then handle.right, handle.top, handle.bottom, handle.width = 0, 0, 0, thick
  elseif side == "bottom" then handle.top, handle.left, handle.right, handle.height = 0, 0, 0, thick
  else handle.bottom, handle.left, handle.right, handle.height = 0, 0, 0, thick end
  handle.on_press = function(pos) grab = sideways and pos.x or pos.y end
  handle.on_drag = function(pos)
    local r = bone.gui.rect("dock:" .. id)
    if not r then return end
    local size
    if side == "right" then size = r.x + r.w - pos.x + grab
    elseif side == "left" then size = pos.x - r.x + (thick - grab)
    elseif side == "bottom" then size = r.y + r.h - pos.y + grab
    else size = pos.y - r.y + (thick - grab) end
    size = math.floor(math.max(M.dock_min, math.min(room - M.chat_min, size)))
    if size ~= M.dock_px[id] then
      M.dock_px[id] = size
      bone.gui.invalidate()
    end
  end
  handle.on_release = function()
    if M.dock_px[id] then bone.state.save(size_key(id), M.dock_px[id]) end
  end
  return handle
end

local function insets(side)
  local i = M.dock_inset
  if i == 0 then return { 0, 0, 0, 0 } end
  if side == "left" then return { i, 0, i, i } end
  if side == "right" then return { i, i, i, 0 } end
  if side == "top" then return { i, i, 0, i } end
  return { 0, i, i, i }
end

function M.docked(side, ctx, available, flush)
  local out, used = {}, 0
  ctx = ctx or {}
  local sideways = side == "left" or side == "right"
  local remaining = available or (sideways and ctx.width or ctx.height)
  local panels, waiting = bone.ui.panel.list(), 0
  for _, info in ipairs(panels) do
    if sideways and (info.dock == side or info.dock == "right") and shown(info) then waiting = waiting + 1 end
  end
  for _, info in ipairs(panels) do
    if info.dock == side and shown(info) then
      waiting = waiting - 1
      local size = math.min(remaining, dock_size(info, ctx, sideways, flush, remaining - waiting * M.dock_min))
      local auto = not sideways and info.size == "auto"
      local id = "dock:" .. info.id
      local took = auto and math.min(size, (bone.gui.rect(id) or {}).h or size) or size
      remaining, used = remaining - took, used + took
      local width, height = sideways and size or ctx.width, sideways and ctx.height or size
      local title = heading(info.title)
      local pad = flush and { 0, 0, 0, 0 } or insets(side)
      local bw = flush and 2 or (sideways and 1 or 0)
      local bh = flush and 2 or (sideways and 0 or 1)
      local inner_w = width - pad[2] - pad[4] - 2 * M.dock_pad[2] - bw
      local inner_h = height - pad[1] - pad[3] - 2 * M.dock_pad[1] - bh - (title and 32 or 0)
      out[#out + 1] = {
        id = id, width = sideways and size or nil,
        height = not sideways and not auto and size or nil, max_height = auto and size or nil,
        direction = "column", padding = pad,
      }
      local card
      if flush then
        card = widgets.card({ grow = not auto and 1 or nil, padding = M.dock_pad, overflow = "hidden" })
      else
        card = style.finish({
          grow = not auto and 1 or nil, direction = "column", padding = M.dock_pad, overflow = "hidden",
          bg = (bone.hl.get("Sidebar") or {}).bg and "Sidebar" or "Panel",
          border = EDGE[side],
          border_color = bone.ui.panel.focused() == info.id and "WinSeparatorFocus" or "WinSeparator",
        })
      end
      card[#card + 1] = title
      card[#card + 1] = M.panel(info.id, {
        width = math.max(0, inner_w), height = math.max(0, inner_h), cell = ctx.cell, auto = auto,
      })
      out[#out][1] = card
      if not auto and not flush then
        out[#out][2] = edge(side, info, sideways and ctx.width or ctx.height)
      end
    end
  end
  return out, used
end

local function is_new(s)
  if bone.api.session() or not s then return false end
  return (s.items or 0) == 0 and not s.loading and not s.running
end

local user = (os.getenv("USER") or os.getenv("USERNAME") or ""):gsub("^%l", string.upper)

M.greetings = {
  user ~= "" and "Welcome, " .. user or "Welcome",
  "What’s next?",
  "Where should we start?",
  "What’s on your mind?",
  "Ready when you are",
  "What are we working on?",
  "What can I help with?",
  "Pick up where you left off?",
  "Got something to fix?",
  "Let’s build something",
  "What needs doing?",
  "Where to next?",
  "Got an idea?",
  "What should we tackle first?",
  "Let’s get to it",
}

local greeting, greeted = 0, false

local function lines_block(lines)
  local block, group = { direction = "column", align = "center", gap = 12 }, {}
  for i = 1, #lines + 1 do
    if lines[i] and #lines[i] > 0 then
      group[#group + 1] = lines[i]
    elseif #group > 0 then
      local node = nodes.lines_node(group)
      node.line_height, node.selectable = 20, nil
      block[#block + 1], group = node, {}
    end
  end
  return block
end

local function plugin_blocks(width, height, cell)
  local names, out = {}, {}
  for name in pairs(bone.ui.new_chat) do names[#names + 1] = name end
  table.sort(names)
  local columns = math.floor(width / (cell and cell.w or 8))
  for _, name in ipairs(names) do
    local ok, r = pcall(bone.ui.new_chat[name], { width = columns, width_px = width })
    if ok and type(r) == "table" and (r.node or #r > 0) then
      local tall = r.node and (r.height or 0) or #r * 20
      if tall <= height then out[#out + 1], height = r.node or lines_block(r), height - tall end
    end
  end
  return out
end

local function welcome(width, input, height, cell)
  local unset = bone.settings.get("setup.skipped")
  local compact = width < 240
  local muted = (bone.hl.get("Muted") or {}).fg and "Muted" or "Dim"
  local icons = require("bone.nodes.icons")
  local chips = { direction = "row", flex_wrap = true, justify = "center", gap = 8, row_gap = 8 }
  local list = unset and {
    { label = "Connect a model", icon = "plus", cmd = "setup" },
    { label = "Check the setup", icon = "gear", cmd = "health" },
  } or {}
  for _, it in ipairs(list) do
    chips[#chips + 1] = widgets.press(style.finish({
      direction = "row", align = "center", gap = 8, height = 32, padding = { 0, 12 }, radius = 16,
      border = 1, border_color = "PromptBorder",
      icons.node(it.icon, { size = 14, hl = "Dim" }),
      { text = it.label, size = style.size.body, hl = muted, wrap = false },
    }), function() bone.cmd(it.cmd) end)
  end
  local hints = widgets.hints(keylabel.binding("sessions") .. " earlier chats · / commands", { 0, 0 })
  hints.justify = "center"
  local top_pad = compact and 16 or math.max(24, math.min(180, math.floor((height or 600) * 0.22)))
  local out = {
    grow = 1, direction = "column", align = "center", gap = compact and 12 or 22,
    padding = { top_pad, 0, compact and 8 or 24, 0 },
    { text = unset and "Connect a model to start" or M.greetings[greeting] or M.greetings[1], hl = "Normal",
      size = compact and style.size.lead or style.size.display, medium = true, text_align = "center",
      letter_spacing = compact and 0 or -0.4 },
  }
  if not compact then nodes.append(out, plugin_blocks(width, (height or 600) - top_pad - 300, cell)) end
  out[#out + 1] = { width = width, direction = "column", input }
  if not compact then
    if unset then out[#out + 1] = chips end
    out[#out + 1] = hints
  end
  return out
end

local function jump(gutter)
  local i = bone.gui.scroll_info("chat")
  if not i or i.offset >= i.max - 4 then return nil end
  return {
    position = "absolute", bottom = 4, right = math.max(0, gutter - M.chat_scrollbar_inset), z = 2,
    widgets.icon_button("arrow_down", "Jump to latest", function() bone.gui.scroll("chat", "end") end,
      { box = 28, size = 15, hl = "Normal", radius = 14, bg = "Panel", border = 1, border_color = "PromptBorder" }),
  }
end

local function see_through()
  local a = bone.gui.window_info().opacity or 1
  return a < 1 and a or nil
end

M.chat_fade = 32

M.chat_fade_top = 20

local function chat_fade(gutter, top)
  local clear, solid = style.alpha("Normal", "00", "bg"), style.alpha("Normal", "ff", "bg")
  if not clear or not solid then return nil end
  return {
    position = "absolute", left = gutter, right = gutter, z = 1, [top and "top" or "bottom"] = 0,
    height = top and M.chat_fade_top or M.chat_fade, gradient = top and { solid, clear } or { clear, solid },
  }
end

M.header_height = 22
M.header_top = 4

local function title_of(session)
  local t = session and session.title
  if type(t) ~= "string" or not t:match("%S") or t:match("^%[.*%]$") then return nil end
  return t
end

local function path_tail(path, max)
  if #path <= max then return path end
  local cut = path:sub(-(max - 1)):gsub("^[\128-\191]+", "")
  return "…" .. (cut:match("[/\\].*$") or cut)
end

local RENAME = "header-rename"

local function end_rename(r, text)
  M.renaming = nil
  if text ~= r.title then
    bone.defer(0, function() require("bone.chats").rename(r.id, text) end)
  end
  bone.gui.invalidate()
end

local function rename_input(r)
  return style.finish({
    id = RENAME, width = 360, shrink = 1, size = style.size.small, hl = "Normal", bg = "Normal",
    radius = style.radius.sm, padding = { 0, 7 }, border = 1, border_color = "PromptBorder",
    on_key = function(k)
      if k ~= "esc" then return false end
      M.renaming = nil
      bone.gui.focus(nil)
      bone.gui.invalidate()
      return true
    end,
    text_input = {
      value = r.title, select = true,
      on_submit = function(text)
        end_rename(r, text)
        bone.gui.focus(nil)
      end,
    },
  })
end

function M.header(session, width)
  M.menu_nodes = nil
  if M.renaming then
    if bone.gui.focused() == RENAME then
      M.renaming.focused = true
    elseif M.renaming.focused then
      end_rename(M.renaming, bone.gui.input_text(RENAME))
    end
  end
  local icons = require("bone.nodes.icons")
  local sidebar = require("bone.desktop.sidebar")
  local title = title_of(session)
  local muted = (bone.hl.get("Muted") or {}).fg and "Muted" or "Dim"
  local folder = (session and session.cwd) or bone.api.cwd()
  local path = folder and folder ~= "" and bone.util.short_dir(folder) or nil
  if path == "~" then path = "~/" end
  local titlebar = require("bone.nodes.titlebar")
  local top = titlebar.merged and 0 or M.header_top
  local bar = {
    height = M.header_height + top, shrink = 0, direction = "row", align = "center",
    padding = { top, 4, 0, sidebar.is_open() and 0 or 4 },
  }
  if titlebar.merged then titlebar.frame(bar, sidebar.is_docked()) end
  local line = style.alpha("PromptBorder", "ff", "fg", "PromptBorder")
  local function rule(node)
    node.height = bar.height - top
    node.canvas = { draw = function(ctx)
      local y = math.floor(ctx.height / 2) + 0.5
      return { bone.gui.draw.line({ x1 = 0, y1 = y, x2 = ctx.width, y2 = y, color = line, width = 1 }) }
    end }
    return node
  end
  local box = M.header_height - 4
  if not sidebar.is_open() then
    local other = require("bone.chats").elsewhere()
    local state = (other.waiting > 0 and "waiting") or (other.unread > 0 and "unread") or nil
    local tip = "Chats (" .. keylabel.for_action("sessions") .. ")"
    if state then
      local parts = {}
      if other.waiting > 0 then parts[#parts + 1] = other.waiting .. (other.waiting == 1 and " waits" or " wait") .. " for you" end
      if other.unread > 0 then parts[#parts + 1] = other.unread .. " new" end
      tip = tip .. " · " .. table.concat(parts, ", ")
    end
    bar[#bar + 1] = {
      shrink = 0, margin = { 0, 4, 0, 0 },
      widgets.icon_button("sidebar", tip, function() sidebar.open() end,
        { box = box, size = 14, hl = muted, id = "header-sidebar" }),
      state and { position = "absolute", right = 0, top = 0, width = 6, height = 6, id = "header-attention",
        widgets.status_dot(state, { size = 6, tooltip = false }) } or nil,
    }
  end
  local drag = titlebar.merged and "drag" or nil
  local renaming = M.renaming and session and M.renaming.id == session.session_id
  bar[#bar + 1] = rule({ width = 12, shrink = 0 })
  bar[#bar + 1] = renaming and rename_input(M.renaming) or { text = title or "New chat", size = style.size.small, medium = true, hl = "Accent",
    wrap = false, text_overflow = "ellipsis", shrink = 1, padding = { 0, 8 }, window_control = drag }
  bar[#bar + 1] = rule({ grow = 1, window_control = drag })
  if path and (width or math.huge) >= 420 then
    bar[#bar + 1] = widgets.press({
      direction = "row", align = "center", height = box, padding = { 0, 6 }, margin = { 0, 2 }, shrink = 0,
      max_width = 220, radius = style.radius.sm, id = "header-folder",
      tooltip = folder .. (session and session.cwd and " · click to move this chat to another folder (/cd)"
        or " · click to choose where new chats start (/cd)"),
      { text = path_tail(path, 30), size = style.size.small, hl = muted, wrap = false, text_overflow = "ellipsis", shrink = 1 },
    }, function() bone.cmd("/cd") end)
    bar[#bar + 1] = rule({ width = 12, shrink = 0 })
  end
  if title then
    bar[#bar + 1] = widgets.icon_button("more", "Chat actions", function()
      M.chat_menu = not M.chat_menu
      if M.chat_menu then bone.gui.focus(nil) end
      bone.gui.invalidate()
    end, { box = box, size = 14, hl = muted, id = "header-more", margin = { 0, 0, 0, 4 } })
  end
  if M.chat_menu and title then
    local function item(icon, label, run, danger)
      return widgets.press(style.finish({
        direction = "row", align = "center", gap = 10, height = 32, padding = { 0, 10 }, radius = style.radius.md,
        icons.node(icon, { size = 15, hl = danger and "ErrorMsg" or "Dim" }),
        { text = label, size = style.size.body, hl = danger and "ErrorMsg" or "Normal", wrap = false },
      }), function() M.chat_menu = false run() bone.gui.invalidate() end)
    end
    local menu = widgets.surface({
      id = "chat-menu", transition = style.appear(-6),
      position = "absolute", right = bar.padding[2],
      top = bar.height + (bone.gui.window_info().titlebar and not titlebar.merged and titlebar.height or 0),
      z = 30, width = 200, padding = 4,
      shadow = style.shadow.menu,
      item("edit", "Rename", function()
        M.renaming = { id = session.session_id, title = title }
        bone.gui.set_input_text(RENAME, title)
        bone.gui.focus(RENAME)
      end),
      item("compress", "Compact", function() bone.cmd("compact") end),
      item("archive", "Archive", function() bone.cmd("archive") end, true),
    })
    M.menu_nodes = {
      { position = "absolute", left = 0, top = 0, right = 0, bottom = 0, z = 29,
        on_click = function() M.chat_menu = false bone.gui.invalidate() end,
        on_scroll = function() end },
      menu,
    }
  end
  return style.finish(bar)
end

function M.column(ctx, opts)
  opts = opts or {}
  local n = opts.chat
  local session = bone.chat.session(n ~= nil and { session = tostring(n) } or nil)
  local here = n == nil or (session and session.current)
  local width = opts.width or ctx.width
  local gutter = opts.gutter
    or math.max(math.min(24, width / 10), (width - M.max_width) / 2)
  local content_width = math.max(0, width - 2 * gutter)
  local scrollbar_inset = content_width >= 240 and M.chat_scrollbar_inset or 0
  local usable_width = content_width - scrollbar_inset
  local chat = { grow = 1, direction = "column", padding = { 0, gutter, 0, gutter } }
  local new = is_new(session)
  if here then
    if new and not greeted then greeting = greeting % #M.greetings + 1 end
    greeted = new
  end
  local top = here and slot("chat.top", ctx) or nil
  if not new then nodes.append(chat, top) end
  if not new and session and session.loading and (session.items or 0) == 0 then
    chat[#chat + 1] = widgets.note("Loading this chat…", { 4, 2 })
  end
  chat[#chat + 1] = nodes.chat({
    chat = not here and n or nil,
    width_px = usable_width, cell = ctx.cell, padding = { 14, 14, M.chat_fade, 0 },
  })
  if here then
    chat[#chat + 1] = chat_fade(gutter)
    chat[#chat + 1] = chat_fade(gutter, true)
    chat[#chat + 1] = jump(gutter)
  end
  local below = {
    direction = "column", padding = { 0, gutter + scrollbar_inset, 18, gutter }, gap = 4,
  }
  if here then
    local docks = M.docked("bottom", { width = usable_width, height = ctx.height, cell = ctx.cell },
      ctx.height and ctx.height / 2, true)
    for _, d in ipairs(docks) do d.margin = { 0, 0, 4, 0 } end
    nodes.append(below, docks)
  end
  local input = composer.node({ session = session, width = usable_width,
    chat = not here and n or nil, on_focus = opts.on_focus })
  if new then
    chat.grow, chat.height, chat.overflow = 0, 0, "hidden"
  else
    below[#below + 1] = input
  end
  below[#below + 1] = here and tray.node() or nil
  below[#below + 1] = statusbar.node(session, ctx.cell)
  local middle = nil
  if new then
    middle = { grow = 1, direction = "column", padding = { 0, gutter + scrollbar_inset, 0, gutter } }
    nodes.append(middle, top)
    middle[#middle + 1] = welcome(usable_width, input, ctx.height, ctx.cell)
  end
  local header = opts.header
  if header == nil then header = opts.on_focus == nil end
  return { id = here and "chat-column" or nil, grow = 1, direction = "column",
    header and M.header(session, width) or nil, chat, middle, below }
end

bone.on("mouse", function(ev)
  if ev.action ~= "down" or ev.button ~= "left" or not ev.px then return end
  if not bone.ui.panel.focused() and not bone.gui.focused() then return end
  local function inside(r)
    return r and ev.px >= r.x and ev.px < r.x + r.w and ev.py >= r.y and ev.py < r.y + r.h
  end
  for _, info in ipairs(bone.ui.panel.list() or {}) do
    if inside(bone.gui.rect("dock:" .. info.id)) or inside(bone.gui.rect("panel:" .. info.id)) then return end
  end
  if M.renaming and inside(bone.gui.rect(RENAME)) then return end
  if inside(bone.gui.rect("chat-column")) then
    if bone.ui.panel.focused() then bone.ui.panel.focus(nil) end
    bone.gui.focus(nil)
  end
end)

function M.area(ctx)
  return M.column(ctx, { width = ctx.width })
end

local default_area = M.area

local function header_on_top()
  if M.area ~= default_area then return false end
  for _, info in ipairs(bone.ui.panel.list()) do
    local side = info.dock == "left" or info.dock == "right" or info.dock == "top"
    if side and shown(info) then return false end
  end
  return #bone.gui.slots.list("window.left") + #bone.gui.slots.list("window.right") == 0
end

function M.view(ctx)
  local titlebar = require("bone.nodes.titlebar")
  local kind = bone.gui.window_info().titlebar
  titlebar.merged = kind ~= nil and header_on_top()
  local area = ctx
  if kind and not titlebar.merged then
    area = {}
    for k, v in pairs(ctx) do area[k] = v end
    area.height = math.max(0, (ctx.height or 0) - titlebar.height)
  end
  local root = M.body(area)
  if area ~= ctx then
    root.padding = { titlebar.height, 0, 0, 0 }
    root[#root + 1] = titlebar.frame({
      position = "absolute", top = 0, left = 0, right = 0, z = 9, direction = "row", padding = { 0, 0, 0, 0 },
      bg = see_through() and (bone.hl.get("Normal") or {}).bg or "Normal",
      { grow = 1, height = titlebar.height, window_control = "drag" },
    })
  end
  root[#root + 1] = titlebar.node()
  return root
end

function M.body(ctx)
  local sidebar = require("bone.desktop.sidebar")
  local alpha = see_through()
  local chat_bg = alpha and (bone.hl.get("Normal") or {}).bg or "Normal"
  local main = style.finish({
    grow = 1, width = 0, direction = "row", bg = chat_bg, overflow = "hidden",
  })
  local width, height = ctx.width, ctx.height
  local left, used = M.docked("left", ctx, width)
  width = width - used
  local right
  right, used = M.docked("right", ctx, width)
  width = width - used
  local side, room, backdrop = sidebar.node({ width = width, height = height, cell = ctx.cell })
  room = (side and not backdrop) and room or 0
  local dock_ctx = { width = width, height = height, cell = ctx.cell }
  local top
  top, used = M.docked("top", dock_ctx, height)
  height = height - used
  for _, docks in ipairs({ left, right, top }) do
    for _, d in ipairs(docks) do d.bg = chat_bg end
  end
  local area = { width = math.max(0, width - room), height = height, cell = ctx.cell }
  local ok, node = pcall(M.area, area)
  if not ok then
    if M.area_error ~= node then bone.notify("window area: " .. tostring(node), "error") end
    M.area_error = node
    node = M.column(area, { width = area.width })
  end
  main[#main + 1] = not backdrop and side or nil
  main[#main + 1] = { grow = 1, width = 0, direction = "column", node }
  local root = { direction = "row", bg = not alpha and "Normal" or nil, hl = "Normal" }
  nodes.append(root, left)
  nodes.append(root, slot("window.left", ctx))
  local center = { grow = 1, width = 0, direction = "column" }
  nodes.append(center, top)
  local middle = { grow = 1, height = 0, direction = "row", main }
  center[#center + 1] = middle
  root[#root + 1] = center
  nodes.append(root, slot("window.right", ctx))
  nodes.append(root, right)
  root[#root + 1] = backdrop
  root[#root + 1] = backdrop and side or nil
  nodes.append(root, M.menu_nodes)
  nodes.append(root, overlays.nodes(ctx))
  nodes.append(root, slot("window.overlay", ctx))
  nodes.append(root, require("bone.nodes.popups").nodes())
  return root
end

function M.setup(opts)
  M.bare = opts and opts.bare or false
  require("bone.nodes.style").plain = M.bare
  tray.setup()
  local dismissed = bone.ui.actions.dismiss
  bone.ui.actions.dismiss = function()
    if M.chat_menu then
      M.chat_menu = false
      bone.gui.invalidate()
      return true
    end
    return dismissed and dismissed() or false
  end
  statusbar.setup()
  overlays.setup()
  package.loaded["bone.config"] = require("bone.desktop.settings")
  local windows, pick = bone.ui.windows, require("bone.desktop.pick")
  windows.setup = require("bone.desktop.setup").view
  windows.update = require("bone.desktop.update").view
  windows.catalog = require("bone.desktop.catalog").view
  windows.select, windows.pager = pick.select, pick.pager
  bone.ui.sessions = require("bone.desktop.sidebar").open
  bone.ui.health = require("bone.desktop.help").health
  function bone.ui.help(topic)
    local help = require("bone.desktop.help")
    if topic and topic:match("%S") then return help.topic(topic) end
    return help.open()
  end
  bone.cmd.create("attach", function(c)
    local path = c.args:gsub("^%s+", ""):gsub("%s+$", "")
    if path == "" then return require("bone.desktop.attach").pick() end
    bone.prompt.attach(path)
  end, { desc = "add files (a dialog), or attach an image by path" })
  bone.on("submit", function() bone.gui.scroll("chat", "end") end)
  require("bone.chats").watch(function(kind)
    if kind == "attention" then bone.gui.invalidate() end
  end)
  bone.on("drop", function(ev) require("bone.desktop.attach").add(ev.paths or {}) end)
  bone.on("turn/finished", function(ev)
    local s = bone.chat.session()
    if bone.gui.window_info().focused or not s or ev.session_id ~= s.session_id then return end
    local status = type(ev.outcome) == "table" and ev.outcome.status
    if status == "cancelled" then return end
    local title = status == "failed" and "bone: the turn failed" or "bone finished"
    bone.gui.notify(title, status == "failed" and ev.outcome.message or (s.title or ""))
  end)
  bone.on("ask/requested", function(ev)
    if bone.gui.window_info().focused then return end
    local chat = ev.session_id and require("bone.agents").top(ev.session_id)
    local title
    for _, s in ipairs(bone.chat.sessions()) do
      if chat and s.session_id == chat then title = s.title end
    end
    bone.gui.notify("bone is waiting for you", title or "")
  end)
  bone.gui.view(M.view)
end

return M
