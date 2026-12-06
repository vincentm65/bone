-- Sub-agents: sessions started by another session's tool call (an owner).
-- One record per agent, kept from the core's events for the tray, the
-- sidebar, the statusline and the chat:
--   { key, id, name, title, parent, cwd, status, detail, step, tokens,
--     started_at, finished_at (ms; nil for agents only seen in a list) }
-- `tokens` is worked out from `turns` (see count).
local M = {}

-- session id -> agent; tool call id -> session id; session id -> live event version.
local agents, by_call, versions = {}, {}, {}

-- "read_file src/main.rs", "shell cargo test", …; paths under `cwd` are
-- shown relative to it.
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

-- Agent `a`'s tokens, turn by turn, from two sources: what its
-- message/completed events added up, and the most the core reported for
-- the live turn (SessionInfo.active.tokens). A session list can count a
-- reply before that reply's event arrives, and a UI that started mid-turn
-- missed earlier events, so each turn takes the larger, never the sum.
local function count(a, turn_id, seen, reported)
  -- A record carried from before turns were kept: its count so far stays.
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

-- Learn an agent from its session info; a no-op without an owner.
-- `stale`: a live event arrived after the request this info came from.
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
      -- A sub-agent's title is its whole task, often many lines; every view
      -- draws it as one line.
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

--- The agent a tool call started, or nil.
function M.for_call(call_id)
  return agents[by_call[call_id or ""] or ""]
end

--- The top-level session `id` works for (itself when it is not an agent).
function M.top(id)
  while agents[id] do
    id = agents[id].parent
  end
  return id
end

--- Agents started this run working for top-level session `top`; without
--- `top`, every agent known, including ones only seen in a session list.
function M.list(top)
  local out = {}
  for id, a in pairs(agents) do
    if top == nil or (a.started_at and M.top(id) == top) then
      out[#out + 1] = a
    end
  end
  return out
end

--- Tokens (input + output) those agents spent this run.
function M.spend(top)
  local n = 0
  for _, a in ipairs(M.list(top)) do
    n = n + a.tokens + (a.extra_tokens or 0)
  end
  return n
end

-- Known at creation, but listed as running only once a turn starts: a
-- child whose start failed would otherwise show as running forever.
bone.on("session/created", function(info)
  local a = M.add(info)
  if a then a.first_turn = 0 end
end)

-- An agent works on after the call that started it returns: its row in the
-- chat reads this record, so a turn starting or ending draws the chat again.
local function redraw()
  if bone.chat and bone.chat.redraw then bone.chat.redraw() end
  if bone.gui and bone.gui.invalidate then bone.gui.invalidate() end
end

local listed -- the core's sessions were asked for once
-- The core reports a session's live turn (SessionInfo.active): seen in a
-- list or in turn/started's start time, which came with it.
local reports_active = false
local syncing, sync_waiters = false, {}

--- Hydrate agents from a `session/list` response; `before` (if given) is a
--- snapshot of `versions` taken before the request was sent.
function M.hydrate(list, before)
  local seen = {}
  for _, s in ipairs(list or {}) do
    if s.active then reports_active = true end
  end
  for _, s in ipairs(list or {}) do
    if s.owner then
      seen[s.session_id] = true
      local stale = before ~= nil and versions[s.session_id] ~= before[s.session_id]
      local a = M.add(s, stale)
      -- A core that never reports `active` (built before it) says nothing
      -- about whether an agent still works: only its turn/finished does.
      if a and reports_active and not stale and not s.active and a.status == "running" then
        a.status, a.finished_at, a.detail = "done", a.finished_at or bone.now(), "done"
      end
    end
  end
  for id, a in pairs(agents) do
    if not seen[id] and (before == nil or versions[id] == before[id]) then
      if a.status == "running" then
        a.status, a.finished_at, a.detail = "done", a.finished_at or bone.now(), "done"
      end
    end
  end
  redraw()
end

--- Whether the core reports a session's live turn (SessionInfo.active): a
--- session listed without it is idle only then.
function M.reports_active()
  return reports_active
end

--- Ask the core for its sessions and hydrate running sub-agents; concurrent
--- callers share one in-flight request.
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

--- The agent a tool call started, like for_call; one from before a restart
--- or a reload is not known yet, so the first miss asks the core for its
--- sessions and draws the chat again when they arrive.
function M.lookup(call_id)
  local a = M.for_call(call_id)
  if a or listed then return a end
  M.sync()
end

--- How sub-agent call `item` stands: its agent's state once the agent is
--- known (it works on after the call returns), else the call's own.
--- Returns the agent (or nil) and "running", "failed" or "done".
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

-- step: a word for what it does now (a tool's name, thinking, writing), for
-- one-line rows; the tray's detail says more.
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
  -- A step label, not the streamed text: the row changes per step, not per token.
  if a then
    a.detail = ev.kind == "reasoning" and "thinking" or "writing"
    a.step = a.detail
  end
end)

-- What each model call cost, summed over the agent's turns.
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

-- Each agent's last answer: { key, text } once fetched, keyed by when its
-- turn finished so a later turn fetches again.
local reports = {}

--- Agent `a`'s report: the last answer it wrote, or nil while it works or
--- the answer loads (the chat is drawn again when it arrives). The same
--- fetch sets a.took_ms, how long its last turn ran, for agents from before
--- a restart (no clock of this run).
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

-- Non-turn calls inherit the active turn_id, even pre-response compaction.
-- Its first usage row bounds resumed history and later idle (turn_id=0) calls.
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

-- Keep finished and running agent records across Lua reloads without flicker,
-- then reconcile with the daemon's live state.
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
