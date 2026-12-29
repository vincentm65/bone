local M = {}

local chats = require("bone.chats")
local keylabel = require("bone.keylabel")
local nodes = require("bone.nodes")
local style = require("bone.nodes.style")
local widgets = require("bone.nodes.widgets")

local ID = "sessions"
local SEARCH = "sidebar-search"
local CARD = "sessions-card"
M.width = tonumber(bone.state.load("sidebar-width")) or 248
M.min_width, M.max_width = 200, 520
M.chat_min = 480
M.inset = style.space.lg

local ROW = { header = 42, card = 38, none = 40 }

local open = false
local overlaid = false
local last_win_w = nil
local auto_closed = false
local last_docked = nil
local catalog_id = nil
local suppress_catalog_keep = false
local last_archived = nil
local last_right = nil
local st = {
  page = "chats", query = "", sel = 1, all = {}, stats = {}, loading = false,
  rows = {}, items = {}, version = 0,
  minute = 0,
  window = 0,
  project = nil,
  menu = false,
  context = nil,
  renaming = nil,
}

local function redraw()
  bone.gui.invalidate()
end

local function group(name, fallback)
  local g = bone.hl.get(name)
  return (g and g.fg) and name or fallback
end

local folder = chats.folder

local function under()
  return overlaid and "InputBackground" or ((bone.hl.get("Sidebar") or {}).bg and "Sidebar" or "Panel")
end

local function sid(item)
  return item and (item.session and item.session.session_id or item.session_id)
end

local function key_of(item)
  if not item then return nil end
  if item.kind == "header" then return "header:" .. item.section end
  return item.key or sid(item)
end

