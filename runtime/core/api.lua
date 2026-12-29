bone.config = {
  --- name -> { base_url, model, models?, api?, api_key?, reasoning_effort?, stream_usage?, replay_reasoning? }
  --- Any OpenAI-compatible /chat/completions endpoint, /responses or
  --- Anthropic's /messages: api = "completions" | "responses" | "anthropic",
  --- picked from base_url when absent (api.openai.com: responses,
  --- api.anthropic.com or a claude-* model without one: anthropic; also cache?). Any of them: headers? (added to each
  --- request) and body? (merged into each request; null removes a field).
  providers = {},
  --- Which provider to use (a key of `providers`).
  provider = nil,
  --- A string, or function(ctx) -> string with ctx = { cwd, session_id }.
  --- The working directory is appended either way.
  system_prompt = nil,
  --- Where sessions are stored. Defaults to the config directory.
  data_dir = nil,
}

bone.tool = {}
bone._tools = {}

--- Add a tool the model can call.
---   name, description: strings
---   parameters: JSON Schema table for the arguments object
---   run = function(args, ctx) -> string | table   (ctx = { cwd, session_id, call_id })
---   display = { title, output, summary, running, secret }   UI hints, all optional:
---     title    = "arg" or { "arg", ... }   args to show in the tool's title
---     output   = "text" | "json" | "markdown"   how to show the output
---     summary  = "searched the web"      past tense, once the call ran
---     running  = "searching the web"     present tense, while it runs
---     secret   = { "token", ... }         args to hide
---   The UI reads these with the "tool/display" RPC (see bone.rpc below).
--- Other fields are kept for plugins to read (the approve plugin looks at
--- `needs_approval`). Errors (error() or returning nil, "message") are
--- reported to the model.
function bone.tool.register(spec)
  assert(type(spec) == "table", "bone.tool.register expects a table")
  assert(type(spec.name) == "string" and spec.name:match("^[%w_%-]+$"), "tool name must be [A-Za-z0-9_-]+")
  assert(type(spec.run) == "function", "tool " .. spec.name .. " needs a run function")
  assert(spec.display == nil or type(spec.display) == "table", "tool " .. spec.name .. ": display must be a table")
  local limit = spec.parallel
  assert(limit == nil or type(limit) == "boolean" or (type(limit) == "number" and limit >= 0 and limit % 1 == 0),
    "tool " .. spec.name .. ": parallel must be true, false or a whole number (0 = no limit)")
  bone._tools[spec.name] = spec
end

function bone.tool.get(name)
  return bone._tools[name]
end

function bone.tool.list()
  return bone._tool_list()
end

bone._hooks = {}

--- Run fn(ev) at a point in the core. Built-in points:
---   "turn_start"  { session_id, cwd, text }           before the user's message is saved
---   "system"      { session_id, cwd, prompt }         once per turn: the system prompt
---   "context"     { session_id, messages }            before each model call: rewrite history for it
---   "request"     { session_id, messages, tools }     before each call to the model
---   "request_error" { session_id, error, attempt, model }
---                                                     a model call failed before any output;
---                                                     return { retry = ms } to try again
---   "stream"      { session_id, turn_id, text, reasoning }
---                                                     output so far, in batches (results ignored)
---   "session_start" { session_id, cwd, new }          first use of a session (results ignored)
---   "message"     { session_id, content, reasoning, tool_calls, usage }
---                                                     the model's reply, before it is saved
---   "tool_call"   { session_id, cwd, id, name, arguments }
---   "tool_result" { session_id, id, name, arguments, output, is_error }
---   "turn_end"    { session_id, turn_id, outcome }    after a turn (changes ignored)
---   "process_exit" { session_id, id, command, state, code, signal, error,
---                   elapsed_ms, output }              a background shell job stopped
---                                                     (state: exited, cancelled, timed_out,
---                                                     failed; output: its last lines; results ignored)
--- A hook returns nil (no change), a table of fields to change in `ev`
--- (later hooks see the changes), or { deny = "why" } to stop that step: the
--- turn, the model call, or the tool call (the model sees "why"). Hooks run
--- by priority (opts.priority, higher first, default 0), then in
--- registration order (plugins first, then core.lua), and may wait on the
--- user with bone.ask. Any other name is a custom point for bone.run_hooks.
local function hook_site()
  local _, at = pcall(error, "", 4)
  at = tostring(at):gsub(":%s*$", ""):gsub(" %(built%-in%)", "")
  return at:match("plugins/.*") or at:match("^runtime/.*") or at:match("[^/]+$") or at
