local M = {}

local agents = require("bone.agents")
local cleared = {}
local carried = bone.plugin and bone.plugin.carried and bone.plugin.carried("bone.background.cleared")
if type(carried) == "table" then
  for k, v in pairs(carried) do
    if v then cleared[k] = true end
  end
end
if bone.plugin and bone.plugin.carry then
  bone.plugin.carry("bone.background.cleared", function() return cleared end)
end
local editing

M.PAGES = { { "queue", "Queue" }, { "agents", "Agents" }, { "shells", "Shells" } }

M.GLYPH = {
  done = { "✓", "ShellProgram" },
  failed = { "✗", "ToolError" },
  cancelled = { "⊘", "Dim" },
  timeout = { "⏱", "ToolError" },
  steer = { "↳", "Accent" },
  next = { "◦", "Dim" },
}

function M.duration(ms)
  local s = math.max(0, math.floor((ms or 0) / 1000))
  if s < 60 then
    return s .. "s"
  elseif s < 3600 then
    return string.format("%dm%02ds", math.floor(s / 60), s % 60)
  end
  return string.format("%dh%02dm", math.floor(s / 3600), math.floor(s / 60) % 60)
end

local function last_line(text)
  local last
  for line in (text or ""):gmatch("[^\r\n]+") do
    if line:match("%S") then
      last = line
    end
  end
  return last and (last:gsub("^%s+", ""):gsub("%s+", " ")) or nil
end

function M.root()
  local s = bone.chat.session()
  if not s then
    return nil
  end
  return agents.top(s.owner and s.owner.session_id or s.session_id)
end

local function by_start(a, b)
  return (a.started_at or 0) < (b.started_at or 0)
end

