local M = {}
local panel, state
local start_rename, finish_rename, archive
local chats = require("bone.chats")
local gui = require("bone.keylabel").is_gui()
local empty_row = {}
local recent_window = chats.recent_window
local count, timestamp = chats.count, chats.timestamp

local function setup_colors()
  local selection = bone.hl.get("Selection") or {}
  local background = bone.ui.sessions_background or (bone.hl.get("InputBackground") or {}).bg or "#141414"
  bone.hl.set("SessionBackground", { link = "Normal", bg = background })
  bone.hl.set("SessionDim", { link = "Dim", bg = background })
  bone.hl.set("SessionAccent", { link = "Accent", bg = background, bold = true })
  bone.hl.set("SessionCardTitle", { link = "Accent", bg = selection.bg, bold = true })
  bone.hl.set("SessionCardMeta", { link = "Dim", bg = selection.bg })
  bone.hl.set("SessionTab", { link = "Normal", bg = background, bold = true })
  bone.hl.set("SessionTabLine", { link = "Accent", bg = background })
  bone.hl.set("SessionCount", { link = "WarningMsg", bg = background })
  local function dot(name, link)
    bone.hl.set(name, { link = link, bg = background, bold = true })
    bone.hl.set(name .. "Selected", { link = link, bg = selection.bg, bold = true })
  end
  dot("SessionDotWaiting", "SessionWaiting")
  dot("SessionDotUnread", "SessionUnread")
  dot("SessionDotOff", "Dim")
  bone.hl.set("SessionHeader", { link = "Dim", bg = background, bold = true })
  local muted = (bone.hl.get("Muted") or {}).fg
  if muted == (bone.hl.get("Normal") or {}).fg then muted = nil end
  bone.hl.set("SessionQuiet", muted and { fg = muted, bg = background } or { link = "Dim", bg = background })
  for name, link in pairs({ Working = "SessionWorking", Waiting = "SessionWaiting",
      Done = "SessionDone", Failed = "SessionFailed", Time = "Dim" }) do
    bone.hl.set("SessionStatus" .. name, { link = link, bg = background })
    bone.hl.set("SessionStatus" .. name .. "Selected", { link = link, bg = selection.bg })
  end
end

local STATUS = {
  SessionWorking = "SessionStatusWorking", SessionWaiting = "SessionStatusWaiting",
  SessionDone = "SessionStatusDone", SessionFailed = "SessionStatusFailed", Dim = "SessionStatusTime",
}

local WIDTH, MIN_WIDTH, CHAT_WIDTH, FULL_BELOW = 48, 28, 40, 50
local screen_cols

local function screen_width()
  if screen_cols then return screen_cols end
  local w = 0
  local geometry = bone.ui.geometry and bone.ui.geometry()
  for _, l in ipairs(geometry and geometry.leaves or {}) do w = math.max(w, l.x + l.width) end
  for _, p in ipairs(bone.ui.panel.list()) do
    if p.visible then w = math.max(w, p.col + p.width) end
  end
  return w > 0 and w or 120
end

local function place()
  local chosen = tonumber(bone.state.load("sessions-width").width) or tonumber(bone.ui.sessions_width)
  if gui then return chosen or WIDTH, false end
  local total = screen_width()
  if total < FULL_BELOW then return total, true end
  local room = total - 1
  for _, p in ipairs(bone.ui.panel.list()) do
    if p.id ~= "sessions" and p.visible and (p.dock == "left" or p.dock == "right") then
      room = room - p.width - 1
    end
  end
  local default = math.max(MIN_WIDTH, math.min(WIDTH, math.floor(total * 0.4)))
  if room - MIN_WIDTH < CHAT_WIDTH then return math.min(chosen or default, total), true end
  if chosen then return chosen, false end
  return math.min(default, room - CHAT_WIDTH), false
end

