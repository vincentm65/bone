-- How a tool call reads on screen when no view of its own says so: its main
-- argument, the others as a short key=value preview, the text to show (the
-- result's `display` when the tool gave one, else its output), JSON output
-- as rows, and summary phrases. Tools declare hints when they register
-- (`display = { title, output, summary, running, secret }`, see docs/lua.md);
-- the core hands them out through the `tool/display` RPC. Shared by the TUI
-- (bone/ui/views.lua) and the desktop app (bone/desktop/tools.lua).
local M = {}

local state = bone._tool_display or { hints = {}, loading = false }
bone._tool_display = state

local function redraw()
  if bone.ui and bone.ui.refresh then pcall(bone.ui.refresh) end
  if bone.gui and bone.gui.invalidate then pcall(bone.gui.invalidate) end
end

--- Ask the core for every tool's hints again (at start and after a reload).
--- An older core without the RPC leaves them empty: every tool then gets
--- the plain default.
function M.load()
  if state.loading or not bone.request then return end
  state.loading = true
  local ok = pcall(bone.request, "lua/call", { name = "tool/display" }, function(res)
    state.loading = false
    state.hints = type(res) == "table" and res or {}
    redraw()
  end)
  if not ok then state.loading = false end
end

if bone.on and not state.watching then
  state.watching = true
  bone.on("ready", M.load)
  bone.on("core/reloaded", M.load)
end
if not state.loaded_once then
  state.loaded_once = true
  M.load()
end

local function is_null(v)
  return v == nil or (bone.json and v == bone.json.null)
end

--- What tool `name` registered: { display = {...}?, parameters = {...}? }.
function M.info(name)
  local h = state.hints[name]
  return type(h) == "table" and h or {}
end

function M.hints(name)
  local d = M.info(name).display
  return type(d) == "table" and d or {}
end

local function oneline(s)
  return (tostring(s):gsub("%s+", " "):gsub("^ ", ""):gsub(" $", ""))
end

local function cut(s, max)
  if not max or #s <= max then return s end
  if bone.text and bone.text.truncate then return bone.text.truncate(s, max) end
  return s:sub(1, max - 1) .. "…"
end

-- Arguments that usually say what a call is about, when a tool declares
-- nothing and its schema requires no string.
local COMMON = { "path", "file_path", "query", "command", "url", "task", "prompt", "question", "title", "name", "pattern", "text" }

--- The argument a call is about: (text, key) or nil. From the tool's
--- `display.title` (a key or a list of keys), else the first required string
--- in its schema, else a common key.
function M.target(name, args)
  if type(args) ~= "table" then return nil end
  local function pick(key)
    local v = args[key]
    if type(v) == "string" and v:find("%S") then return oneline(v), key end
    if type(v) == "number" then return tostring(v), key end
  end
  local title = M.hints(name).title
  if title == false then return nil end
  if type(title) == "string" then title = { title } end
  if type(title) == "table" then
    for _, k in ipairs(title) do
      local v, key = pick(k)
      if v then return v, key end
    end
  end
  local params = M.info(name).parameters
  local props = type(params) == "table" and type(params.properties) == "table" and params.properties or {}
  if type(params) == "table" and type(params.required) == "table" then
    for _, k in ipairs(params.required) do
      local p = props[k]
      if type(p) == "table" and p.type == "string" then
        local v, key = pick(k)
        if v then return v, key end
      end
    end
  end
  for _, k in ipairs(COMMON) do
    local v, key = pick(k)
    if v then return v, key end
  end
end

local SECRET = { "token", "secret", "password", "passwd", "api_key", "apikey", "authorization", "credential" }

local function secret(name, key)
  local lk = key:lower()
  for _, s in ipairs(M.hints(name).secret or {}) do
    if type(s) == "string" and s:lower() == lk then return true end
  end
  for _, s in ipairs(SECRET) do
    if lk:find(s, 1, true) then return true end
  end
  return false
end

local function is_list(t)
  if type(t) ~= "table" then return false end
  local n = 0
  for _ in pairs(t) do n = n + 1 end
  return n == #t
end

-- One argument's value, short: strings quoted when they hold spaces, lists
-- of scalars as [a, b], anything nested as a count.
local function value(v, max)
  if type(v) == "string" then
    local s = cut(oneline(v), max)
    if s:find("[%s=]") or s == "" then s = '"' .. s .. '"' end
    return s
  elseif type(v) == "number" or type(v) == "boolean" then
    return tostring(v)
  elseif type(v) == "table" then
    if is_list(v) then
      if #v == 0 then return "[]" end
      local parts, scalar = {}, true
      for _, x in ipairs(v) do
        if type(x) == "table" then scalar = false break end
        parts[#parts + 1] = value(x, max)
      end
      if scalar then return cut("[" .. table.concat(parts, ", ") .. "]", max and max * 2) end
      return "[" .. #v .. (#v == 1 and " item]" or " items]")
    end
    return "{…}"
  end
  return nil
end

--- The other arguments as "key=value key=value": required ones first, in
--- the schema's order, then the rest by name. Secrets show as •••.
--- opts = { skip = key, max = characters per value (nil: no limit),
---   width = columns for the whole preview: whole pairs only, then "…" }.
function M.preview(name, args, opts)
  if type(args) ~= "table" then return "" end
  opts = opts or {}
  local params = M.info(name).parameters
  local order, seen = {}, {}
  if type(params) == "table" and type(params.required) == "table" then
    for _, k in ipairs(params.required) do
      if type(k) == "string" and not seen[k] then
        seen[k] = true
        order[#order + 1] = k
      end
    end
  end
  local rest = {}
  for k in pairs(args) do
    if type(k) == "string" and not seen[k] then rest[#rest + 1] = k end
  end
  table.sort(rest)
  for _, k in ipairs(rest) do order[#order + 1] = k end
  local parts = {}
  for _, k in ipairs(order) do
    local v = args[k]
    if k ~= opts.skip and not is_null(v) then
      local s
      if secret(name, k) then
        s = "•••"
      else
        s = value(v, opts.max)
      end
      if s then parts[#parts + 1] = k .. "=" .. s end
    end
  end
  local whole = table.concat(parts, " ")
  if not opts.width or bone.text.width(whole) <= opts.width then return whole end
  -- The pairs that fit, with room for " …" after them.
  local kept, used = {}, 0
  for _, p in ipairs(parts) do
    local n = bone.text.width(p) + (#kept > 0 and 1 or 0)
    if used + n > opts.width - 2 then break end
    kept[#kept + 1] = p
    used = used + n
  end
  if #kept == 0 then return bone.text.truncate(parts[1], opts.width) end
  return table.concat(kept, " ") .. " …"
end

--- The text to show for a finished call: the result's `display` when the
--- tool gave one ("" shows nothing), else the output.
function M.text(item)
  if type(item.display) == "string" then return item.display end
  return item.output or ""
end

--- How to show `text`: "markdown" or "text" when the tool says so, "json"
--- when it says so or the text is a JSON object or list, else "text".
function M.kind(name, text)
  local want = M.hints(name).output
  if want == "markdown" or want == "text" then return want end
  if M.decode(text) ~= nil then return "json" end
  return "text"
end

local DECODE_MAX = 65536

--- The JSON value `text` holds, when it is an object or a list; else nil.
function M.decode(text)
  if type(text) ~= "string" or #text > DECODE_MAX or not bone.json then return nil end
  local s = text:match("^%s*(.-)%s*$")
  local open = s:sub(1, 1)
  if not ((open == "{" and s:sub(-1) == "}") or (open == "[" and s:sub(-1) == "]")) then return nil end
  local ok, v = pcall(bone.json.decode, s)
  if ok and type(v) == "table" then return v end
  return nil
end

--- A JSON value as rows { depth, key?, value? }: "key: value" for scalars,
--- a key alone above what it holds, "- " for list items. Nulls and empty
--- values are left out; strings with line breaks take a row per line.
function M.json_rows(v)
  local rows = {}
  local function scalar(x)
    if type(x) == "string" then return x end
    if type(x) == "number" or type(x) == "boolean" then return tostring(x) end
  end
  local function empty(x)
    return is_null(x) or x == "" or (type(x) == "table" and next(x) == nil)
  end
  local function add(depth, key, x)
    local s = scalar(x)
    if s then
      local first = true
      for l in (s .. "\n"):gmatch("(.-)\n") do
        rows[#rows + 1] = { depth = depth, key = first and key or nil, value = l, cont = not first }
        first = false
      end
      return
    end
    if type(x) ~= "table" then return end
    if is_list(x) then
      -- A list of scalars fits on one row.
      local parts, flat = {}, true
      for _, e in ipairs(x) do
        local es = scalar(e)
        if not es or es:find("\n") then flat = false break end
        parts[#parts + 1] = es
      end
      local line = flat and table.concat(parts, ", ")
      if line and #line <= 100 then
        rows[#rows + 1] = { depth = depth, key = key, value = line }
        return
      end
      if key then rows[#rows + 1] = { depth = depth, key = key } end
      for _, e in ipairs(x) do
        if not empty(e) then
          if type(e) == "table" and not is_list(e) then
            -- An object item: its first field on the "- " row.
            local keys = {}
            for k, ev in pairs(e) do
              if not empty(ev) then keys[#keys + 1] = tostring(k) end
            end
            table.sort(keys)
            local start = #rows + 1
            for _, k in ipairs(keys) do add(depth + (key and 1 or 0) + 1, k, e[k]) end
            if rows[start] then rows[start].item = true end
          else
            local start = #rows + 1
            add(depth + (key and 1 or 0) + 1, nil, e)
            if rows[start] then rows[start].item = true end
          end
        end
      end
      return
    end
    if key then rows[#rows + 1] = { depth = depth, key = key } end
    local keys = {}
    for k, ev in pairs(x) do
      if not empty(ev) then keys[#keys + 1] = tostring(k) end
    end
    table.sort(keys)
    for _, k in ipairs(keys) do add(depth + (key and 1 or 0), k, x[k]) end
  end
  add(0, nil, v)
  return rows
end

--- json_rows as plain text lines ("  key: value", "- item").
function M.json_lines(v)
  local out = {}
  for _, r in ipairs(M.json_rows(v)) do
    local indent = string.rep("  ", math.max(r.depth - (r.item and 1 or 0), 0)) .. (r.item and "- " or "")
    if r.cont then indent = indent .. "  " end
    local line = indent .. (r.key and (r.key .. ":" .. (r.value and " " or "")) or "") .. (r.value or "")
    out[#out + 1] = line
  end
  return out
end

--- A call's phrase for summary lines: the tool's `display.summary` (or
--- `display.running` while it runs), else "called <name>"; with its target
--- when it is the only call, e.g. `searched the web "lua padding"`. `bare`
--- leaves the target out (a summary that lists several kinds of calls).
function M.phrase(name, args, n, running, bare)
  local h = M.hints(name)
  local phrase
  if running and type(h.running) == "string" then
    phrase = h.running
  elseif type(h.summary) == "string" then
    phrase = h.summary
  else
    phrase = (running and "calling " or "called ") .. name
  end
  if (n or 1) > 1 then return phrase .. " " .. n .. " times" end
  if bare then return phrase end
  local target = M.target(name, args)
  if target then phrase = phrase .. ' "' .. cut(target, 40) .. '"' end
  return phrase
end

--- "N noun", with the plural "s" unless N is 1.
function M.plural(n, noun)
  return n .. " " .. noun .. (n == 1 and "" or "s")
end

--- The shell tool's output as body and exit code. Its last row is
--- "[exit code: N]": without one the code is nil and the body is all of
--- the text. A body of just "(no output)" is empty.
function M.split_exit_code(text)
  local t = (text or ""):gsub("%s+$", "")
  local body, last = t:match("^(.*)\n([^\n]*)$")
  if not body then body, last = "", t end
  local code = last:match("^%[exit code: (%-?%d+)%]$")
  if not code then body = text or "" end
  if body:match("^%s*%(no output%)%s*$") then body = "" end
  return body, tonumber(code)
end

--- A read_file output's summary: "lines A-B", then how many rows were read,
--- joined by sep (each frontend passes its own separator).
function M.read_summary(rows, sep)
  local first, last, n = nil, nil, 0
  for _, r in ipairs(rows) do
    if r.n then first, last, n = first or r.n, r.n, n + 1 end
  end
  if n == 0 then return "0 lines" end
  return "lines " .. first .. "-" .. last .. sep .. n .. " read"
end

-- ---- tool views ----------------------------------------------------------

--- A tool's own view (`bone.ui.tool_views[name]`), called safely: what it
--- returned when that is a table, else nil. Second result: whether the tool
--- has a view at all.
function M.view(item, ctx)
  local ui = bone.ui
  local view = ui and type(ui.tool_views) == "table" and ui.tool_views[item.name]
  if type(view) ~= "function" then return nil, false end
  local ok, content = pcall(view, item, ctx or {})
  if ok and type(content) == "table" then return content, true end
  return nil, true
end

local function str(v)
  return type(v) == "string" and v ~= "" and v or nil
end

--- How a call is drawn as a sub-agent, or nil: `{ task, name }`. From the
--- view's `agent` field (`true` takes them from the call's `task` and
--- `name` arguments); a tool without a view is drawn as one when its call
--- started an agent session (bone.agents). `content` and `has_view` are
--- M.view's results when the caller already has them.
function M.agent(item, ctx, content, has_view)
  if content == nil and has_view == nil then content, has_view = M.view(item, ctx) end
  local spec = content and content.agent
  if not spec and not has_view then
    local ok, agents = pcall(require, "bone.agents")
    spec = ok and type(agents) == "table" and agents.lookup and agents.lookup(item.id) and true or nil
  end
  if not spec then return nil end
  if type(spec) == "table" then return { task = str(spec.task), name = str(spec.name) } end
  local args = type(item.arguments) == "table" and item.arguments or {}
  return { task = str(args.task), name = str(args.name) }
end

--- Whether a call folds into a summary line: all do but sub-agents and
--- calls whose view says `fold = false`.
function M.folds(item, ctx)
  local c = { summary = true, region = "chat", width = ctx and ctx.width or 80 }
  local content, has_view = M.view(item, c)
  if content and content.fold == false then return false end
  return not M.agent(item, c, content, has_view)
end

return M
