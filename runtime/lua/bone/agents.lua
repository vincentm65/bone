local M = {}

local agents, by_call, versions = {}, {}, {}

function M.call_summary(call, cwd)
  local a = call.arguments
  if type(a) == "string" then
    local ok, v = pcall(bone.json.decode, a)
    a = ok and v or nil
  end
  a = type(a) == "table" and a or {}
  for _, k in ipairs({ "path", "command", "pattern", "query", "url", "task", "prompt" }) do
    if type(a[k]) == "string" and a[k] ~= "" then
      local v = a[k]:gsub("%s+", " ")
      local prefix = (cwd or ""):gsub("/$", "") .. "/"
      if #prefix > 1 and v:sub(1, #prefix) == prefix then
        v = v:sub(#prefix + 1)
      end
      return call.name .. " " .. v
    end
  end
  return call.name
end

local function count(a, turn_id, seen, reported)
  if not a.turns then a.turns, a.base_tokens = {}, a.tokens or 0 end
  local key = tostring(turn_id or "?")
  local t = a.turns[key] or { seen = 0, reported = 0 }
  a.turns[key] = t
  t.seen = t.seen + (seen or 0)
  t.reported = math.max(t.reported, reported or 0)
  local n = a.base_tokens or 0
  for _, x in pairs(a.turns) do
    n = n + math.max(x.seen, x.reported)
  end
  a.tokens = n
end

local function apply_active(a, active)
  if type(active) ~= "table" then return end
  a.first_turn = a.first_turn or active.turn_id
  a.status = "running"
  a.finished_at = nil
  a.started_at = active.started_at or a.started_at or bone.now()
  a.step = active.step or a.step
  if active.call then
    a.detail = M.call_summary(active.call, a.cwd)
  elseif active.step then
    a.detail = active.step
  end
  if (tonumber(active.tokens) or 0) > 0 then
    count(a, active.turn_id, 0, tonumber(active.tokens))
  end
end

function M.add(info, stale)
  local o = info.owner
  if not o then
    return nil
  end
  local a = agents[info.session_id]
  if not a then
    a = {
      key = "agent:" .. info.session_id,
      id = info.session_id,
      name = o.name or "agent",
      title = (info.title or "sub-agent"):gsub("%s+", " "):match("^ ?(.-) ?$"),
      parent = o.session_id,
      cwd = info.cwd,
      tokens = 0,
      turns = {},
    }
    agents[info.session_id] = a
    if o.call_id then
      by_call[o.call_id] = info.session_id
    end
  elseif info.title then
    a.title = info.title:gsub("%s+", " "):match("^ ?(.-) ?$")
  end
  if not stale and info.active then
    apply_active(a, info.active)
  end
  return a
end

function M.get(id)
  return agents[id or ""]
end

function M.for_call(call_id)
  return agents[by_call[call_id or ""] or ""]
end

function M.top(id)
  while agents[id] do
    id = agents[id].parent
  end
  return id
end

function M.list(top)
  local out = {}
  for id, a in pairs(agents) do
    if top == nil or (a.started_at and M.top(id) == top) then
      out[#out + 1] = a
    end
  end
  return out
end

function M.spend(top)
  local n = 0
  for _, a in ipairs(M.list(top)) do
    n = n + a.tokens + (a.extra_tokens or 0)
  end
  return n
end

bone.on("session/created", function(info)
  local a = M.add(info)
  if a then a.first_turn = 0 end
end)

local function redraw()
  if bone.chat and bone.chat.redraw then bone.chat.redraw() end
  if bone.gui and bone.gui.invalidate then bone.gui.invalidate() end
end

local listed
local reports_active = false
local syncing, sync_waiters = false, {}

local function agent_key(a)
  if not a then return nil end
  return (a.title or "") .. "\0" .. (a.status or "") .. "\0" .. (a.detail or "") .. "\0"
    .. (a.step or "") .. "\0" .. tostring(a.tokens) .. "\0" .. tostring(a.started_at) .. "\0"
    .. tostring(a.finished_at)
end

function M.hydrate(list, before)
  local seen, dirty = {}, false
  for _, s in ipairs(list or {}) do
    if s.active then reports_active = true end
  end
  for _, s in ipairs(list or {}) do
    if s.owner then
      seen[s.session_id] = true
      local stale = before ~= nil and versions[s.session_id] ~= before[s.session_id]
      local was = agent_key(agents[s.session_id])
      local a = M.add(s, stale)
      if a and reports_active and not stale and not s.active and a.status == "running" then
        a.status, a.finished_at, a.detail = "done", a.finished_at or bone.now(), "done"
      end
      if was ~= agent_key(a) then dirty = true end
    end
  end
  for id, a in pairs(agents) do
    if not seen[id] and (before == nil or versions[id] == before[id]) then
      if a.status == "running" then
        a.status, a.finished_at, a.detail = "done", a.finished_at or bone.now(), "done"
        dirty = true
      end
    end
  end
  if dirty then redraw() end
end

function M.reports_active()
  return reports_active
end

function M.sync(done)
  if done then sync_waiters[#sync_waiters + 1] = done end
  if syncing then return end
  syncing = true
  local before = {}
  for id, v in pairs(versions) do before[id] = v end
  bone.request("session/list", {}, function(list, err)
    syncing = false
    local waiters = sync_waiters
    sync_waiters = {}
    if not err and list then
      listed = true
      M.hydrate(list, before)
    end
    for _, fn in ipairs(waiters) do fn(list, err) end
  end)
end

function M.lookup(call_id)
  local a = M.for_call(call_id)
  if a or listed then return a end
  M.sync()
end

function M.call_state(item)
  local a = M.lookup(item.id)
  if not item.done or (a and a.status == "running") then return a, "running" end
  if item.is_error or (a and (a.status == "failed" or a.status == "cancelled")) then return a, "failed" end
  return a, "done"
end

bone.on("turn/started", function(ev)
  if ev.started_at then reports_active = true end
  if ev.session_id then
    versions[ev.session_id] = (versions[ev.session_id] or 0) + 1
  end
  local a = agents[ev.session_id]
  if a then a.first_turn = a.first_turn or ev.turn_id end
  if a and a.status ~= "running" then
    a.status, a.finished_at, a.started_at, a.detail, a.step = "running", nil, ev.started_at or bone.now(), nil, nil
    redraw()
  end
end)

bone.on("tool/started", function(ev)
  if ev.session_id then
    versions[ev.session_id] = (versions[ev.session_id] or 0) + 1
  end
  local a = agents[ev.session_id]
  if a and ev.call then
    if ev.call.name then a.step = ev.call.name end
    a.detail = M.call_summary(ev.call, a.cwd)
  end
end)

bone.on("message/delta", function(ev)
  local a = agents[ev.session_id]
  if a then
    a.detail = ev.kind == "reasoning" and "thinking" or "writing"
    a.step = a.detail
  end
end)

bone.on("message/completed", function(ev)
  local a, u = agents[ev.session_id], ev.usage
  if a and u then
    count(a, ev.turn_id, (u.input_tokens or 0) + (u.output_tokens or 0), 0)
  end
end)

bone.on("turn/finished", function(ev)
  if ev.session_id then
    versions[ev.session_id] = (versions[ev.session_id] or 0) + 1
  end
  local a = agents[ev.session_id]
  if not a then
    return
  end
  local o = ev.outcome or {}
  a.status = ({ completed = "done", cancelled = "cancelled" })[o.status] or "failed"
  local t = ev.timing
  if type(t) == "table" and t.started_at and t.duration_ms then
    a.started_at = a.started_at or t.started_at
    a.finished_at = t.started_at + t.duration_ms
  else
    a.finished_at = bone.now()
  end
  a.detail = o.status == "completed" and "done" or o.message or a.status
  redraw()
end)

local reports = {}

function M.report(a)
  if not a or a.status == "running" then return nil end
  local key = tostring(a.finished_at or "")
  local r = reports[a.id]
  if r and (r.key == key or r.loading == key) then return r.text end
  reports[a.id] = { loading = key, text = r and r.text }
  bone.request("session/messages", { session_id = a.id, tail = 4 }, function(res)
    local text = ""
    local messages = res and res.messages or {}
    for i = #messages, 1, -1 do
      local m = messages[i]
      if m.role == "user" then break end
      if m.role == "assistant" and type(m.content) == "string" and m.content:match("%S") then
        text = m.content
        break
      end
    end
    local turn
    for n, t in pairs(res and res.turn_times or {}) do
      n = tonumber(n)
      if n and (not turn or n > turn) and type(t) == "table" and t.duration_ms then
        turn, a.took_ms = n, t.duration_ms
      end
    end
    reports[a.id] = { key = key, text = text }
    redraw()
  end)
  return r and r.text
end

for _, event in ipairs({ "session/compacted", "session/compact_failed", "turn/finished" }) do
  bone.on(event, function(ev)
    local a = agents[ev.session_id]
    if not a or not a.first_turn then return end
    bone.request("store/query", {
      sql = "SELECT coalesce(sum(input_tokens + output_tokens), 0) FROM usage WHERE session_id = ?1 AND source <> 'turn' AND rowid >= (SELECT min(rowid) FROM usage WHERE session_id = ?1 AND turn_id >= ?2)",
      params = { a.id, a.first_turn },
    }, function(res)
      local row = res and res.rows and res.rows[1]
      if row and agents[a.id] == a then
        a.extra_tokens = math.max(a.extra_tokens or 0, tonumber(row[1]) or 0)
      end
    end)
  end)
end

bone.on("session/deleted", function(ev)
  for call, id in pairs(by_call) do
    if id == ev.session_id then by_call[call] = nil end
  end
  agents[ev.session_id] = nil
  reports[ev.session_id] = nil
end)

local carried = bone.plugin and bone.plugin.carried and bone.plugin.carried("bone.agents")
if type(carried) == "table" then
  for id, a in pairs(carried.agents or {}) do
    if type(a) == "table" and a.id then
      agents[id] = a
    end
  end
  for call, id in pairs(carried.by_call or {}) do
    by_call[call] = id
  end
end
if bone.plugin and bone.plugin.carry then
  bone.plugin.carry("bone.agents", function()
    return { agents = agents, by_call = by_call }
  end)
end

bone.on("server/reconnected", function()
  listed = false
  M.sync()
end)
M.sync()

return M