local function spinner_frame()
  local s = bone.ui.spinner
  local frames = s and s.frames or { "⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏" }
  return frames[math.floor(bone.now() / (s and s.interval or 120)) % #frames + 1]
end

local function float_view(spec, width)
  local view = { floating = true, top = 0, height = 0, width = width, has_focus = true }
  local function draw(ctx)
    view.height = ctx.height
    local edge = view.width < screen_width()
    local info = { width = view.width - (edge and 1 or 0), height = ctx.height, top = view.top,
      focused = view.has_focus, spinner = spinner_frame() }
    local lines = spec.render(info)
    view.top = math.max(0, math.min(view.top, #lines - ctx.height))
    local out = {}
    for i = 1, ctx.height do
      local line = {}
      for k, s in ipairs(lines[view.top + i] or {}) do line[k] = s end
      if edge then line[#line + 1] = { "│", view.has_focus and "WinSeparatorFocus" or "WinSeparator" } end
      out[i] = line
    end
    return out
  end
  view.id = bone.ui.win({ lines = draw, width = width, anchor = "screen", row = 0, col = 0,
    focus = true, keys = spec.keys, on_key = spec.on_key })
  function view:info()
    return { visible = true, top = self.top, height = self.height, width = self.width, col = 0, row = 0 }
  end
  function view:scroll(n)
    self.top = n == "top" and 0 or math.max(0, self.top + n)
    bone.ui.update(self.id, {})
  end
  function view:update(change)
    if change.size then
      self.width = change.size
      bone.ui.update(self.id, { width = change.size })
    end
  end
  function view:focus()
    self.has_focus = true
    bone.ui.update(self.id, { focus = true })
  end
  function view:release()
    self.has_focus = false
    bone.ui.update(self.id, { focus = false })
  end
  function view:is_open() return bone.ui.is_open(self.id) end
  function view:close() bone.ui.close(self.id) end
  return view
end

local function has_keys()
  if panel.floating then return panel.has_focus end
  return bone.ui.panel.focused() == "sessions"
end

local function leave()
  state.confirm = nil
  if panel.floating then panel:close() else bone.ui.panel.focus(nil) end
end

local function pass(key, stay)
  return function()
    local p = panel
    state.confirm, state.renaming = nil, nil
    if not p.floating then bone.ui.panel.focus(nil)
    elseif stay then p:release()
    else p:close() end
    bone.press(key)
    if stay and p:is_open() then p:focus() end
  end
end

local undo
local function undo_live()
  if undo and bone.now() >= undo.expires then undo = nil end
  return undo
end

local function footer_shown()
  return state.focused or state.confirm ~= nil or (state.page == "chats" and undo_live() ~= nil)
end

local function offer_undo(id, title, seconds)
  undo = { id = id, title = title, expires = bone.now() + seconds * 1000 }
end

local function unarchive_last()
  local u = undo_live()
  if not u then return end
  undo = nil
  chats.unarchive(u.id)
  bone.notify("Unarchived “" .. bone.text.truncate(u.title, 40) .. "”")
end

function M.archive_current(id)
  if gui then return chats.archive(id) end
  local s = bone.chat.session() or {}
  id = id or s.session_id
  if not id then return bone.notify("Nothing to archive: this chat has no messages yet") end
  local title = (id == s.session_id and s.title) or "untitled"
  chats.archive(id)
  local name = "“" .. bone.text.truncate(title, 40) .. "”"
  if chats.pinned[id] then
    return bone.notify(name .. " is pinned, so it stays listed · ctrl+o, then ctrl+t unpins")
  end
  offer_undo(id, title, 30)
  local open = panel and panel:is_open() and not state.parked
  bone.notify("Archived " .. name .. (open and " · click “u undo” in the sidebar" or " · ctrl+o, then u to undo"))
end

local function unarchivable(r)
  return r.section == 4 and chats.archived[r.session.session_id]
    and r.at >= os.time() - recent_window()
end

local function delete_confirmed()
  local c = state.confirm
  state.confirm = nil
  if not c then return end
  chats.delete(c.id, c.title, function()
    if undo and undo.id == c.id then undo = nil end
  end)
end

local jobs = chats.jobs

local function filter_running()
  local key = state.items[state.selected] and state.items[state.selected].key
  local titles = {}
  for _, s in ipairs(state.all) do titles[s.session_id] = s.title end
  for _, s in ipairs(bone.chat.sessions()) do
    if s.session_id then titles[s.session_id] = titles[s.session_id] or s.title end
  end
  state.filter_minute, state.filter_window, state.filter_dirty = math.floor(os.time() / 60), recent_window(), false
  state.items = jobs()
  state.lines, state.hits, state.descriptors, state.rows, state.visible_rows = {}, {}, {}, {}, {}
  state.running, state.titles = #state.items > 0, titles
  local function append(kind, index)
    state.rows[#state.rows + 1] = empty_row
    state.descriptors[#state.rows] = { kind, index }
    return #state.rows
  end
  append("blank")
  append("tabs")
  append("underline")
  append("blank")
  state.footer = footer_shown()
  if state.footer then
    append("help")
    append("keys")
  end
  if #state.items == 0 then append("status") end
  local previous
  for i, j in ipairs(state.items) do
    if j.key == key then state.selected = i end
    if j.chat ~= previous then
      if previous then append("separator") end
      append("chat", i)
      previous = j.chat
    end
    local line = append("job", i)
    append("job_meta", i)
    append("blank")
    state.lines[i], state.hits[line], state.hits[line + 1] = line, i, i
  end
  state.selected = math.min(math.max(1, state.selected), #state.items)
end

local function key_of(r)
  if not r then return nil end
  if r.kind == "header" then return "header:" .. r.section end
  return r.session and r.session.session_id
end

local function list_rows()
  local g = chats.grouped(state.all, state.query, state.stats)
  local section, items = {}, g.items
  for _, s in ipairs(items) do
    local n = g.groups[s.session_id]
    section[s.session_id] = n == 3 and 2 or n
  end
  local function recent(a, b)
    local x, y = a.session_id, b.session_id
    if section[x] ~= section[y] then return section[x] < section[y] end
    if g.activities[x] ~= g.activities[y] then return g.activities[x] > g.activities[y] end
    return x < y
  end
  table.sort(items, recent)
  if not (state.loading or state.stats_loading) then
    local held = state.held
    for i = #items, 1, -1 do
      local id = items[i].session_id
      if not held[id] or held[id].section ~= section[id] then
        state.seq = state.seq - 1
        held[id] = { section = section[id], at = state.seq }
      end
    end
    table.sort(items, function(a, b)
      local x, y = held[a.session_id], held[b.session_id]
      if x.section ~= y.section then return x.section < y.section end
      return x.at < y.at
    end)
  end
  local rows, head = {}, nil
  for _, s in ipairs(items) do
    local n = section[s.session_id]
    if not head or head.section ~= n then
      head = { kind = "header", section = n, count = 0,
        folded = state.query == "" and chats.is_folded(n) }
      rows[#rows + 1] = head
    end
    head.count = head.count + 1
    if not head.folded then
      rows[#rows + 1] = { kind = "chat", session = s, section = n, at = g.activities[s.session_id] or 0 }
    end
  end
  return rows, g
end

local function layout()
  state.lines, state.hits, state.descriptors, state.rows = {}, {}, {}, {}
  state.visible_rows = {}
  local function append(kind, index)
    local line = #state.rows + 1
    state.rows[line] = empty_row
    state.descriptors[line] = { kind, index }
    return line
  end
  append("blank")
  append("tabs")
  append("underline")
  append("blank")
  append("search")
  state.footer = footer_shown()
  if state.footer then
    append("help")
    append("keys")
  end
  if state.loading or #state.items == 0 then
    append("status")
    if not state.loading and state.query ~= "" then append("status_clear") end
  end
  for i, r in ipairs(state.items) do
    local prev = state.items[i - 1]
    if prev and prev.kind == "chat" then state.hits[append("blank")] = i - 1 end
    if r.kind == "header" then append("separator") end
    local line = append(r.kind == "header" and "header" or "title", i)
    state.lines[i], state.hits[line] = line, i
    if r.kind == "chat" and i == state.selected then
      state.hits[append("meta", i)] = i
    end
  end
end

local function filter(reset)
  if reset then state.initial = nil end
  if state.page == "running" then return filter_running() end
  local key = not reset and key_of(state.items[state.selected]) or (not reset and state.initial)
  if reset then state.picked = false end
  if key and key:match("^header:") and not state.picked then key = state.initial end
  state.filter_minute, state.filter_window, state.filter_dirty = math.floor(os.time() / 60), recent_window(), false
  local rows, g = list_rows()
  state.items, state.running = rows, g.running
  state.selected = math.min(math.max(1, state.selected), #state.items)
  local found = false
  for i, r in ipairs(rows) do
    if key and key_of(r) == key then state.selected, found = i, true break end
  end
  if not found then
    local at = reset and 1 or state.selected
    local i = at
    while rows[i] and rows[i].kind ~= "chat" do i = i + 1 end
    if not rows[i] then
      i = math.min(at, #rows)
      while rows[i] and rows[i].kind ~= "chat" do i = i - 1 end
    end
    if rows[i] then state.selected = i end
  end
  layout()
end

local function reveal(info)
  info = info or panel:info()
  local first = state.lines[state.selected]
  if not first or not info.height or info.height == 0 then return end
  local top = info.top
  if first < top + 1 then
    top = first - 1
  elseif first + 2 > top + info.height then
    top = first + 2 - info.height
  end
  panel:scroll(top - info.top)
  info.top = top
end

local function choose(index)
  local r = state.items[index]
  if not r then return end
  state.renaming, state.confirm = nil, nil
  state.selected, state.picked = index, true
  if r.kind == "header" then
    if state.query == "" then chats.toggle_folded(r.section) end
    return
  end
  if state.page == "chats" then layout() end
  leave()
  bone.api.open_session(r.session and r.session.session_id or r.session_id)
end

local function switch_page()
  state.initial, state.renaming, state.confirm = nil, nil, nil
  state.pages[state.page] = { items = state.items, selected = state.selected, top = panel:info().top }
  state.page = state.page == "running" and "chats" or "running"
  local saved = state.pages[state.page] or { items = {}, selected = 1, top = 0 }
  state.items, state.selected = saved.items, saved.selected
  filter()
  panel:scroll(saved.top - panel:info().top)
end

local function selected_chat()
  local r = state.page == "chats" and state.items[state.selected]
  return r and r.kind == "chat" and r or nil
end

local function pin()
  local r = selected_chat()
  if r then chats.toggle_pin(r.session.session_id) end
end

local function stop()
  local j = state.items[state.selected]
  if j then chats.stop(j) end
end

local function move(delta)
  state.initial, state.picked, state.renaming, state.confirm = nil, true, nil, nil
  local was = state.selected
  state.selected = math.max(1, math.min(#state.items, state.selected + delta))
  if state.page == "chats" and state.selected ~= was then layout() end
  reveal()
end

local function render(ctx)
  if panel and (ctx.focused or false) ~= (state.edge or false) then
    state.edge = ctx.focused or false
    panel:update({ separator = state.edge })
  end
  if state.save_width then
    state.save_width = nil
    bone.state.save("sessions-width", { width = ctx.width })
  end
  state.focused = ctx.focused or false
  if not ctx.focused then state.renaming, state.confirm = nil, nil end
  if (state.footer or false) ~= footer_shown() then state.filter_dirty = true end
  if chats.note_running() then
    state.filter_dirty = true
  end
  if state.filter_dirty or state.filter_window ~= recent_window()
      or state.filter_minute ~= math.floor(os.time() / 60) then
    filter()
  end
  if state.initial and state.page == "chats" and not state.loading
      and not state.stats_loading and ctx.height > 0 then
    state.initial = nil
    reveal(ctx)
  end
  local function row(text, hl)
    text = bone.text.truncate(text:gsub("(%S)%s+", "%1 "), ctx.width)
    return { { text .. string.rep(" ", math.max(0, ctx.width - bone.text.width(text))), hl } }
  end
  local function spread(left, right, fill)
    local inner = math.max(0, ctx.width - 4)
    local rw = 0
    for _, span in ipairs(right) do rw = rw + bone.text.width(span[1]) end
    if rw > inner then right, rw = {}, 0 end
    local room = math.max(0, inner - rw - (rw > 0 and 2 or 0))
    local out, used = { { "  ", "Normal" } }, 0
    for _, span in ipairs(left) do
      local text = span[1]:gsub("%s+", " ")
      if bone.text.width(text) > room - used then text = bone.text.truncate(text, math.max(0, room - used)) end
      out[#out + 1] = { text, span[2] }
      used = used + bone.text.width(text)
    end
    out[#out + 1] = { string.rep(" ", math.max(0, inner - used - rw)), fill }
    for _, span in ipairs(right) do out[#out + 1] = span end
    out[#out + 1] = { "  ", "Normal" }
    return out
  end
  local function card(text, style, mark)
    local width = math.max(0, ctx.width - 4 - (mark and bone.text.width(mark[1]) or 0))
    text = bone.text.truncate(text:gsub("%s+", " "), width)
    local out = { { "  ", "Normal" } }
    out[#out + 1] = mark
    out[#out + 1] = { text .. string.rep(" ", math.max(0, width - bone.text.width(text))), style }
    out[#out + 1] = { "  ", "Normal" }
    return out
  end
  local function hints(list)
    local text
    for _, h in ipairs(list) do
      local longer = text and (text .. " · " .. h) or h
      if bone.text.width(longer) + 2 <= ctx.width then text = longer end
    end
    return "  " .. (text or list[1] or "")
  end
  local function titled(before, title, after)
    local room = ctx.width - 4 - bone.text.width(before) - bone.text.width(after)
    title = title:gsub("%s+", " ")
    if bone.text.width(title) > room then title = bone.text.truncate(title, math.max(1, room)) end
    return "  " .. before .. "“" .. title .. "”" .. after
  end
  local u = state.page == "chats" and undo_live()
  local function footer(kind)
    if state.confirm then
      if kind == "help" then return row(titled("Delete ", state.confirm.title, "?"), "ErrorMsg") end
      return row("  y delete · n keep", "Accent")
    end
    if kind == "help" then
      if u then return row(titled("Archived ", u.title, " · u undo"), "Accent") end
      if not ctx.focused then return row("", "Dim") end
      if state.page == "running" then return row(hints({ "↵ open", "x stop", "tab chats" }), "Dim") end
      local delete = (state.picked and state.query == "") and "d delete" or "del delete"
      return row(hints({ "↵ open", delete, "tab processes" }), "Dim")
    end
    if not ctx.focused then return row("", "Dim") end
    if panel and panel.floating then
      if state.query ~= "" and state.page == "chats" then
        return row(hints({ "esc clears", "ctrl+o close" }), "Dim")
      end
      return row("  esc/ctrl+o close", "Dim")
    end
    local esc = (state.query ~= "" and state.page == "chats") and "esc clears" or "esc prompt"
    return row(hints({ esc, "ctrl+o close" }), "Dim")
  end
  local blink_on = bone.now() % 1200 < 700
  local blinking = false
  local out = state.rows
  for _, line in ipairs(state.visible_rows) do out[line] = empty_row end
  state.visible_rows = {}
  local current = (bone.chat.session() or {}).session_id
  local top = math.min(ctx.top, math.max(0, #out - ctx.height))
  local styles = { Normal = "SessionBackground", Dim = "SessionDim", Accent = "SessionAccent" }
  for line = math.max(1, top + 1), math.min(#out, top + ctx.height) do
    local descriptor = state.descriptors[line]
    local kind, index = descriptor[1], descriptor[2]
    local formatted
    if kind == "tabs" then
      local n = state.page == "running" and #state.items or #jobs()
      formatted = {
        { "  ", "Normal" },
        { "Chats", state.page == "chats" and "SessionTab" or "Dim" },
        { "   ", "Normal" },
        { "Processes", state.page == "running" and "SessionTab" or "Dim" },
        { n > 0 and (" " .. n) or "", "SessionCount" },
        { fill = " ", hl = "Normal" },
      }
    elseif kind == "underline" then
      formatted = row(state.page == "running" and ("          " .. string.rep("─", 9)) or ("  " .. string.rep("─", 5)), "SessionTabLine")
    elseif kind == "search" then
      state.clear_cols = nil
      if state.query ~= "" and not ctx.focused then
        local before, after = "  filter: ", " · ✕ clear"
        local room = ctx.width - bone.text.width(before) - bone.text.width(after) - 1
        local query = state.query
        if bone.text.width(query) > room then query = bone.text.truncate(query, math.max(1, room)) end
        local at = bone.text.width(before .. query)
        state.clear_cols = { at + 2, at + bone.text.width(after) }
        formatted = row(before .. query .. after, "SessionCount")
      else
        local query = state.query
        while bone.text.width(query) > ctx.width - 5 do
          query = query:gsub("^[%z\1-\127\194-\244][\128-\191]*", "", 1)
        end
        formatted = row("  ⌕ " .. (query == "" and "search" or query), query == "" and "Dim" or "Accent")
      end
    elseif kind == "help" or kind == "keys" then
      formatted = footer(kind)
    elseif kind == "status" then
      formatted = row(state.page == "running" and " nothing running in the background"
        or state.loading and " loading…" or (state.query == "" and "  no sessions yet" or "  no matching chats"), "Dim")
    elseif kind == "status_clear" then
      formatted = row(ctx.focused and "  esc clears the search" or "  ✕ clear shows them all", "Dim")
    elseif kind == "chat" then
      formatted = row("  " .. (state.titles[state.items[index].chat] or "[untitled]"), "Dim")
    elseif kind == "job" or kind == "job_meta" then
      local j, active = state.items[index], index == state.selected and ctx.focused
      if kind == "job" then
        formatted = card(j.title, active and "SessionCardTitle" or "Normal",
          { " " .. ctx.spinner .. " ", "SessionStatusWorking" .. (active and "Selected" or "") })
      else
        local detail = j.detail ~= "" and ("  ·  " .. j.detail) or ""
        formatted = card("   " .. bone.util.duration(os.time() - j.started) .. detail, active and "SessionCardMeta" or "Dim")
      end
    elseif kind == "separator" then
      formatted = { { fill = "─", hl = "Dim" } }
    elseif kind == "header" then
      local r = state.items[index]
      local active = index == state.selected and ctx.focused
      local quiet = active and "SessionCardMeta" or "Dim"
      formatted = spread({ { chats.sections[r.section], active and "SessionCardTitle" or "SessionHeader" },
        { " " .. r.count, quiet } }, { { r.folded and "▸" or "▾", quiet } }, quiet)
    elseif kind == "blank" then
      formatted = row("", "Normal")
    else
      local r = state.items[index]
      local s = r.session
      local active = index == state.selected and ctx.focused
      local sel = active and "Selected" or ""
      if kind == "title" and state.renaming and state.renaming.id == s.session_id then
        local text, room = state.renaming.text, math.max(1, ctx.width - 5)
        while bone.text.width(text) > room do
          text = text:gsub("^[%z\1-\127\194-\244][\128-\191]*", "", 1)
        end
        local hl = active and "SessionCardTitle" or "Normal"
        formatted = spread({ { text, hl }, { "▏", hl } }, {}, hl)
      elseif kind == "title" then
        local status = chats.status(s.session_id, r.at)
        local quiet = r.section == 4 and not (status.state or s.session_id == current)
        local hl = active and "SessionCardTitle" or (quiet and "SessionQuiet" or "Normal")
        local right
        if status.state == "running" then
          right = { { ctx.spinner .. " " .. status.text, "SessionStatusWorking" .. sel } }
        elseif status.state == "waiting" then
          blinking = true
          right = { { "● ", (blink_on and "SessionDotWaiting" or "SessionDotOff") .. sel },
            { status.text, "SessionStatusWaiting" .. sel } }
        else
          right = { { status.text, (STATUS[status.hl] or "SessionStatusTime") .. sel } }
        end
        local title, fork = s.title or "[untitled]", nil
        local base = title:match("^↳ (.*)")
        if base then
          local room = ctx.width - 6
          for _, span in ipairs(right) do room = room - bone.text.width(span[1]) end
          fork = " (fork)"
          title = bone.text.width(base) > room - #fork and bone.text.truncate(base, math.max(1, room - #fork)) or base
        end
        formatted = spread({ { title, hl }, fork and { fork, active and "SessionCardMeta" or "SessionDim" } or nil }, right, hl)
      else
        local meta = state.stats[s.session_id]
        local hl = active and "SessionCardMeta" or "Dim"
        local icons, right = {}, {}
        if not state.renaming then
          icons = { { r.section == 1 and "★" or "☆", pin }, { "✎", start_rename } }
          if chats.archivable(r.section) then icons[#icons + 1] = { "⤓", archive }
          elseif unarchivable(r) then icons[#icons + 1] = { "⤒", archive } end
        end
        for k, a in ipairs(icons) do
          if k > 1 then right[#right + 1] = { "  ", hl } end
          right[#right + 1] = { a[1], hl }
        end
        local when = "  " .. timestamp(r.at)
        local variants
        if meta then
          local turns = count(meta.turns) .. (tonumber(meta.turns) == 1 and " turn" or " turns")
          variants = { when .. " · " .. count(meta.tokens) .. " tokens · " .. turns, when .. " · " .. turns, when }
        else
          variants = { when .. " · " .. (state.stats_loading and "usage loading…" or "usage unavailable"), when }
        end
        local room = ctx.width - 6
        for _, span in ipairs(right) do room = room - bone.text.width(span[1]) end
        local text = variants[#variants]
        for _, v in ipairs(variants) do
          if bone.text.width(v) <= room then text = v break end
        end
        formatted = spread({ { text, hl } }, right, hl)
        state.action_cols = {}
        local col = ctx.width - 2
        for k = #icons, 1, -1 do
          local w = bone.text.width(icons[k][1])
          col = col - w
          state.action_cols[k] = { col - 1, col + w, icons[k][2] }
          col = col - 2
        end
        if col < 0 then state.action_cols = {} end
      end
    end
    for _, span in ipairs(formatted) do
      if span.hl then span.hl = styles[span.hl] or span.hl
      else span[2] = styles[span[2]] or span[2] end
    end
    out[line] = formatted
    state.visible_rows[#state.visible_rows + 1] = line
  end
  state.sticky = nil
  local help_line = 6
  if (state.confirm or u) and top >= help_line and top + 2 <= #out then
    state.sticky = top + 1
    for i, kind in ipairs({ "help", "keys" }) do
      local formatted = footer(kind)
      for _, span in ipairs(formatted) do span[2] = styles[span[2]] or span[2] end
      out[top + i] = formatted
    end
  end
  if bone.ui.refresh_in then
    bone.ui.refresh_in(state.running and ((bone.ui.spinner and bone.ui.spinner.interval) or 120) or (60 - os.time() % 60) * 1000)
    if u then bone.ui.refresh_in(math.max(1, u.expires - bone.now())) end
    if blinking then
      local t = bone.now() % 1200
      bone.ui.refresh_in(t < 700 and 700 - t or 1200 - t)
    end
  end
  if #out < ctx.height then
    local padded = {}
    for i = 1, ctx.height do padded[i] = out[i] or row("", "SessionBackground") end
    return padded
  end
  return out
end

local function refresh_stats(st, p)
  chats.fetch_stats(function(stats)
    if state ~= st or not p:is_open() then return end
    st.stats_loading = false
    if stats then
      for id, v in pairs(stats) do st.stats[id] = v end
      filter()
    end
  end)
end

local function refresh_list(st, p)
  chats.fetch_list(function(all, err)
    if state ~= st or not p:is_open() then return end
    st.loading = false
    if err then
      bone.notify("cannot list sessions: " .. tostring(err), "error")
      filter()
      return
    end
    st.all = all
    filter()
  end)
end

start_rename = function()
  local r = selected_chat()
  if not r or state.renaming then return end
  state.renaming = { id = r.session.session_id, text = r.session.title or "" }
  if bone.ui.panel.focused() ~= "sessions" then panel:focus() end
end

finish_rename = function(keep)
  local ren = state.renaming
  state.renaming = nil
  if not (keep and ren) then return end
  local st, p = state, panel
  chats.rename(ren.id, ren.text, function()
    if state == st and p:is_open() then refresh_list(st, p) end
  end)
end

archive = function()
  local r = selected_chat()
  if not r or state.renaming then return end
  state.confirm = nil
  local id = r.session.session_id
  if unarchivable(r) then
    chats.unarchive(id)
  elseif chats.archivable(r.section) then
    offer_undo(id, r.session.title or "[untitled]", 5)
    chats.archive(id)
  end
end

local function ask_delete()
  local r = selected_chat()
  if not r or state.renaming then return false end
  state.confirm = { id = r.session.session_id, title = r.session.title or "[untitled]" }
  reveal()
  return true
end

local function set_query(query)
  state.query, state.selected, state.confirm = query, 1, nil
  filter(true)
  panel:scroll("top")
end

local function back()
  if state.confirm then state.confirm = nil
  elseif state.renaming then finish_rename(false)
  elseif state.query ~= "" and state.page == "chats" then set_query("")
  else leave() end
end

local function page_step()
  return math.max(1, math.floor(panel:info().height / 3))
end

local spec = {
  render = render,
  keys = {
    esc = back,
    ["ctrl+o"] = function() panel:close() end,
    tab = switch_page, ["shift+tab"] = switch_page,
    enter = function()
      if state.confirm then state.confirm = nil return end
      if state.renaming then return finish_rename(true) end
      choose(state.selected)
    end,
    ["ctrl+t"] = function() state.confirm = nil pin() end,
    f2 = function() state.confirm = nil start_rename() end,
    ["ctrl+a"] = function() archive() end,
    delete = function() ask_delete() end,
    up = function() move(-1) end, down = function() move(1) end,
    pageup = function() move(-page_step()) end,
    pagedown = function() move(page_step()) end,
    home = function() move(-#state.items) end, ["end"] = function() move(#state.items) end,
    ["ctrl+n"] = pass("ctrl+n"),
    ["ctrl+r"] = pass("ctrl+r", true),
    ["alt+m"] = pass("alt+m", true),
  },
  on_key = function(key)
    if state.confirm then
      if key == "y" then delete_confirmed() return true end
      state.confirm = nil
      if key ~= "ctrl+c" then return true end
      return false
    end
    if state.renaming then
      local text = bone.text.edit(state.renaming.text, key)
      if text then state.renaming.text = text end
      return text ~= nil
    end
    if state.page == "running" then
      if key == "x" then stop() return true end
      return false
    end
    if state.query == "" then
      if key == "u" and undo_live() then unarchive_last() return true end
      if key == "d" and state.picked and ask_delete() then return true end
    end
    local query = bone.text.edit(state.query, key)
    if not query then return false end
    set_query(query)
    return true
  end,
}

local function mount()
  local width, floating = place()
  if floating then
    local keys = {}
    for k, v in pairs(spec.keys) do keys[k] = v end
    keys.f1 = pass("f1", true)
    keys["ctrl+c"] = pass("ctrl+c")
    panel = float_view({ render = spec.render, keys = keys, on_key = spec.on_key }, width)
  else
    panel = bone.ui.panel.open({
      id = "sessions", dock = "left", full_height = true, separator = false, focus = true,
      size = width, render = spec.render, keys = spec.keys, on_key = spec.on_key,
    })
  end
end

local function fit()
  local width, floating = place()
  if state.parked then
    if not floating then
      state.parked = nil
      panel:update({ size = width })
      panel:show()
    end
  elseif floating == (panel.floating or false) then
    panel:update({ size = width })
  elseif floating and not has_keys() then
    state.parked = true
    panel:hide()
  else
    local top = panel:info().top
    panel:close()
    mount()
    panel:scroll(top)
  end
end

local function start(kept)
  state = { all = {}, items = {}, stats = {}, lines = {}, hits = {}, selected = 1, query = "", loading = true, stats_loading = true, page = "chats", pages = {}, held = {}, seq = 0, initial = (bone.chat.session() or {}).session_id }
  local st = state
  for k, v in pairs(kept or {}) do st[k] = v end
  setup_colors()
  mount()
  if kept then
    filter()
    st.initial = nil
    panel:scroll(kept.top)
  end
  local alive = { is_open = function() return state == st and panel:is_open() end }
  refresh_list(st, alive)
  refresh_stats(st, alive)
  chats.fetch_shells(function()
    if alive.is_open() then filter() end
  end)
  chats.fetch_active(function()
    if alive.is_open() then filter() end
  end)
end

function M.open()
  if panel and panel:is_open() then
    local parked = state.parked
    panel:close()
    if not parked then return end
  end
  start()
end

if not gui then
  bone.plugin.carry("bone.sessions", function()
    if not (panel and panel:is_open()) or state.parked then return end
    return { cols = screen_width(), state = {
      all = state.all, stats = state.stats, loading = state.loading, stats_loading = state.stats_loading,
      page = state.page, query = state.query, held = state.held, seq = state.seq, picked = state.picked,
      selected = state.selected, initial = key_of(state.items[state.selected]), top = panel:info().top,
    } }
  end)
  bone.on("ready", function()
    local kept = bone.plugin.carried("bone.sessions")
    if not kept then return end
    screen_cols = kept.cols
    start(kept.state)
  end)
  bone.on("resize", function(ev)
    screen_cols = ev.width
    if panel and panel:is_open() then fit() end
  end)
end

chats.watch(function(kind, ev)
  local open = panel and panel:is_open()
  if kind == "attention" or kind == "folded" then
    if state then state.filter_dirty = true end
  elseif kind == "turn" then
    if open then
      filter()
      if ev.running then refresh_list(state, panel) end
      refresh_stats(state, panel)
    end
  elseif kind == "shells" then
    if open and state.page == "running" then state.filter_dirty = true end
  elseif open then
    refresh_list(state, panel)
  end
end)

bone.on("server/reconnected", function()
  if panel and panel:is_open() and state then
    refresh_list(state, panel)
    refresh_stats(state, panel)
  end
end)

bone.on("mouse", function(ev)
  if not panel or not panel:is_open() or state.parked then return end
  local info = panel:info()
  if not info.visible then return end
  local line
  if panel.floating then
    if ev.popup ~= panel.id then return end
    if ev.action == "wheel" then
      panel:scroll(ev.button == "up" and -3 or 3)
      return true
    end
    if ev.action ~= "down" or ev.button ~= "left" then return end
    line = info.top + ev.popup_row
  else
    if state.resizing then
      if ev.action == "drag" then
        panel:update({ size = math.max(20, ev.x - info.col) })
      else
        state.resizing = nil
        state.save_width = true
      end
      return true
    end
    if ev.popup or ev.action ~= "down" or ev.button ~= "left" then return end
    state.resizing = ev.x == info.col + info.width
    if state.resizing then return true end
    if ev.panel ~= "sessions" then return end
    line = ev.panel_line
  end
  state.initial = nil
  local kind = (state.descriptors[line] or {})[1]
  local col = ev.x - info.col
  local clear = kind == "search" and state.clear_cols
  if not has_keys() then panel:focus() end
  local sticky = state.sticky and (line - state.sticky)
  if state.confirm then
    if (kind == "keys" or sticky == 1) and col < 12 then delete_confirmed() else state.confirm = nil end
    return true
  end
  if (kind == "help" or sticky == 0) and state.page == "chats" and undo_live() then
    unarchive_last()
    return true
  end
  if clear and col >= clear[1] and col <= clear[2] then
    set_query("")
    return true
  end
  if kind == "meta" then
    for _, a in ipairs(state.action_cols or {}) do
      if col >= a[1] and col <= a[2] then
        a[3]()
        return true
      end
    end
  end
  local index = state.hits[line]
  if index then
    choose(index)
  elseif kind == "tabs" or kind == "underline" then
    if (col >= 9 and "running" or "chats") ~= state.page then switch_page() end
  end
  return true
end)

return M
