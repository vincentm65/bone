local M = {}

local agents = require("bone.agents")
M.live, M.touched, M.versions, M.shells = {}, {}, {}, {}
M.asks = {}
M.unread = {}
M.failed = {}
M.started = {}

bone.hl.set("SessionWaiting", { link = "WarningMsg", default = true })
bone.hl.set("SessionUnread", { link = "Accent", default = true })
bone.hl.set("SessionRunning", { link = "ToolRunning", default = true })
bone.hl.set("SessionWorking", { link = "Accent", default = true })
bone.hl.set("SessionDone", { link = "Success", default = true })
bone.hl.set("SessionFailed", { link = "ErrorMsg", default = true })

M.pinned, M.archived = {}, {}
local function note(s)
  M.pinned[s.session_id], M.archived[s.session_id] = s.pinned or nil, s.archived or nil
end

local watchers = {}

function M.watch(fn)
  watchers[#watchers + 1] = fn
  return function()
    for i, w in ipairs(watchers) do
      if w == fn then table.remove(watchers, i) return end
    end
  end
end

local function changed(kind, ev)
  for _, fn in ipairs(watchers) do fn(kind, ev) end
end

function M.recent_window()
  return math.max(0, tonumber(bone.ui.sessions_archive_after)
    or tonumber(bone.ui.sessions_recent_seconds) or 3600)
end

function M.recent_label()
  local seconds = M.recent_window()
  if seconds >= 86400 then return string.format("%gd", seconds / 86400) end
  if seconds >= 3600 then return string.format("%gh", seconds / 3600) end
  if seconds >= 60 then return string.format("%gm", seconds / 60) end
  return string.format("%gs", seconds)
end

function M.count(n)
  n = tonumber(n) or 0
  if n >= 1000000 then return string.format("%.1fM", n / 1000000) end
  if n >= 1000 then return string.format("%.1fk", n / 1000) end
  return tostring(n)
end

function M.timestamp(at)
  if at <= 0 then return "" end
  local age = math.max(0, os.time() - at)
  if age < 60 then return "now" end
  if age < 3600 then return math.floor(age / 60) .. "m ago" end
  if age < 86400 then return math.floor(age / 3600) .. "h ago" end
  if age < 7 * 86400 then return math.floor(age / 86400) .. "d ago" end
  return os.date(os.date("%Y", at) == os.date("%Y") and "%b %d" or "%b %d %Y", at)
end

function M.ago(at)
  at = at or 0
  if at <= 0 then return "" end
  local age = math.max(0, os.time() - at)
  if age < 60 then return "now" end
  if age < 3600 then return math.floor(age / 60) .. "m" end
  if age < 86400 then return math.floor(age / 3600) .. "h" end
  if age < 7 * 86400 then return math.floor(age / 86400) .. "d" end
  if age < 30 * 86400 then return math.floor(age / (7 * 86400)) .. "w" end
  if age < 365 * 86400 then return math.floor(age / (30 * 86400)) .. "mo" end
  return math.floor(age / (365 * 86400)) .. "y"
end

function M.clock(seconds)
  seconds = math.max(0, math.floor(seconds or 0))
  local h, m, s = math.floor(seconds / 3600), math.floor(seconds % 3600 / 60), seconds % 60
  if h > 0 then return ("%d:%02d:%02d"):format(h, m, s) end
  return ("%d:%02d"):format(m, s)
end

function M.elapsed(seconds)
  seconds = math.max(0, seconds or 0)
  if seconds < 60 then return "" end
  if seconds < 3600 then return math.floor(seconds / 60) .. "m" end
  local h, m = math.floor(seconds / 3600), math.floor(seconds % 3600 / 60)
  return m > 0 and (h .. "h " .. m .. "m") or (h .. "h")
end

function M.activity(s, stats)
  local meta = stats and stats[s.session_id]
  return math.max(M.touched[s.session_id] or 0, meta and meta.at or s.created_at or 0)
end

function M.archive(id)
  id = id or (bone.chat.session() or {}).session_id
  if id then bone.request("session/set", { session_id = id, archived = true }) end
end

function M.unarchive(id)
  id = id or (bone.chat.session() or {}).session_id
  if id then bone.request("session/set", { session_id = id, archived = false }) end
end

function M.delete(id, title, done)
  bone.request("session/delete", { session_id = id }, function(_, err)
    if err then
      return bone.notify("Not deleted: " .. tostring(err) .. " · stop its turn, then delete again", "error")
    end
    if done then done() end
    bone.notify("Deleted “" .. bone.text.truncate(title or "untitled", 40) .. "”")
  end)
end

function M.archivable(n)
  return n == 2 or n == 3
end

function M.folder(cwd)
  return (cwd or ""):gsub("/+$", ""):match("([^/]+)$") or "~"
end

function M.rename(id, title, done)
  title = (title or ""):gsub("^%s+", ""):gsub("%s+$", "")
  if title == "" then return end
  bone.request("session/set", { session_id = id, title = title }, function(_, err)
    if err then bone.notify("rename: " .. tostring(err), "error") end
    if done then done() end
  end)
end

function M.pin(id, on)
  if id then bone.request("session/set", { session_id = id, pinned = on and true or false }) end
end

function M.toggle_pin(id)
  M.pin(id, not M.pinned[id])
end

M.sections = { "Pinned", "Active", "Running", "Archived" }

local FOLDED = { [4] = true }

function M.is_folded(n)
  local on = (bone.settings.get("chats.folded") or {})[tostring(n)]
  if on == nil then return FOLDED[n] or false end
  return on == true
end

function M.toggle_folded(n)
  local folded = bone.settings.get("chats.folded") or {}
  folded[tostring(n)] = not M.is_folded(n)
  bone.settings.set("chats.folded", folded)
end

function M.section(id, at)
  if M.pinned[id] then return 1 end
  if M.waiting(id) then return 2 end
  if M.busy(id) then return 3 end
  if not M.archived[id] and at >= os.time() - M.recent_window() then return 2 end
  return 4
end

function M.busy(id)
  if M.live[id] then return true end
  for _, a in ipairs(agents.list()) do
    if M.live[a.id] and a.id ~= id and agents.top(a.id) == id then return true end
  end
  return false
end

function M.since(id)
  local t = M.live[id] and M.started[id] or nil
  for _, a in ipairs(agents.list()) do
    if a.id ~= id and M.live[a.id] and agents.top(a.id) == id then
      local s = M.started[a.id] or (a.started_at and math.floor(a.started_at / 1000))
      if s and (not t or s < t) then t = s end
    end
  end
  return t
end

function M.note_running()
  local found = false
  for _, s in ipairs(bone.chat.sessions()) do
    if s.session_id and s.running and not M.live[s.session_id] then
      M.live[s.session_id] = true
      M.started[s.session_id] = (s.started_at and math.floor(s.started_at / 1000))
        or M.started[s.session_id] or os.time()
      found = true
    end
  end
  return found
end

function M.jobs()
  local out = {}
  for _, p in pairs(M.shells) do
    out[#out + 1] = { key = "shell:" .. p.id, shell = p, session_id = p.session_id,
      title = "$ " .. (p.command or p.id), detail = p.tail or "", started = math.floor((p.started_at_ms or 0) / 1000) }
  end
  for _, a in ipairs(agents.list()) do
    local id = a.id
    if M.live[id] then
      local started = (a.started_at and math.floor(a.started_at / 1000))
        or M.started[id] or M.touched[id] or os.time()
      M.touched[id] = M.touched[id] or started
      out[#out + 1] = { key = "agent:" .. id, session_id = id, title = a.name .. " · " .. (a.title or "sub-agent"),
        detail = a.detail or a.step or "running", started = started }
    end
  end
  for _, j in ipairs(out) do j.chat = agents.top(j.session_id) end
  table.sort(out, function(a, b)
    if a.chat ~= b.chat then return a.chat < b.chat end
    if a.started ~= b.started then return a.started < b.started end
    return a.key < b.key
  end)
  return out
end

function M.grouped(all, query, stats)
  local items, groups, activities, sizes = {}, {}, {}, { 0, 0, 0, 0 }
  local running = false
  query = (query or ""):lower()
  for _, s in ipairs(all) do
    local title = (s.title and s.title ~= "" and s.title) or "[untitled]"
    if (title .. "\n" .. M.folder(s.cwd)):lower():find(query, 1, true) then
      local sid, at = s.session_id, M.activity(s, stats)
      local g = M.section(sid, at)
      groups[sid], activities[sid] = g, at
      sizes[g] = sizes[g] + 1
      running = running or M.busy(sid)
      items[#items + 1] = s
    end
  end
  table.sort(items, function(a, b)
    local ag, bg = groups[a.session_id], groups[b.session_id]
    if ag ~= bg then return ag < bg end
    local aa, ba = activities[a.session_id], activities[b.session_id]
    if aa ~= ba then return aa > ba end
    return a.session_id < b.session_id
  end)
  return { items = items, groups = groups, activities = activities, sizes = sizes, running = running }
end

function M.fetch_list(done)
  local before = {}
  for id, version in pairs(M.versions) do before[id] = version end
  agents.sync(function(list, err)
    if err then return done(nil, err) end
    local all, active, active_started = {}, {}, {}
    for _, s in ipairs(list or {}) do
      note(s)
      if type(s.active) == "table" then
        active[s.session_id] = true
        if s.active.started_at then
          active_started[s.session_id] = math.floor(s.active.started_at / 1000)
        end
      end
      if not s.owner then
        all[#all + 1] = s
      end
    end
    if agents.reports_active() then
      for id in pairs(M.live) do
        if M.versions[id] == before[id] then
          M.live[id] = active[id]
          if not active[id] then M.started[id] = nil end
        end
      end
    end
    for id in pairs(active) do
      if M.versions[id] == before[id] then
        M.live[id] = true
        M.started[id] = active_started[id] or M.started[id] or os.time()
      end
    end
    done(all)
  end)
end

function M.fetch_stats(done)
  bone.request("store/query", { sql = [[
    SELECT s.id, s.updated_at, coalesce(u.tokens, 0), coalesce(m.turns, 0),
           (SELECT model FROM usage WHERE session_id = s.id ORDER BY at DESC, rowid DESC LIMIT 1)
    FROM sessions s
    LEFT JOIN (SELECT coalesce(a.root, a.id) AS chat, sum(input_tokens + output_tokens) AS tokens
               FROM usage JOIN sessions a ON a.id = usage.session_id GROUP BY chat) u ON u.chat = s.id
    LEFT JOIN (SELECT session_id, count(*) AS turns FROM messages
               WHERE role = 'user' GROUP BY session_id) m ON m.session_id = s.id
  ]] }, function(res, err)
    if err or not res then return done(nil) end
    local stats = {}
    for _, r in ipairs(res.rows or {}) do
      stats[r[1]] = { at = r[2], tokens = r[3], turns = r[4], model = r[5] }
    end
    done(stats)
  end)
end

function M.fetch_shells(done)
  bone.request("processes/list", {}, function(res, err)
    if err or not res then return end
    M.shells = {}
    for _, proc in ipairs(res.processes or {}) do
      if proc.running and proc.terminal then M.shells[proc.id] = proc end
    end
    done()
  end)
end

function M.fetch_active(done)
  local before = {}
  for id, version in pairs(M.versions) do before[id] = version end
  bone.request("session/active", {}, function(ids, err)
    if err then return end
    local active = {}
    for _, id in ipairs(ids or {}) do active[id] = true end
    for id in pairs(M.live) do
      if M.versions[id] == before[id] then M.live[id] = active[id] end
    end
    for id in pairs(active) do
      if M.versions[id] == before[id] then
        M.live[id] = true
        local a = agents.get(id)
        M.started[id] = (a and a.started_at and math.floor(a.started_at / 1000))
          or M.started[id] or os.time()
      end
    end
    done()
  end)
end

function M.stop(j)
  if j.shell then
    bone.request("process/cancel", { session_id = j.session_id, id = j.shell.id })
  else
    bone.request("turn/cancel", { session_id = j.session_id })
  end
end

local function on_screen()
  return (bone.chat.session() or {}).session_id
end

function M.waiting(id)
  for _, chat in pairs(M.asks) do
    if id == nil or chat == id then return true end
  end
  return false
end

function M.state(id)
  if not id then return nil end
  if M.waiting(id) then return "waiting" end
  if M.busy(id) then return "running" end
  if id ~= on_screen() then
    if M.failed[id] then return "failed" end
    if M.unread[id] then return "unread" end
  end
  return nil
end

local WORDS = {
  waiting = { "Waiting", "SessionWaiting" },
  failed = { "Failed", "SessionFailed" },
  unread = { "Done", "SessionDone" },
}

function M.status(id, at)
  local state = M.state(id)
  if state == "running" then
    local since = M.since(id)
    local t = since and M.clock(os.time() - since) or "Working"
    return { state = state, hl = "SessionWorking", text = t }
  end
  local word = WORDS[state]
  if word then return { state = state, text = word[1], hl = word[2] } end
  return { text = M.ago(at), hl = "Dim" }
end

function M.list(all, query, stats, keep)
  local g = M.grouped(all, query, stats)
  local current, searching = on_screen(), (query or "") ~= ""
  local rows, head = {}, nil
  for _, s in ipairs(g.items) do
    if not keep or keep(s) then
      local id = s.session_id
      local section = g.groups[id] or 4
      if not head or head.section ~= section then
        head = { kind = "header", section = section, count = 0,
          folded = not searching and M.is_folded(section) }
        rows[#rows + 1] = head
      end
      head.count = head.count + 1
      if not head.folded or id == current then
        rows[#rows + 1] = { kind = "chat", session = s, section = section, at = g.activities[id] or 0 }
      end
    end
  end
  return rows, g
end

function M.elsewhere()
  local current, seen, out = on_screen(), {}, { waiting = 0, unread = 0 }
  for _, chat in pairs(M.asks) do
    if chat and chat ~= current and not seen[chat] then
      seen[chat] = true
      out.waiting = out.waiting + 1
    end
  end
  for id in pairs(M.unread) do
    if id ~= current and not seen[id] and not M.busy(id) then out.unread = out.unread + 1 end
  end
  return out
end

function M.seen(id)
  if id and (M.unread[id] or M.failed[id]) then
    M.unread[id], M.failed[id] = nil, nil
    changed("attention", { session_id = id })
  end
end

local function chat_of(ev)
  return ev.session_id and agents.top(ev.session_id) or false
end

local answered, fresh = {}, {}

local function fetch_asks()
  answered, fresh = {}, {}
  bone.request("ask/list", {}, function(list, err)
    if err then return end
    local asks = {}
    for _, ev in ipairs(list or {}) do
      if type(ev) == "table" and ev.ask_id ~= nil and not answered[ev.ask_id] then
        asks[ev.ask_id] = chat_of(ev)
      end
    end
    for ask_id in pairs(fresh) do asks[ask_id] = M.asks[ask_id] end
    M.asks = asks
    changed("attention", {})
  end)
end

bone.on("ask/requested", function(ev)
  if type(ev) ~= "table" or ev.ask_id == nil or answered[ev.ask_id] then return end
  M.asks[ev.ask_id], fresh[ev.ask_id] = chat_of(ev), true
  changed("attention", ev)
end)
bone.on("ask/resolved", function(ev)
  if type(ev) ~= "table" or ev.ask_id == nil then return end
  answered[ev.ask_id], fresh[ev.ask_id] = true, nil
  M.asks[ev.ask_id] = nil
  changed("attention", ev)
end)
local function hydrate()
  fetch_asks()
  M.fetch_list(function(list)
    if list then changed("turn", {}) end
  end)
  M.fetch_shells(function()
    changed("shells", {})
  end)
end

bone.on("server/reconnected", hydrate)
bone.on("chat/shown", function(ev) M.seen(ev and ev.session_id) end)
hydrate()

local function turn_changed(ev, running)
  local id = ev.session_id
  if not id then return end
  M.versions[id] = (M.versions[id] or 0) + 1
  M.live[id], M.touched[id] = running, os.time()
  M.started[id] = running and ((ev.started_at and math.floor(ev.started_at / 1000)) or os.time()) or nil
  if running then M.failed[id] = nil end
  if not running and id ~= on_screen() and not agents.get(id) then
    M.unread[id] = true
    local outcome = type(ev.outcome) == "table" and ev.outcome.status
    M.failed[id] = outcome == "failed" or nil
  end
  changed("turn", { session_id = id, running = running })
end
bone.on("turn/started", function(ev) turn_changed(ev, true) end)
bone.on("turn/finished", function(ev) turn_changed(ev, false) end)
bone.on("session/created", function(ev) changed("created", ev) end)
bone.on("process/changed", function(ev)
  local proc = ev.process or {}
  if proc.running and proc.terminal then
    M.shells[proc.id] = proc
  elseif not M.shells[proc.id] then
    return
  else
    M.shells[proc.id] = nil
  end
  changed("shells", ev)
end)
bone.on("session/updated", function(ev) changed("updated", ev) end)
bone.on("session/changed", function(ev)
  note(ev)
  changed("updated", ev)
end)
bone.on("settings/changed", function(ev)
  if ev.path == "chats.folded" then changed("folded", {}) end
end)
bone.on("session/deleted", function(ev)
  M.live[ev.session_id], M.touched[ev.session_id] = nil, nil
  M.unread[ev.session_id], M.failed[ev.session_id], M.started[ev.session_id] = nil, nil, nil
  for ask_id, chat in pairs(M.asks) do
    if chat == ev.session_id then M.asks[ask_id] = nil end
  end
  for id, proc in pairs(M.shells) do
    if proc.session_id == ev.session_id then M.shells[id] = nil end
  end
  changed("deleted", ev)
end)

return M