local function agent_rows(top)
  local out = {}
  for _, a in ipairs(agents.list(top)) do
    if not cleared[a.key] then
      out[#out + 1] = a
    end
  end
  table.sort(out, by_start)
  return out
end

local PROCESS_STATUS = { cancelled = "cancelled", timed_out = "timeout", failed = "failed" }

local function shell_rows()
  local out = {}
  for _, p in ipairs(bone.processes.list()) do
    if p.terminal and not cleared["shell:" .. p.id] then
      local status = "running"
      if not p.running then
        status = PROCESS_STATUS[p.state] or (p.code == 0 and "done" or "failed")
      end
      local detail = p.tail or last_line(p.output)
      if status ~= "running" and status ~= "done" then
        detail = p.error or (p.code and ("exit " .. p.code)) or (p.signal and ("signal " .. p.signal)) or detail
      elseif status == "done" then
        detail = "exit 0"
      end
      out[#out + 1] = {
        key = "shell:" .. p.id,
        id = p.id,
        title = "$ " .. (p.command or p.id):gsub("%s+", " "),
        detail = detail,
        status = status,
        started_at = p.started_at_ms,
        finished_at = p.finished_at_ms,
      }
    end
  end
  table.sort(out, by_start)
  return out
end

local function queue_rows()
  local s = bone.chat.session()
  local rows = bone.chat.items({ kind = "queued" })
  local gui = require("bone.keylabel").is_gui()
  local steer = gui and "joins this turn" or "steers this turn"
  local after = gui and "next turn" or "runs next"
  for _, q in ipairs(rows) do
    q.key = s.session_id .. ":" .. q.key
    q.status, q.time, q.title = q.mode, "", q.text:gsub("%s+", " ")
    q.detail = s.queue_paused and "paused · r resume" or (q.mode == "steer" and steer or after)
  end
  return rows
end

function M.rows(page)
  if page == "queue" then
    return queue_rows()
  elseif page == "shells" then
    return shell_rows()
  end
  local top = M.root()
  return top and agent_rows(top) or {}
end

function M.running(rows)
  local n = 0
  for _, r in ipairs(rows) do
    if r.status == "running" then
      n = n + 1
    end
  end
  return n
end

function M.filled()
  local out = {}
  for _, pg in ipairs(M.PAGES) do
    if #M.rows(pg[1]) > 0 then
      out[#out + 1] = pg[1]
    end
  end
  return out
end

function M.back()
  local s = bone.chat.session()
  if s and s.owner and s.owner.session_id then
    bone.api.open_session(s.owner.session_id)
    return true
  end
  return false
end

function M.back_label()
  local s = bone.chat.session()
  local parent = s and s.owner and s.owner.session_id
  if not parent then
    return nil
  end
  return "‹ " .. (agents.get(parent) and agents.get(parent).name or "main")
end

function M.queue(method, params, after)
  local s = bone.chat.session()
  params.session_id = params.session_id or (s and s.session_id)
  if not params.session_id then
    return
  end
  bone.request("queue/" .. method, params, function(_, err)
    if err then
      bone.notify(tostring(err), "error")
    elseif after then
      after(params.session_id)
    end
  end)
end

function M.edit(r)
  if bone.prompt.get() ~= "" then return bone.notify("send or clear the prompt first", "warn") end
  local s = bone.chat.session()
  bone.prompt.set(r.text)
  bone.prompt.set_images(r.images or {})
  editing = { session_id = s.session_id, id = r.id, has_images = #(r.images or {}) > 0 }
  bone.notify("editing a queued message · enter saves · esc cancels")
end

function M.cancel_edit()
  if not editing then
    return false
  end
  editing = nil
  bone.prompt.set_images({})
  bone.prompt.set("")
  return true
end

function M.steer(r)
  local s = bone.chat.session()
  if not (r and s) then
    return
  elseif s.running then
    return M.queue("update", { id = r.id, mode = r.mode == "steer" and "next" or "steer" })
  end
  M.queue("move", { id = r.id, to = 0 }, function(id) M.queue("resume", { session_id = id }) end)
end

function M.cancel(page, r)
  if r and page == "queue" then
    return M.queue("remove", { id = r.id })
  elseif not (r and r.status == "running") then
    return
  end
  if page == "shells" then
    bone.processes.cancel(r.id)
  else
    bone.request("turn/cancel", { session_id = r.id })
  end
end

bone.on("prompt/changed", function()
  if editing and bone.prompt.empty() then
    editing = nil
  end
end)

bone.on("submit", function(ev)
  local e, s = editing, bone.chat.session()
  editing = nil
  if not (e and s and s.session_id == e.session_id) then
    return
  end
  local params = { session_id = e.session_id, id = e.id, text = ev.text }
  if e.has_images or #(ev.images or {}) > 0 then params.images = ev.images end
  bone.request("queue/update", params, function(_, err)
    if err and (bone.chat.session() or {}).session_id == e.session_id then
      local draft = bone.prompt.get()
      bone.prompt.set(draft:match("%S") and draft .. "\n" .. ev.text or ev.text)
      local images = bone.prompt.images()
      for _, image in ipairs(ev.images or {}) do images[#images + 1] = image end
      bone.prompt.set_images(images)
      bone.notify("queue edit failed: " .. tostring(err) .. "; message restored to its draft", "error")
    end
  end)
  return false
end)

bone.on("submit", function()
  for _, pg in ipairs({ "agents", "shells" }) do
    for _, r in ipairs(M.rows(pg)) do
      if r.status ~= "running" then
        cleared[r.key] = true
      end
    end
  end
end)

bone.on("turn/started", function(ev)
  local a = agents.get(ev.session_id)
  if a then
    cleared[a.key] = nil
  end
end)

bone.on("mouse", function(ev)
  if ev.button ~= "left" or ev.action ~= "down" or not ev.index or (ev.line or 1) > 2 then
    return
  end
  local it = bone.chat.item(ev.index)
  local a = it and it.kind == "tool" and agents.for_call(it.id)
  if a then
    bone.api.open_session(a.id)
    return true
  end
end)

return M