local function compute_rows(fresh)
  chats.note_running()
  local key = not fresh and key_of(st.items[st.sel])
  if fresh then st.picked = false end
  if key and key:match("^header:") and not st.picked then key = nil end
  local rows, items = {}, {}
  if st.page == "running" then
    local jobs = chats.jobs()
    if #jobs == 0 then
      rows[1] = { kind = "none", text = "Nothing running in the background" }
    end
    for i, j in ipairs(jobs) do
      items[i] = j
      rows[#rows + 1] = {
        kind = "card", item = i, title = j.title, meta = j.detail ~= "" and j.detail or "running",
        status = { state = "running", hl = "SessionWorking", text = bone.util.duration(os.time() - j.started) },
      }
    end
  else
    local current = (bone.chat.session() or {}).session_id
    local list = chats.list(st.all, st.query, st.stats, function(s)
      local empty = not s.title and st.query == "" and s.session_id ~= current
        and not chats.pinned[s.session_id] and not chats.busy(s.session_id)
      return not empty and (not st.project or s.cwd == st.project)
    end)
    if #list == 0 then
      rows[1] = { kind = "none", text = st.loading and "Loading…"
        or ((st.query == "" and not st.project) and "No chats yet" or "No matching chats") }
    end
    for i, r in ipairs(list) do
      items[i] = r
      if r.kind == "header" then
        rows[#rows + 1] = { kind = "header", item = i, section = r.section, count = r.count, folded = r.folded }
      else
        local id = r.session.session_id
        local meta, stats = {}, st.stats[id]
        if stats and stats.model and stats.model ~= "" then meta[#meta + 1] = "Model " .. stats.model end
        if stats and (stats.tokens or 0) > 0 then meta[#meta + 1] = chats.count(stats.tokens) .. " tokens" end
        if stats and (stats.turns or 0) > 0 and st.project then
          meta[#meta + 1] = stats.turns .. (stats.turns == 1 and " turn" or " turns")
        end
        rows[#rows + 1] = {
          kind = "card", item = i, id = id, pinned = chats.pinned[id], section = r.section,
          title = (r.session.title and r.session.title ~= "" and r.session.title) or "Untitled",
          meta = table.concat(meta, " · "), folder = folder(r.session.cwd),
          at = r.at, status = chats.status(id, r.at),
        }
      end
    end
  end
  st.rows, st.items = rows, items
  st.sel = #items == 0 and 0 or math.max(1, math.min(st.sel, #items))
  local found = false
  for i, item in ipairs(items) do
    if key and key_of(item) == key then st.sel, found = i, true break end
  end
  if not found and st.page == "chats" then
    local current, first = not fresh and (bone.chat.session() or {}).session_id, nil
    for i, item in ipairs(items) do
      if item.kind == "chat" then
        first = first or i
        if sid(item) == current then first = i break end
      end
    end
    st.sel = first or st.sel
  end
  local shape = { st.query }
  for i, r in ipairs(rows) do shape[#shape + 1] = r.kind .. ":" .. tostring(r.id or r.section or r.title or r.text) end
  shape = table.concat(shape, "\n")
  if shape ~= st.shape then st.shape, st.version = shape, st.version + 1 end
  st.minute = math.floor(os.time() / 60)
  st.window = chats.recent_window()
end

local function compute(fresh)
  local agents, live, tops = require("bone.agents"), chats.live, {}
  for _, a in ipairs(agents.list()) do
    if live[a.id] then
      local top = agents.top(a.id)
      if top ~= a.id then tops[top] = true end
    end
  end
  local slow = chats.busy
  chats.busy = function(id) return (live[id] or tops[id]) and true or false end
  local ok, err = pcall(compute_rows, fresh)
  chats.busy = slow
  if not ok then error(err, 0) end
end

local function projects()
  local seen, out = {}, {}
  local g = chats.grouped(st.all, "", st.stats)
  for _, s in ipairs(g.items) do
    local cwd = s.cwd or ""
    if not seen[cwd] then
      seen[cwd] = { cwd = cwd, name = folder(cwd), count = 0, at = g.activities[s.session_id] or 0 }
      out[#out + 1] = seen[cwd]
    end
    seen[cwd].count = seen[cwd].count + 1
  end
  table.sort(out, function(a, b) return a.at > b.at end)
  return out
end

local function has_keys()
  local f = bone.gui.focused()
  return f == ID or f == SEARCH
end

local function take_keys()
  bone.gui.focus(st.page == "chats" and SEARCH or ID)
end

local by_id = {}
local LIST_AGAIN = 300
local asking, again = { list = false, stats = false }, false
local list_at, stats_since = 0, nil

local function index()
  by_id = {}
  for i, s in ipairs(st.all) do by_id[s.session_id] = i end
end

local function fetch_stats(done)
  if not stats_since then
    return chats.fetch_stats(function(stats)
      if not stats then return done(false) end
      local top = 0
      for _, s in pairs(stats) do
        if (tonumber(s.at) or 0) > top then top = tonumber(s.at) end
      end
      st.stats, stats_since = stats, math.max(0, top - 5)
      done(true)
    end)
  end
  local since = stats_since
  bone.request("store/query", { sql = string.format([[
    SELECT s.id, s.updated_at,
           (SELECT coalesce(sum(input_tokens + output_tokens), 0) FROM usage
            WHERE session_id = s.id OR session_id IN (SELECT id FROM sessions WHERE root = s.id)),
           (SELECT count(*) FROM messages WHERE session_id = s.id AND role = 'user'),
           (SELECT model FROM usage WHERE session_id = s.id ORDER BY at DESC, rowid DESC LIMIT 1)
    FROM sessions s WHERE s.root IS NULL AND s.updated_at >= %d
  ]], since) }, function(res, err)
    if err or not res then return done(false) end
    local top = since
    for _, r in ipairs(res.rows or {}) do
      local id, at = r[1], tonumber(r[2]) or 0
      local old = st.stats[id]
      st.stats[id] = { at = math.max(old and old.at or 0, at), tokens = r[3], turns = r[4], model = r[5] }
      if at > top then top = at end
    end
    stats_since = math.max(since, top - 5)
    done(true)
  end)
end

local queued = false
local function soon(ms)
  if queued or not open then return end
  queued = true
  bone.defer(ms or 16, function()
    queued = false
    if open then compute() redraw() end
  end)
end

local function refresh(all)
  if not open then return end
  if (all == true or list_at == 0 or os.time() - list_at >= LIST_AGAIN) and not asking.list then
    asking.list = true
    chats.fetch_list(function(list)
      asking.list = false
      if list then st.all, list_at = list, os.time() index() end
      st.loading = false
      soon(0)
    end)
  elseif list_at > 0 then
    st.loading = false
  end
  if asking.stats then again = true return end
  asking.stats = true
  fetch_stats(function(ok)
    asking.stats = false
    if ok then soon(0) end
    if again then again = false refresh() end
  end)
end

local later = false
local function refresh_soon()
  if later or not open then return end
  later = true
  bone.defer(3000, function() later = false refresh() end)
end

local function upsert(info)
  if type(info) ~= "table" or not info.session_id or info.cwd == nil then return false end
  if info.owner then require("bone.agents").add(info) return false end
  local i = by_id[info.session_id]
  if i then
    st.all[i] = info
  else
    st.all[#st.all + 1] = info
    by_id[info.session_id] = #st.all
  end
  return true
end

local function remove(id)
  local i = id and by_id[id]
  if not i then return end
  table.remove(st.all, i)
  index()
end

local function touch(id)
  if not (id and by_id[id]) then return end
  local s = st.stats[id]
  if s then s.at = math.max(s.at or 0, os.time()) else st.stats[id] = { at = os.time() } end
end

local function close_catalog()
  local id = catalog_id
  catalog_id = nil
  suppress_catalog_keep = true
  if id then bone.ui.close(id) end
  local ok, dcat = pcall(require, "bone.desktop.catalog")
  if ok and dcat and dcat.close then dcat.close() end
  suppress_catalog_keep = false
end

local function archive_chat(id, title)
  if not id then return end
  last_archived = { id = id, title = title }
  chats.archive(id)
  take_keys()
  local label = (title and title ~= "") and ('"' .. title .. '"') or "chat"
  bone.notify(("Archived %s · %s in the sidebar undoes it"):format(label, keylabel.for_action("undo")))
end

local function choose(i, keep_keys)
  close_catalog()
  st.context = nil
  local r = st.items[i]
  if not r then return end
  st.sel, st.picked = i, true
  if r.kind == "header" then
    if st.query == "" then chats.toggle_folded(r.section) end
    return
  end
  local id = sid(r)
  if not id then return end
  chats.seen(id)
  bone.api.open_session(id)
  if keep_keys and not overlaid then take_keys() else bone.gui.focus(nil) end
  if overlaid then open = false end
  compute()
  redraw()
end

local function start_rename(id, title)
  st.renaming, st.rename_focused = id, false
  bone.gui.set_input_text("sidebar-rename", title or "")
  bone.gui.focus("sidebar-rename")
  redraw()
end

local function toggle_pin(id)
  chats.toggle_pin(id)
end

local function rename(id, title, away)
  st.renaming = nil
  chats.rename(id, title, refresh)
  if not away then take_keys() end
  redraw()
end

local function reveal()
  local top, h = 0, 0
  for _, r in ipairs(st.rows) do
    if r.item == st.sel then
      h = ROW[r.kind]
      break
    end
    top = top + ROW[r.kind]
  end
  local info = bone.gui.scroll_info("sessions-list")
  if not info or h == 0 then return end
  if top < info.offset then
    bone.gui.scroll("sessions-list", top - ROW.header)
  elseif top + h > info.offset + info.viewport then
    bone.gui.scroll("sessions-list", top + h - info.viewport + 8)
  end
end

local function select(i)
  st.sel, st.picked = math.max(1, math.min(#st.items, i)), true
  reveal()
  local r = st.items[st.sel]
  if st.page == "chats" and r and r.kind == "chat" then
    chats.seen(sid(r))
    bone.api.open_session(sid(r))
  end
  take_keys()
  redraw()
end

local function switch_page()
  close_catalog()
  st.page = st.page == "chats" and "running" or "chats"
  st.sel, st.menu, st.context = 1, false, nil
  compute(true)
  bone.gui.scroll("sessions-list", "top")
  take_keys()
  redraw()
end

local function set_project(cwd)
  close_catalog()
  st.project, st.menu, st.context, st.sel = cwd, false, nil, 1
  compute(true)
  bone.gui.scroll("sessions-list", "top")
  take_keys()
  redraw()
end

local function blur_to_prompt()
  bone.gui.focus(nil)
  if bone.ui and bone.ui.panel and bone.ui.panel.focused and bone.ui.panel.focused() then
    bone.ui.panel.focus(nil)
  end
  redraw()
end

local function close()
  close_catalog()
  open, overlaid, auto_closed = false, false, false
  st.menu, st.context, st.renaming = false, nil, nil
  blur_to_prompt()
end

local function archive_selected()
  local r = st.page == "chats" and st.items[st.sel]
  if not (r and r.kind == "chat") then return false end
  if chats.archivable(r.section) then archive_chat(sid(r), r.session.title) end
end

local function pin_selected()
  local r = st.page == "chats" and st.items[st.sel]
  if r and r.kind == "chat" then toggle_pin(sid(r)) end
end

local function rename_selected()
  local r = st.page == "chats" and st.items[st.sel]
  if r and r.kind == "chat" then start_rename(sid(r), r.session.title) end
end

local KEYS = {
  esc = function()
    if st.context then st.context = nil redraw() return end
    if st.menu then st.menu = false redraw() return end
    if st.query ~= "" then
      st.query, st.sel = "", 1
      compute(true)
      bone.gui.scroll("sessions-list", "top")
      redraw()
      return
    end
    if overlaid then
      close()
    else
      blur_to_prompt()
    end
  end,
  ["ctrl+o"] = close,
  [keylabel.binding("sessions")] = close,
  tab = switch_page, ["shift+tab"] = switch_page,
  enter = function() if st.page == "chats" then choose(st.sel) end end,
  ["ctrl+t"] = pin_selected,
  [keylabel.binding("pin_chat")] = pin_selected,
  f2 = rename_selected,
  [keylabel.binding("rename_chat")] = rename_selected,
  [keylabel.binding("archive_chat")] = archive_selected,
  [keylabel.binding("undo")] = function()
    if not last_archived then return false end
    local prev = last_archived
    last_archived = nil
    chats.unarchive(prev.id)
    local label = (prev.title and prev.title ~= "") and ('"' .. prev.title .. '"') or "chat"
    bone.notify("Unarchived " .. label)
  end,
  up = function() select(st.sel - 1) end, down = function() select(st.sel + 1) end,
  pageup = function() select(st.sel - 5) end, pagedown = function() select(st.sel + 5) end,
}

local function on_key(key)
  if KEYS[key] then return KEYS[key]() ~= false end
  if st.page == "running" and key == "x" and st.items[st.sel] then
    chats.stop(st.items[st.sel])
    return true
  end
  return false
end

local function action(glyph, label, fn, id, on)
  return widgets.icon_button(glyph, label, fn, { hl = on and "Normal" or "Dim", size = 13, box = 22,
    focusable = false, tooltip = label, id = "sidebar-" .. glyph .. ":" .. id })
end

local function title_spans(text, query)
  if not query or query == "" then return nil end
  local low, q = text:lower(), query:lower()
  if #low ~= #text then return nil end
  local spans, pos = {}, 1
  while pos <= #text do
    local s, e = low:find(q, pos, true)
    if not s then break end
    if s > pos then spans[#spans + 1] = text:sub(pos, s - 1) end
    spans[#spans + 1] = { text = text:sub(s, e), hl = "Accent", bold = true }
    pos = e + 1
  end
  if #spans == 0 then return nil end
  if pos <= #text then spans[#spans + 1] = text:sub(pos) end
  return spans
end

local function status_node(s, id)
  local box = { direction = "row", align = "center", gap = 5, group_hover = id and { opacity = 0 } or nil }
  if s.state == "running" then
    box[#box + 1] = widgets.spinner(12, "SessionWorking")
  elseif s.state == "waiting" then
    box[#box + 1] = widgets.status_dot("waiting", { tooltip = false })
  end
  box[#box + 1] = { text = s.text or "", hl = s.hl or "Dim", size = style.size.micro, wrap = false }
  return box
end

local TIPS = { waiting = "Waiting for you", failed = "Its last turn failed", unread = "Finished while you were elsewhere" }

local function row(i)
  local r = st.rows[i]
  if not r then return { height = 0 } end
  if r.kind == "header" then
    local icons = require("bone.nodes.icons")
    local name = chats.sections[r.section]
    return {
      height = ROW.header, padding = { 12, 0, 2, 0 }, direction = "column", cursor = "pointer",
      on_click = function()
        close_catalog()
        if st.query == "" then chats.toggle_folded(r.section) end
      end,
      style.finish({
        grow = 1, direction = "row", align = "center", gap = 6, padding = { 0, 9 }, radius = style.radius.md,
        border = 1, border_color = (r.item == st.sel and has_keys()) and "Accent" or "transparent",
        hover = { bg = style.hover() }, transition = style.motion.base,
        { text = name, hl = "Dim", size = style.size.small, medium = true, wrap = false },
        { text = tostring(r.count), hl = "Dim", size = style.size.micro, wrap = false },
        { grow = 1 },
        { opacity = r.folded and 1 or 0, group_hover = { opacity = 1 },
          icons.node(r.folded and "chevron_right" or "chevron_down", { size = 11, hl = "Dim" }) },
      }),
    }
  end
  if r.kind == "none" then
    return { height = ROW.none, direction = "row", align = "center", justify = "center",
      { text = r.text, hl = "Dim", size = style.size.caption } }
  end
  local on = r.item == st.sel
  local current = r.id and r.id == (bone.chat.session() or {}).session_id
  local status = r.status or {}
  local title = { direction = "row", gap = 8, align = "center", height = 30 }
  if r.id and st.renaming == r.id then
    if bone.gui.focused() == "sidebar-rename" then
      st.rename_focused = true
    elseif st.rename_focused then
      local id, text = r.id, bone.gui.input_text("sidebar-rename")
      if text == r.title then text = nil end
      st.renaming, st.rename_focused = nil, false
      bone.defer(0, function() rename(id, text, true) end)
    end
  end
  local menu_open = st.context ~= nil or st.menu
  local ctx_row = st.context and st.context.id == r.id
  if r.id and st.renaming == r.id then
    title[#title + 1] = style.finish({
      id = "sidebar-rename", grow = 1, size = style.size.body, hl = "Normal", bg = "Normal",
      radius = style.radius.sm - 1, padding = { 1, 6 }, border = 1, border_color = "PromptBorder",
      on_key = function(k)
        if k == "esc" then st.renaming, st.rename_focused = nil, false take_keys() redraw() return true end
        return false
      end,
      text_input = {
        value = r.title, select = true,
        on_submit = function(text) rename(r.id, text) end,
      },
    })
  else
    local quiet = r.section == 4 and not ((on and has_keys()) or current or status.state)
    local spans = st.page == "chats" and title_spans(r.title, st.query) or nil
    local title_node = {
      size = style.size.body,
      color = quiet and group("Muted", nil) or "Normal",
      text_overflow = "ellipsis", wrap = false, grow = 1, shrink = 1,
    }
    if spans then title_node.spans = spans else title_node.text = r.title end
    title[#title + 1] = title_node
    local id = r.id
    if id and st.query ~= "" and not spans then
      title[#title + 1] = { text = r.folder, size = style.size.micro, hl = "Dim", wrap = false,
        text_overflow = "ellipsis", max_width = 90, shrink = 0 }
    end
    title[#title + 1] = { height = 22, shrink = 0, direction = "row", align = "center", status_node(status, id) }
    if id and not menu_open then
      local actions = { direction = "row", gap = 6, height = 22, padding = { 0, 0, 0, 8 },
        bg = current and "Selection" or style.hover(),
        action("pin", r.pinned and "Unpin" or "Pin", function() toggle_pin(id) end, id, r.pinned),
        action("edit", "Rename", function() start_rename(id, r.title) end, id) }
      if chats.archivable(r.section) then
        actions[#actions + 1] = action("archive", "Archive", function() archive_chat(id, r.title) end, id)
      end
      title[#title + 1] = { position = "absolute", right = 0, top = 4, direction = "row",
        bg = style.alpha(under(), "ff", "bg") or under(), opacity = 0, group_hover = { opacity = 1 }, actions }
    end
  end
  local tip = TIPS[status.state]
  if r.meta and r.meta ~= "" then tip = tip and (tip .. " · " .. r.meta) or r.meta end
  return {
    id = r.id and ("sidebar-row:" .. r.id) or nil,
    height = ROW.card, padding = { 2, 0 }, direction = "column",
    cursor = "pointer", tooltip = not menu_open and tip or nil,
    on_click = function()
      close_catalog()
      if st.page == "running" then
        select(r.item)
      elseif st.renaming ~= r.id then
        choose(r.item, true)
      end
    end,
    on_secondary = r.id and function(pos)
      close_catalog()
      st.menu = false
      local row_r = bone.gui.rect("sidebar-row:" .. r.id)
      local card_r = bone.gui.rect(CARD)
      local px, py
      if pos and (pos.x ~= 0 or pos.y ~= 0) and row_r and card_r then
        px = row_r.x - card_r.x + pos.x
        py = row_r.y - card_r.y + pos.y
      elseif last_right and card_r then
        px = last_right.x - card_r.x
        py = last_right.y - card_r.y
      elseif row_r and card_r then
        px = row_r.x - card_r.x + 12
        py = row_r.y - card_r.y + ROW.card
      else
        px, py = 12, 100
      end
      st.context = {
        id = r.id, item = r.item, title = r.title, pinned = r.pinned, section = r.section,
        x = px, y = py, card_w = card_r and card_r.w or M.width, card_h = card_r and card_r.h or 480,
      }
      redraw()
    end or nil,
    style.finish({
      grow = 1, direction = "column", justify = "center", padding = { 0, 9 },
      radius = style.radius.md, bg = current and "Selection" or nil,
      border = 1, border_color = ctx_row and "Accent" or ((on and not current and has_keys()) and "Accent" or "transparent"),
      hover = (not current and not menu_open) and { bg = style.hover() } or nil, transition = style.motion.base,
      title,
    }),
  }
end

local function project_filter()
  if not st.project then return nil end
  local name = folder(st.project)
  local icons = require("bone.nodes.icons")
  return widgets.press({
    direction = "row", align = "center", gap = 10, height = 30, padding = { 0, 8 }, radius = style.radius.md,
    icons.node("folder", { hl = "Normal" }),
    { text = name, size = style.size.body, hl = "Normal", text_overflow = "ellipsis", wrap = false, shrink = 1 },
    icons.node(st.menu and "arrow_up" or "chevron_down", { size = 12, hl = "Dim" }),
    { grow = 1 },
    widgets.press({
      text = "×", size = style.size.caption, hl = "Dim", padding = { 0, 4 }, radius = style.radius.sm - 1,
      hover = { color = "Normal" },
    }, function() set_project(nil) end),
  }, function()
    close_catalog()
    st.menu = not st.menu
    redraw()
  end)
end

local function project_menu()
  if not st.menu then return nil end
  local menu = {
    position = "absolute", left = 8, right = 8, top = 46, z = 30,
    bg = "Panel", radius = style.radius.lg, border = 1, border_color = "PromptBorder", padding = 4,
    shadow = style.shadow.menu, direction = "column", max_height = 360,
    overflow = "scroll", id = "sidebar-projects", transition = style.appear(-6),
  }
  local function item(label, count, cwd)
    local on = st.project == cwd
    return widgets.press({
      direction = "row", align = "center", gap = 8, padding = { 6, 10 }, radius = style.radius.sm,
      bg = on and "Selection" or nil,
      { text = label, size = style.size.caption, hl = on and "Normal" or nil, text_overflow = "ellipsis", grow = 1, shrink = 1 },
      count and { text = tostring(count), size = style.size.micro, hl = "Dim" } or nil,
    }, function() set_project(cwd) end, nil, not on)
  end
  menu[#menu + 1] = item("All projects", #st.all, nil)
  for _, p in ipairs(projects()) do menu[#menu + 1] = item(p.name, p.count, p.cwd) end
  style.finish(menu)
  return {
    position = "absolute", left = 0, right = 0, top = 0, bottom = 0, z = 29, block_input = true,
    on_click = function() st.menu = false redraw() end,
    menu,
  }
end

local function context_menu()
  local c = st.context
  if not c then return nil end
  local icons = require("bone.nodes.icons")
  local rows = {}
  local function item(icon, label, fn, danger)
    rows[#rows + 1] = widgets.press({
      direction = "row", align = "center", gap = 8, height = 30, padding = { 0, 10 }, radius = style.radius.sm,
      icons.node(icon, { size = 14, hl = danger and "ErrorMsg" or "Dim" }),
      { text = label, size = style.size.caption, hl = danger and "ErrorMsg" or "Normal", wrap = false },
    }, function()
      st.context = nil
      fn()
      redraw()
    end)
  end
  item("chat", "Open", function() choose(c.item, true) end)
  item("pin", c.pinned and "Unpin" or "Pin", function() toggle_pin(c.id) take_keys() end)
  item("edit", "Rename", function() start_rename(c.id, c.title) end)
  if chats.archivable(c.section) then
    item("archive", "Archive", function() archive_chat(c.id, c.title) end, true)
  elseif chats.archived[c.id] then
    item("archive", "Unarchive", function() chats.unarchive(c.id) take_keys() end)
  end
  item("trash", c.confirm and "Delete for good?" or "Delete", function()
    if c.confirm then chats.delete(c.id, c.title) else c.confirm, st.context = true, c end
  end, true)
  local menu_w = math.min(168, math.max(120, (c.card_w or M.width) - 16))
  local menu_h = #rows * 30 + 8
  local left = math.max(8, math.min((c.card_w or M.width) - menu_w - 8, c.x or 8))
  local top = c.y or 100
  if c.card_h and top + menu_h + 8 > c.card_h then
    top = math.max(8, top - menu_h)
  end
  local menu = {
    position = "absolute", left = left, top = top, width = menu_w, z = 30,
    bg = "Panel", radius = style.radius.lg, border = 1, border_color = "PromptBorder", padding = 4,
    shadow = style.shadow.menu, direction = "column", id = "sidebar-context",
    autofocus = true, transition = style.appear(-4),
    on_key = function(k)
      if k == "esc" then
        st.context = nil
        take_keys()
        redraw()
        return true
      end
      return false
    end,
  }
  for _, row_node in ipairs(rows) do menu[#menu + 1] = row_node end
  style.finish(menu)
  return {
    position = "absolute", left = 0, right = 0, top = 0, bottom = 0, z = 29, block_input = true,
    on_click = function() st.context = nil redraw() end,
    on_secondary = function() st.context = nil redraw() end,
    on_scroll = function() end,
    menu,
  }
end

local function capped_width(win_w)
  if not win_w then return M.width end
  return math.max(0, math.min(M.width, win_w - 48, math.max(180, math.floor(win_w * 0.72))))
end

local function docks(win_w)
  return win_w - capped_width(win_w) >= M.chat_min
end

local grab

function M.node(ctx)
  local win_w = ctx and ctx.width
  local resized = win_w ~= nil and win_w ~= last_win_w
  if win_w then last_win_w = win_w end
  if resized or (win_w and last_docked == nil) then
    local docked = docks(win_w)
    if docked ~= last_docked then
      last_docked = docked
      if not docked and open then
        open, auto_closed, overlaid, st.menu, st.context, st.renaming = false, true, false, false, nil, nil
        if has_keys() or bone.gui.focused() == "sidebar-rename" then bone.gui.focus(nil) end
        return nil, 0
      elseif docked and auto_closed then
        open, auto_closed = true, false
        compute()
        refresh()
      end
    end
  end
  if not open then
    overlaid = false
    return nil, 0
  end
  local card_w = capped_width(win_w)
  overlaid = win_w ~= nil and (win_w - card_w < M.chat_min)
  local inner = M.content()
  inner.width = card_w - (overlaid and 2 or 1)
  local handle = {
    position = "absolute", top = 0, bottom = 0, right = 0, width = 6, z = 1, cursor = "col-resize",
    on_press = function(pos) grab = 6 - pos.x end,
    on_drag = function(pos)
      local left = (bone.gui.rect(CARD) or { x = 0 }).x
      local w = math.floor(pos.x - left + (grab or 3))
      local max_w = last_win_w and math.min(M.max_width, math.max(M.min_width, last_win_w - 48)) or M.max_width
      if last_win_w and not overlaid then
        max_w = math.min(max_w, math.max(M.min_width, last_win_w - M.chat_min))
      end
      w = math.max(M.min_width, math.min(max_w, w))
      if w ~= M.width then M.width = w redraw() end
    end,
    on_release = function() bone.state.save("sidebar-width", M.width) end,
  }
  local card = { id = CARD, width = card_w, overflow = "hidden", direction = "row", inner, handle }
  if overlaid then
    local below = bone.gui.window_info().titlebar and require("bone.nodes.titlebar").height or 0
    card.position, card.left, card.top, card.bottom, card.z = "absolute", M.inset, M.inset + below, M.inset, 8
    card.shadow = style.shadow.card
    if has_keys() then card.border_color = group("WinSeparatorFocus", "Accent") end
    card.transition = style.appear(nil, -16)
    local backdrop = style.finish({
      position = "absolute", left = 0, right = 0, top = 0, bottom = 0, z = 7, id = "sidebar-scrim",
      bg = style.scrim.dialog, on_click = close, on_scroll = function() end, transition = style.appear(),
    })
    return widgets.card(card), 0, backdrop
  end
  local g = bone.hl.get("Sidebar")
  card.bg = (g and g.bg) and "Sidebar" or "Panel"
  local lit = has_keys()
  table.insert(card, #card, { position = "absolute", top = 0, bottom = 0, right = 0, width = lit and 2 or 1,
    bg = lit and style.alpha("WinSeparatorFocus", "ff", "fg", "Accent") or style.alpha("WinSeparator", "ff", "fg", "PromptBorder") })
  return style.finish(card), card_w
end

function M.content()
  local jobs = chats.jobs()
  if st.page == "running" and #jobs > 0 then bone.gui.invalidate(1000) end
  local minute = math.floor(os.time() / 60)
  local window = chats.recent_window()
  if minute ~= st.minute or window ~= st.window then compute() end
  local running = false
  for _, r in ipairs(st.rows) do
    if r.kind == "card" and r.status and r.status.state == "running" then running = true break end
  end
  if running and os.time() ~= st.second then
    st.second = os.time()
    if st.page == "running" then
      compute()
    else
      for _, r in ipairs(st.rows) do
        if r.kind == "card" and r.id and r.status and r.status.state == "running" then
          r.status = chats.status(r.id, r.at or 0)
        end
      end
    end
  end
  bone.gui.invalidate(running and 1000 or (60 - os.time() % 60) * 1000)
  local icons = require("bone.nodes.icons")
  local muted = group("Muted", "Dim")
  local function nav(icon, name, on, click, count)
    return widgets.press({
      direction = "row", align = "center", gap = 10, height = 30, padding = { 0, 8 }, radius = style.radius.md,
      icons.node(icon, { hl = on and "Normal" or "Dim" }),
      { text = name, size = style.size.body, hl = on and "Normal" or muted, grow = 1 },
      count and { text = tostring(count), size = style.size.micro, font = "mono", hl = "Dim" } or nil,
    }, click)
  end
  local out = {
    id = ID, on_key = on_key,
    direction = "column", padding = { overlaid and 10 or math.max(10, require("bone.nodes.titlebar").offset()), 8, 0, 8 }, gap = 1,
  }
  out[#out + 1] = {
    direction = "row", align = "center", gap = 8, margin = { 0, 0, 8, 0 },
    style.finish({
      direction = "row", align = "center", gap = 8, height = 32, padding = { 0, 6, 0, 10 },
      grow = 1, width = 0,
      bg = style.alpha("WinSeparator", "ff", "fg", "Normal"), radius = style.radius.md, border = 1, border_color = has_keys() and "Accent" or "PromptBorder",
      cursor = "text", on_click = function() close_catalog() bone.gui.focus(SEARCH) end,
      icons.node("search", { hl = "Dim", size = 15 }),
      {
        id = SEARCH, grow = 1, width = 0, size = style.size.body, hl = "Normal", on_key = on_key,
        text_input = {
          placeholder = "Search", value = st.query,
          on_change = function(text)
            close_catalog()
            last_archived = nil
            if st.page ~= "chats" then st.page = "chats" end
            st.query, st.sel = text, 1
            compute(true)
            bone.gui.scroll("sessions-list", "top")
            redraw()
          end,
        },
      },
      widgets.keycap(keylabel.for_action("sessions")),
    }),
    st.page == "chats" and widgets.icon_button("folder", "Filter by project", function()
      close_catalog()
      st.context = nil
      st.menu = not st.menu
      redraw()
    end, { box = 28, size = 15, hl = st.project and "Normal" or muted, radius = style.radius.md,
      tooltip = "Filter by project", id = "sidebar-projects-button" }) or nil,
    widgets.icon_button("compose", "New chat", function()
      close_catalog()
      st.context = nil
      bone.gui.focus(nil)
      bone.action("new_session")
    end, { box = 28, size = 16, hl = muted, radius = style.radius.md, id = "sidebar-new" }),
  }
  out[#out + 1] = nav("chat", "Chats", st.page == "chats", function()
    close_catalog()
    if st.page ~= "chats" then switch_page() end
  end)
  out[#out + 1] = nav("terminal", "Processes", st.page == "running", function()
    close_catalog()
    if st.page ~= "running" then switch_page() end
  end, #jobs > 0 and #jobs or nil)
  out[#out + 1] = nav("layers", "Catalog", false, function()
    if catalog_id then
      close_catalog()
      take_keys()
      redraw()
      return
    end
    catalog_id = require("bone.catalog").open(function()
      catalog_id = nil
      if not suppress_catalog_keep then take_keys() end
    end)
  end)
  if st.page == "chats" then
    out[#out + 1] = project_filter()
  end
  nodes.append(out, bone.gui.slots.nodes("sidebar.top"))
  out[#out + 1] = {
    id = "sessions-list", grow = 1, padding = { 0, 0, 8, 0 },
    scrollbar = { width = 4, inset = 1, show = "hover" },
    list = {
      count = #st.rows, estimate = ROW.card,
      key = st.page .. ":" .. st.version
        .. (st.context and (":ctx:" .. tostring(st.context.id)) or "")
        .. (st.menu and ":menu" or ""),
      item = row,
    },
  }
  nodes.append(out, bone.gui.slots.nodes("sidebar.bottom"))
  local user = os.getenv("USER") or os.getenv("USERNAME") or ""
  out[#out + 1] = style.finish({
    direction = "row", align = "center", gap = 10, height = 48, shrink = 0, padding = { 0, 2, 0, 4 },
    margin = { 0, -8, 0, -8 }, border = { 1, 0, 0, 0 }, border_color = "WinSeparator",
    { width = 0, padding = { 0, 4 } },
    user ~= "" and style.finish({
      width = 24, height = 24, radius = 12, border = 1, border_color = "PromptBorder", bg = "Selection",
      justify = "center", align = "center",
      { text = user:sub(1, 1):upper(), size = style.size.micro, medium = true, hl = "Normal" },
    }) or nil,
    { text = user, size = style.size.body, hl = muted, grow = 1, wrap = false, text_overflow = "ellipsis" },
    widgets.icon_button("gear", "Settings", function()
      close_catalog()
      st.context = nil
      require("bone.config").open(nil, take_keys)
    end, { box = 28, size = 16, hl = muted, radius = style.radius.md, id = "sidebar-settings" }),
    { width = 4 },
  })
  local clear, solid = style.alpha(under(), "00", "bg"), style.alpha(under(), "ff", "bg")
  if clear and solid then
    out[#out + 1] = { position = "absolute", left = 0, right = 0, bottom = 48, height = 28, z = 1,
      gradient = { clear, solid }, radius = overlaid and { 0, 0, style.radius.round - 1, style.radius.round - 1 } or nil }
  end
  out[#out + 1] = st.page == "chats" and project_menu() or nil
  out[#out + 1] = context_menu()
  return out
end

local function load()
  refresh()
  chats.fetch_shells(function() compute() redraw() end)
  chats.fetch_active(function() compute() redraw() end)
  redraw()
end

function M.open()
  if open then
    if has_keys() or bone.gui.focused() == "sidebar-rename" then
      close()
    else
      take_keys()
      redraw()
    end
    return
  end
  auto_closed = false
  open, st.loading, st.sel, st.picked, st.context = true, true, 1, false, nil
  compute()
  local current = (bone.chat.session() or {}).session_id
  if current then
    for i, item in ipairs(st.items) do
      if item.kind == "chat" and sid(item) == current then st.sel = i break end
    end
  end
  take_keys()
  load()
end

M.close = close

bone.plugin.carry("bone.sidebar", function()
  if not (open or auto_closed) then return end
  return { open = open, auto_closed = auto_closed, win_w = last_win_w, docked = last_docked,
    list_at = list_at, stats_since = stats_since, st = { page = st.page, query = st.query, sel = st.sel,
      picked = st.picked, all = st.all, stats = st.stats, loading = st.loading, project = st.project } }
end)

bone.on("ready", function()
  local kept = bone.plugin.carried("bone.sidebar")
  if not kept then return end
  open, auto_closed, last_win_w, last_docked = kept.open, kept.auto_closed, kept.win_w, kept.docked
  list_at, stats_since = kept.list_at, kept.stats_since
  for k, v in pairs(kept.st) do st[k] = v end
  index()
  if not open then return end
  compute()
  load()
end)

function M.is_open() return open end
function M.is_docked() return open and not overlaid end

chats.watch(function(kind, ev)
  ev = type(ev) == "table" and ev or {}
  local id = ev.session_id
  if kind == "updated" then
    if ev.cwd ~= nil then upsert(ev) soon() return end
    if not (id and by_id[id]) then return end
    touch(id)
    if not st.all[by_id[id]].title then list_at = 0 end
    soon(2000)
    refresh_soon()
  elseif kind == "created" then
    if not upsert(ev) and not ev.owner then list_at = 0 refresh_soon() end
    soon()
  elseif kind == "deleted" then
    remove(id)
    soon()
  elseif kind == "turn" then
    touch(id)
    soon()
    refresh_soon()
  elseif open then
    compute()
    redraw()
  end
end)

bone.on("turn/started", function(ev)
  local i = type(ev) == "table" and by_id[ev.session_id]
  local s = i and st.all[i]
  if not s or s.title then return end
  local line
  for l in (type(ev.text) == "string" and ev.text or ""):gmatch("[^\n]+") do
    l = l:match("^%s*(.-)%s*$")
    if l ~= "" then line = l break end
  end
  line = line or (type(ev.images) == "table" and ev.images[1] and ev.images[1].name)
  if type(line) ~= "string" or line == "" then return end
  local n = 0
  for at in line:gmatch("()[^\128-\191]") do
    n = n + 1
    if n > 80 then line = line:sub(1, at - 1) .. "…" break end
  end
  s.title = line
  soon()
end)

bone.on("server/reconnected", function()
  list_at = 0
  refresh(true)
end)

bone.on("mouse", function(ev)
  if ev.action == "down" and ev.button == "right" and ev.px then
    last_right = { x = ev.px, y = ev.py }
  end
  if not st.context or ev.action ~= "down" or not ev.px then return end
  local function inside(r)
    return r and ev.px >= r.x and ev.px < r.x + r.w and ev.py >= r.y and ev.py < r.y + r.h
  end
  if inside(bone.gui.rect("sidebar-context")) then return end
  if ev.button == "right" or not inside(bone.gui.rect(CARD)) then
    st.context = nil
    redraw()
  end
end)

return M