end

bone._hook_seq = 0
function bone.hook(name, fn, opts)
  assert(type(name) == "string" and name ~= "", "hook name must be a string")
  assert(type(fn) == "function", "hook needs a function")
  local priority = opts and opts.priority or 0
  assert(type(priority) == "number", "hook priority must be a number")
  local list = bone._hooks[name] or {}
  bone._hook_seq = bone._hook_seq + 1
  list[#list + 1] = { fn = fn, priority = priority, seq = bone._hook_seq, where = hook_site() }
  table.sort(list, function(a, b)
    if a.priority ~= b.priority then
      return a.priority > b.priority
    end
    return a.seq < b.seq
  end)
  bone._hooks[name] = list
  if bone._hook_added then
    bone._hook_added(name)
  end
end

--- Run the hooks for `name` on `ev`. Returns ev (as changed) and, if a hook
--- refused, the reason.
function bone.run_hooks(name, ev)
  for _, h in ipairs(bone._hooks[name] or {}) do
    local ok, r = pcall(h.fn, ev)
    if not ok then
      return ev, name .. " hook failed: " .. tostring(r)
    end
    if type(r) == "table" then
      if r.deny then
        return ev, r.deny == true and ("Denied by a " .. name .. " hook.") or tostring(r.deny)
      end
      for k, v in pairs(r) do
        ev[k] = v
      end
    end
  end
  return ev, nil
end

bone._jobs = setmetatable({}, { __mode = "k" })

local function in_job()
  local co = coroutine.running()
  return co ~= nil and bone._jobs[co] == true
end

local function wait(spec)
  local r, err = coroutine.yield({ wait = spec })
  if err then
    error(err, 3)
  end
  return r
end

--- Ask the user something and wait for the answer. Works in hooks, tools
--- and a system_prompt function. `question` is any table; clients receive
--- it in an `ask/requested` event (or from `ask/list`) and reply with
--- `ask/respond`. Returns the answer, or nil if the turn was cancelled first.
function bone.ask(question)
  if not in_job() then
    error("bone.ask only works inside hooks, tools and system_prompt", 2)
  end
  if type(question) ~= "table" then
    error("bone.ask: question must be a table", 2)
  end
  return coroutine.yield({ ask = question })
end

--- The saved settings (settings.json in the config dir), read-only here:
--- bone.settings.get("myplugin.num_results") or nil, bone.settings.all().
--- The TUI changes them (bone.settings.set there, or settings/set).
bone.settings = {
  all = function()
    return bone._settings()
  end,
  get = function(path)
    local at = bone._settings()
    for key in tostring(path):gmatch("[^.]+") do
      if type(at) ~= "table" then
        return nil
      end
      at = at[key]
    end
    return at
  end,
}

--- Run a shell command: { code, stdout, stderr } (or { timed_out = true }).
--- opts: { cwd, stdin, timeout = ms }. In hooks and tools this waits without
--- blocking anything else, and a cancelled turn kills the command (the call
--- returns nil).
function bone.system(cmd, opts)
  opts = opts or {}
  if in_job() then
    return wait({ system = cmd, cwd = opts.cwd, stdin = opts.stdin, timeout = opts.timeout })
  end
  return bone._system_sync(cmd, opts)
end

--- A session's transcript, for hooks and tools (they wait without blocking):
---   bone.session.info(id)              -> its info (title, cwd, owner, …)
---   bone.session.messages(id)          -> the full stored transcript
---   bone.session.snapshot(id)          -> { info, messages, raw_messages, summary,
---                                        model, active_turn, generation }, one snapshot
---                                      raw_messages: exact ChatMessage JSON strings,
---                                      for lossless copies (including sealed reasoning).
---   bone.session.append(id, message)   add a message the model will see next
---   bone.session.compact(id, messages) replace the transcript (the file keeps
---                                      the old one behind a checkpoint)
---   bone.session.create(opts)          a new session: opts = { cwd?, title?,
---                                      messages?, summary? = { through, text },
---                                      model? = { provider?, model },
---                                      owner? = { session_id, call_id?, name? },
---                                      incognito? } (a subagent's; cwd and model
---                                      default to the owner's, and an incognito
---                                      owner's is incognito: kept in memory only,
---                                      never on disk). messages accepts tables or raw JSON
---                                      strings from snapshot.raw_messages. Returns
---                                      its info.
---   bone.session.cd(id, dir)           move an idle session to another working
---                                      directory (relative: from its own), for
---                                      its next turn on. Returns its info.
---   bone.session.set(id, opts)         title, pin or archive it, as session/set:
---                                      opts = { title?, pinned?, archived? }.
---                                      Returns its info.
---   bone.session.run(id, text)         start a turn on an idle session and wait
---                                      for it: { session_id, turn_id, text,
---                                      outcome = { status, message? } }, text
---                                      being the final answer. Cancelling the
---                                      calling turn cancels this one.
---   bone.session.cancel(id)            cancel the turn running on it, as
---                                      turn/cancel: true, or false if none was
---                                      running or it was already ending.
--- During a turn append and compact only work between model calls (system,
--- context, request and request_error hooks, and turn_start) or after it
--- (turn_end); clients get a session/updated event.
bone.session = {}
local function session_op(op, id, extra)
  if not in_job() then
    error("bone.session only works inside hooks, tools and providers", 3)
  end
  local spec = extra or {}
  spec.op, spec.id = op, id
  return wait({ session = spec })
end
function bone.session.info(id)
  return session_op("info", id)
end
function bone.session.messages(id)
  return session_op("messages", id)
end
function bone.session.snapshot(id)
  return session_op("snapshot", id)
end
function bone.session.append(id, message)
  return session_op("append", id, { message = message })
end
function bone.session.compact(id, messages)
  return session_op("compact", id, { messages = messages })
end
function bone.session.cd(id, dir)
  assert(type(dir) == "string", "bone.session.cd(id, dir)")
  return session_op("cd", id, { cwd = dir })
end
function bone.session.set(id, opts)
  assert(type(id) == "string" and type(opts) == "table", "bone.session.set(id, opts)")
  return session_op("set", id, {
    title = opts.title, pinned = opts.pinned, archived = opts.archived,
  })
end
function bone.session.create(opts)
  opts = opts or {}
  assert(type(opts) == "table", "bone.session.create(opts)")
  return session_op("create", nil, {
    cwd = opts.cwd, title = opts.title, owner = opts.owner,
    messages = opts.messages, summary = opts.summary, model = opts.model,
    incognito = opts.incognito,
  })
end
function bone.session.run(id, text)
  if not in_job() then
    error("bone.session.run only works inside hooks, tools and providers", 2)
  end
  assert(type(id) == "string" and type(text) == "string", "bone.session.run(id, text)")
  return wait({ session_run = { id = id, text = text } })
end
function bone.session.cancel(id)
  assert(type(id) == "string", "bone.session.cancel(id)")
  return session_op("cancel", id)
end

--- A session's message queue (as queue/add and friends; clients see the
--- changes). In hooks, tools and providers:
---   bone.queue.add(id, text, mode, images, source)   mode "steer" (default) or "next";
---                                     idle sessions start a turn: { turn_id }, else { id };
---                                     source names a sender other than the user
---                                     ("agent", "job", "result"): trays leave it
---                                     out. The chat draws "agent" as one line (a
---                                     report when opened); "job" (a background
---                                     job ended) and "result" (agents' answers)
---                                     not at all: the calls that started them show it

---   bone.queue.list(id)              { { id, text, mode, created_at } }
---   bone.queue.remove(id, queue_id), bone.queue.clear(id)
---   bone.queue.wait(id, ms)          wait until the queue changes or ms pass:
---                                     true, or nil if the turn was cancelled
bone.queue = {
  add = function(id, text, mode, images, source)
    local ev, why = bone.run_hooks("queue_add", { session_id = id, text = text, mode = mode or "steer", images = images or {}, source = source })
    if why then
      error(why, 2)
    end
    return session_op("queue_add", id, { text = ev.text, mode = ev.mode, images = ev.images, source = ev.source })
  end,
  list = function(id)
    return session_op("queue_list", id)
  end,
  remove = function(id, queue_id)
    return session_op("queue_remove", id, { queue_id = queue_id })
  end,
  clear = function(id)
    return session_op("queue_clear", id)
  end,
  wait = function(id, ms)
    if not in_job() then
      error("bone.queue.wait only works inside hooks, tools and providers", 2)
    end
    assert(type(id) == "string" and type(ms) == "number", "bone.queue.wait(id, ms)")
    return wait({ queue_wait = { id = id, ms = math.max(0, math.floor(ms)) } })
  end,
}

--- Call a model from hooks, tools and providers (they wait without
--- blocking; a cancelled turn stops the call). req:
---   provider  a key of bone.config.providers (default: the one turns use)
---   messages  { { role, content }, ... }, or prompt = "..." (and system = "...")
---   tools     { { name, description, parameters } } the model may ask for
---             (nothing runs them; you get tool_calls back)
---   options   overrides: model, reasoning_effort, a Lua provider's options
---   on_delta  function({ text = ... } or { reasoning = ... }) as it streams
--- Returns { content, reasoning, tool_calls, usage }, or nil and an error.
--- bone.model.stream(req) returns a handle instead: h:next() (the next
--- delta, nil at the end), h:events(), h:result(), h:close().
--- bone.model.list() -> { { name, model, type, current } }.
bone.model = {}
bone._depth = setmetatable({}, { __mode = "k" })

local ModelStream = {}
ModelStream.__index = ModelStream
function ModelStream:next()
  return wait({ model_next = self.id })
end
function ModelStream:events()
  return function()
    return self:next()
  end
end
function ModelStream:result()
  local ok, r = pcall(wait, { model_result = self.id })
  if not ok then
    return nil, tostring(r)
  end
  return r
end
function ModelStream:close()
  wait({ model_close = self.id })
end

function bone.model.stream(req)
  if not in_job() then
    error("bone.model only works inside hooks, tools and providers", 2)
  end
  assert(type(req) == "table", "bone.model.stream(req)")
  local messages = req.messages
  if not messages then
    assert(type(req.prompt) == "string", "a model call needs messages or a prompt")
    messages = {}
    if req.system then
      messages[1] = { role = "system", content = req.system }
    end
    messages[#messages + 1] = { role = "user", content = req.prompt }
  end
  local r = wait({ model_open = {
    provider = req.provider,
    messages = messages,
    tools = req.tools,
    options = req.options,
    depth = (bone._depth[coroutine.running()] or 0) + 1,
    in_provider = bone._depth[coroutine.running()] ~= nil,
  } })
  return setmetatable({ id = r.stream }, ModelStream)
end

function bone.model.complete(req)
  local s = bone.model.stream(req)
  for d in s:events() do
    if req.on_delta then
      req.on_delta(d)
    end
  end
  return s:result()
end

function bone.model.list()
  return bone._models()
end

--- MCP servers. None run unless you add them:
---   bone.mcp.add("github", { command = "github-mcp", args = { "stdio" }, env = { TOKEN = ... } })
---   bone.mcp.add("docs", { url = "https://example.com/mcp", headers = { authorization = ... } },
---                { tools = { allow = { "search" } }, lazy = true, timeout = 60000 })
---   bone.mcp.load(path)        add every server of an mcpServers JSON file
---   bone.mcp.remove(name)
--- A url server answering 401 is in state "auth": sign in with mcp/auth
--- (a client opens the page). client_id = "..." for servers that refuse registration.
--- Their tools reach the model as <server>_<tool>. In hooks and tools:
---   bone.mcp.call(server, tool, args) -> { text, is_error }
---   bone.mcp.start(server)     start one added with on_call = true: such a
---                              server waits for this or its first call
---   bone.mcp.list() -> { { name, state, error, tools } }
bone.mcp = {}
bone._mcp = {}

function bone.mcp.add(name, spec, opts)
  assert(type(name) == "string" and name:match("^[%w_%-]+$"), "MCP server names are [A-Za-z0-9_-]+")
  assert(type(spec) == "table" and (spec.command or spec.url), "bone.mcp.add(name, { command, args } or { url })")
  opts = opts or {}
  local tools = opts.tools or {}
  bone._mcp[name] = {
    command = spec.command,
    args = spec.args,
    env = spec.env,
    cwd = spec.cwd,
    url = spec.url,
    headers = spec.headers,
    allow = tools.allow,
    deny = tools.deny,
    lazy = opts.lazy,
    on_call = opts.on_call,
    timeout = opts.timeout,
    client_id = opts.client_id or spec.client_id,
  }
end

function bone.mcp.remove(name)
  bone._mcp[name] = nil
end

function bone.mcp.configured()
  return next(bone._mcp) ~= nil
end

--- Add the servers of a JSON file in the common format:
--- { "mcpServers": { "name": { "command", "args", "env" } | { "url", "headers" } } }
function bone.mcp.load(path, opts)
  local f = assert(io.open((path:gsub("^~", bone.util.home_dir)), "r"))
  local data = bone.json.decode(f:read("*a"))
  f:close()
  local servers = data.mcpServers or data.servers or {}
  for name, spec in pairs(servers) do
    if not spec.disabled then
      bone.mcp.add(name, spec, opts)
    end
  end
end

function bone.mcp.list()
  return bone._mcp_list()
end

function bone.mcp.call(server, tool, args)
  if not in_job() then
    error("bone.mcp.call only works inside hooks, tools and providers", 2)
  end
  return wait({ mcp_call = { server = server, tool = tool, arguments = args } })
end

function bone.mcp.start(server)
  if not in_job() then
    error("bone.mcp.start only works inside hooks, tools and providers", 2)
  end
  wait({ mcp_start = server })
end

--- Functions clients can call (the lua/call method), for plugins whose TUI
--- half needs the core to do something:
---   bone.rpc.register("myplugin.do", function(args, ctx) return { ok = true } end)
--- fn runs as a job (it may wait: bone.system, bone.model, bone.session ...),
--- gets the call's args and ctx = { session_id, cwd }, and returns the
--- result (any JSON value). Names are free-form; prefix them with the
--- plugin's name.
bone.rpc = {}
bone._rpc = {}

function bone.rpc.register(name, fn)
  assert(type(name) == "string" and name ~= "" and type(fn) == "function", "bone.rpc.register(name, fn)")
  bone._rpc[name] = fn
end

function bone.rpc.unregister(name)
  bone._rpc[name] = nil
end

--- Tool display hints for the UIs: { [tool] = { display, parameters, description } },
--- where description is its first line. Call it with lua/call { name = "tool/display" }.
bone.rpc.register("tool/display", function()
  local out = {}
  for name, spec in pairs(bone._tools) do
    out[name] = {
      display = spec.display,
      parameters = spec.parameters,
      description = (spec.description or ""):match("^[^\n]*"),
    }
  end
  return out
end)

bone.rpc.register("hook/list", function()
  local points, out = {}, {}
  for p in pairs(bone._hooks) do points[#points + 1] = p end
  table.sort(points)
  for _, p in ipairs(points) do
    for _, h in ipairs(bone._hooks[p]) do
      out[#out + 1] = { point = p, where = h.where, priority = h.priority }
    end
  end
  return out
end)

bone.rpc.register("tool/list", function()
  local out = {}
  for _, t in ipairs(bone.tool.list()) do
    out[#out + 1] = { name = t.name, description = (t.description or ""):match("^[^\n]*") }
  end
  return out
end)

function bone._rpc_entry(name, args, ctx)
  local fn = bone._rpc[name]
  if not fn then
    error("no function " .. tostring(name) .. " registered with bone.rpc", 0)
  end
  return fn(args, ctx)
end

--- Wait `ms` milliseconds (without blocking in hooks and tools).
function bone.sleep(ms)
  if in_job() then
    return wait({ sleep = ms })
  end
  return bone._sleep_sync(ms)
end

--- Timers: run fn later, or again and again, while bone is open.
---   bone.timer.after(ms, fn)   once, in ms (0: as soon as the core is free)
---   bone.timer.every(ms, fn)   every ms (at least 100); a run is skipped
---                              while the last one is still going
---   bone.timer.at(when, fn)    "HH:MM" or "HH:MM:SS": every day at that
---                              local time; a number: once, at that time
---                              (seconds since the epoch, as os.time())
--- Each returns a handle; handle:stop() stops it. fn(handle) runs like a
--- hook, so it may wait (bone.sleep, bone.system, bone.http, bone.session.*,
--- bone.queue.add...). Its errors go to core.log and the timer goes on.
--- Timers stop when the core reloads or exits: start them again at load,
--- and keep schedules that must last with bone.state.
bone.timer = {}
bone._timers = {}
local timer_count = 0

local Timer = {}
Timer.__index = Timer

function Timer:stop()
  if bone._timers[self.id] == self then
    bone._timers[self.id] = nil
    bone._timer_stop(self.id)
  end
end

local function new_timer(fn, every)
  assert(type(fn) == "function", "a timer needs a function")
  if not bone._timer_start then
    error("bone.timer only works in the core", 3)
  end
  timer_count = timer_count + 1
  return setmetatable({ id = timer_count, fn = fn, every = every }, Timer)
end

local function arm(t, delay)
  if bone._timer_start(t.id, math.max(0, math.floor(delay)), t.every) then
    bone._timers[t.id] = t
  else
    bone._timers[t.id] = nil
  end
  return t
end

local function local_time(d)
  d.isdst = nil
  local at = os.time(d)
  if at then
    return at
  end
  d.isdst = false
  return os.time(d)
end

local function next_daily(h, m, s, after)
  local now = os.time()
  local floor = math.max(now, after or now)
  local d = os.date("*t", floor)
  d.hour, d.min, d.sec = h, m, s
  local at = local_time(d)
  if at <= floor then
    d.day = d.day + 1
    at = local_time(d)
  end
  return (at - now) * 1000, at
end

function bone.timer.after(ms, fn)
  assert(type(ms) == "number" and ms >= 0 and ms < math.huge, "bone.timer.after(ms, fn)")
  return arm(new_timer(fn), ms)
end

function bone.timer.every(ms, fn)
  assert(
    type(ms) == "number" and ms >= 100 and ms < math.huge,
    "bone.timer.every(ms, fn): ms is 100 or more"
  )
  local t = new_timer(fn, math.floor(ms))
  return arm(t, t.every)
end

function bone.timer.at(when, fn)
  if type(when) == "number" then
    assert(
      when == when and math.abs(when) < math.huge,
      'bone.timer.at(when, fn): when is "HH:MM" or a time from os.time()'
    )
    return arm(new_timer(fn), (when - os.time()) * 1000)
  end
  local h, m, s = tostring(when):match("^(%d%d?):(%d%d):(%d%d)$")
  if not h then
    h, m = tostring(when):match("^(%d%d?):(%d%d)$")
  end
  h, m, s = tonumber(h), tonumber(m), tonumber(s) or 0
  assert(
    h and h < 24 and m < 60 and s < 60,
    'bone.timer.at(when, fn): when is "HH:MM" or a time from os.time()'
  )
  local t = new_timer(fn)
  t.daily = { h, m, s }
  local delay
  delay, t.next_at = next_daily(h, m, s)
  return arm(t, delay)
end

function bone._timer_entry(id)
  local t = bone._timers[id]
  if not t or t.running then
    return
  end
  if not t.every and not t.daily then
    bone._timers[id] = nil
  end
  t.running = true
  local ok, e = pcall(t.fn, t)
  t.running = false
  if not ok then
    print("bone.timer: " .. tostring(e))
  end
  if t.daily and bone._timers[id] == t then
    local delay
    delay, t.next_at = next_daily(t.daily[1], t.daily[2], t.daily[3], t.next_at)
    arm(t, delay)
  end
end

--- An HTTP request: { url, method = "GET", headers = {}, body = string or
--- table (sent as JSON), timeout = ms } -> { status, headers, body }.
--- Only in hooks and tools. Connection errors raise; HTTP errors don't.
function bone.http(req)
  if not in_job() then
    error("bone.http only works inside hooks, tools and system_prompt", 2)
  end
  return wait({ http = req })
end

--- Read a streaming HTTP response one server-sent event at a time (for
--- providers). Same request fields as bone.http. Returns
--- { status, headers } with methods:
---   s:next()   the next event's data (a string), or nil at the end
---   s:events() an iterator over the rest: for data in s:events() do ... end
---   s:text()   the rest of the body (e.g. an error message)
---   s:close()
--- Only in hooks, tools and providers; each read waits without blocking.
function bone.http_stream(req)
  if not in_job() then
    error("bone.http_stream only works inside hooks, tools and providers", 2)
  end
  local r = wait({ http_stream = req })
  local id = r.stream
  local s = { status = r.status, headers = r.headers, _handle = bone._stream_handle(id) }
  function s:next()
    return wait({ stream_next = id })
  end
  function s:events()
    return function()
      return s:next()
    end
  end
  function s:text()
    return wait({ stream_text = id })
  end
  function s:close()
    bone._stream_close(id)
  end
  return s
end

bone.provider = {}
bone._providers = {}

--- Add a model provider. Use it with `type = name` in a providers entry:
---   bone.config.providers.claude = { type = "anthropic", model = "...", api_key = ... }
--- spec.complete(req, emit) runs as a job (bone.http_stream etc. wait):
---   req = { messages, tools = { { name, description, parameters } },
---           options (the providers entry), session_id }
---   messages as in the protocol: { role = "system" | "user", content },
---     { role = "assistant", content, reasoning, tool_calls = { { id, name, arguments (JSON string) } } },
---     { role = "tool", call_id, content, is_error }
---   emit({ text = "..." }) or emit({ reasoning = "..." }) streams output
---   return { content, reasoning, tool_calls = { { id, name, arguments } },
---            usage = { input_tokens, output_tokens } }
--- Or, to only shape the request and let a built-in provider (api =
--- "completions" | "responses" | "anthropic") send it, spec.prepare(req)
--- returns { api, base_url, model?, headers, body } laid over the entry; it
--- runs before every request (so a token read there is always fresh).
function bone.provider.register(name, spec)
  assert(type(name) == "string" and type(spec) == "table"
    and (type(spec.complete) == "function" or type(spec.prepare) == "function"),
    "bone.provider.register(name, { complete = function(req, emit) ... end } or { prepare = function(req) ... end })")
  bone._providers[name] = spec
end

bone._health = {}

--- Add a check to /health (and the `health/check` method). fn() returns a
--- status ("ok", "warn", "error", or true/false) and a message. It runs as a
--- job, so it may use bone.system and bone.http.
---   bone.health("my server", function()
---     local r = bone.http({ url = "http://localhost:8080/health", timeout = 2000 })
---     return r.status == 200, "status " .. r.status
---   end)
function bone.health(name, fn)
  assert(type(name) == "string" and type(fn) == "function", "bone.health(name, fn)")
  bone._health[#bone._health + 1] = { name = name, fn = fn }
end

--- Run every check: a list of { name, status, message }.
function bone._run_health()
  local out = {}
  for _, c in ipairs(bone._health) do
    local ok, status, message = pcall(c.fn)
    if not ok then
      status, message = "error", "check failed: " .. tostring(status)
    elseif status == true or status == nil then
      status = "ok"
    elseif status == false then
      status = "error"
    elseif status ~= "ok" and status ~= "warn" and status ~= "error" then
      status, message = "warn", "bad status " .. tostring(status) .. ": " .. tostring(message)
    end
    out[#out + 1] = { name = c.name, status = status, message = message ~= nil and tostring(message) or "" }
  end
  return out
end

function bone._run_tool(name, args, ctx)
  local spec = bone._tools[name]
  if not spec then
    return nil, "no Lua tool named " .. name
  end
  return spec.run(args, ctx)
end

function bone._hooks_entry(name, ev)
  local out, deny = bone.run_hooks(name, ev)
  return { event = out, deny = deny }
end

function bone._provider_entry(name, req, emit)
  local p = bone._providers[name]
  if not p then
    error("no Lua provider named " .. name)
  end
  bone._depth[coroutine.running()] = req.depth or 0
  if p.prepare then
    return { prepare = p.prepare(req) }
  end
  return p.complete(req, emit)
end

function bone._health_entry()
  return bone._run_health()
end

function bone._system_prompt(ctx)
  local p = bone.config.system_prompt
  if type(p) == "function" then
    return p(ctx)
  end
  return p or ""
end

--- Plugins. bone.plugin.current() is { name, dir } while a plugin's
--- core.lua runs, else nil. bone.state.load(name) / bone.state.save(name,
--- value) keep JSON in ~/.bone/state/core/<name>.json.
bone.plugin = {
  current = function()
    return bone._loading
  end,
}

--- fn() runs when this configuration is replaced (core/reload, a core
--- plugin loaded, unloaded or reloaded). Lua values do not survive a reload:
--- keep what must last with bone.state. Errors are reported, not fatal.
bone._shutdown = {}
function bone.on_shutdown(fn)
  assert(type(fn) == "function", "bone.on_shutdown(fn)")
  bone._shutdown[#bone._shutdown + 1] = fn
  bone._hook_added("_shutdown")
end

function bone._shutdown_entry()
  local errors = {}
  for _, fn in ipairs(bone._shutdown) do
    local ok, e = pcall(fn)
    if not ok then
      errors[#errors + 1] = "on_shutdown: " .. tostring(e)
    end
  end
  return errors
end

--- fn() runs once after every core.lua (plugins' and yours) has run, before
--- the core serves anything: the place to read the final bone.config.
bone._ready = {}
function bone.on_ready(fn)
  assert(type(fn) == "function", "bone.on_ready(fn)")
  bone._ready[#bone._ready + 1] = fn
end


--- Durable image attachments. Upload base64 PNG/JPEG/WebP, then use the
--- returned reference in a user message's `images` list. Providers receive
--- base64 PNG in image.data; use read(id) to inspect an unhydrated reference.
bone.attachments = {}
function bone.attachments.upload(data, name)
  return wait({ session = { op = "attachment_upload", data = data, name = name } })
end
function bone.attachments.read(id)
  return wait({ session = { op = "attachment_read", attachment_id = id } })
end
