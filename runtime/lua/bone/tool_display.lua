local M = {}

local jobs = require("bone.jobs")

local state = bone._tool_display or { hints = {}, loading = false }
bone._tool_display = state

local function redraw()
  if bone.ui and bone.ui.refresh then pcall(bone.ui.refresh) end
  if bone.gui and bone.gui.invalidate then pcall(bone.gui.invalidate) end
end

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

local COMMON = { "path", "file_path", "query", "command", "url", "task", "prompt", "question", "title", "name", "pattern", "text" }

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

function M.text(item)
  if type(item.display) == "string" then return item.display end
  return item.output or ""
end

function M.kind(name, text)
  local want = M.hints(name).output
  if want == "markdown" or want == "text" then return want end
  if M.decode(text) ~= nil then return "json" end
  return "text"
end

local DECODE_MAX = 65536

function M.decode(text)
  if type(text) ~= "string" or #text > DECODE_MAX or not bone.json then return nil end
  local s = text:match("^%s*(.-)%s*$")
  local open = s:sub(1, 1)
  if not ((open == "{" and s:sub(-1) == "}") or (open == "[" and s:sub(-1) == "]")) then return nil end
  local ok, v = pcall(bone.json.decode, s)
  if ok and type(v) == "table" then return v end
  return nil
end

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

function M.shell_action(args)
  local action = type(args) == "table" and args.action
  return type(action) == "string" and action ~= "run" and action .. (args.id and " " .. tostring(args.id) or "") or nil
end

function M.shell_goal(args)
  local goal = type(args) == "table" and args.description
  return type(goal) == "string" and goal:find("%S") and oneline(goal) or nil
end

local function goes_on(call)
  local s = bone.chat.session()
  local data = s and s.running and bone.chat.item(call.index)
  if not data then return false end
  local user = bone.chat.items({ turn = data.turn, kind = "user", first = 1 })[1]
  if user and user.duration_ms then return false end
  local last = bone.chat.items({ turn = data.turn, kind = { "user", "assistant", "tool", "notice" }, last = 1 })[1]
  return last ~= nil and last.index == call.index
end

function M.activity(calls, live)
  local a = { finished = {}, more = -1 }
  for _, t in ipairs(calls) do
    if live(t) then
      a.more = a.more + 1
      if not a.current or (a.current.done and not t.done) then a.current = t end
    else
      a.finished[#a.finished + 1] = t
    end
  end
  local t = a.current
  a.goal = t and not t.done and t.name == "shell" and M.shell_goal(t.arguments) or nil
  a.open = t ~= nil or goes_on(calls[#calls])
  return a
end

function M.plural(n, noun)
  return n .. " " .. noun .. (n == 1 and "" or "s")
end

function M.lines(s)
  local t = {}
  if s == nil or s == "" then
    return t
  end
  for l in (s .. "\n"):gmatch("(.-)\n") do
    t[#t + 1] = l
  end
  if s:sub(-1) == "\n" then
    t[#t] = nil
  end
  return t
end

function M.trimmed_lines(text)
  local ls = M.lines(text)
  while #ls > 0 and not ls[#ls]:find("%S") do
    ls[#ls] = nil
  end
  while #ls > 0 and not ls[1]:find("%S") do
    table.remove(ls, 1)
  end
  return ls
end

local function output(t)
  if t.output == nil and t.index then return (bone.chat.item(t.index, { full = true }) or {}).output or "" end
  return t.output or ""
end

function M.split_exit_code(text)
  local t = (text or ""):gsub("%s+$", "")
  local body, last = t:match("^(.*)\n([^\n]*)$")
  if not body then body, last = "", t end
  local code = last:match("^%[exit code: (%-?%d+)%]$")
  if not code then body = text or "" end
  if body:match("^%s*%(no output%)%s*$") then body = "" end
  return body, tonumber(code)
end

local STOPPED = {
  ["Cancelled by the user before this tool call ran."] = true,
  ["Cancelled by the user while running."] = true,
}

local ended = {}

function M.outcome(t)
  if not t.done or not (t.is_error or t.name == "shell") then return nil end
  local s = bone.chat.session()
  local key = (s and s.session_id or "") .. ":" .. tostring(t.key) .. ":" .. tostring(t.id)
  local how = ended[key]
  if how == nil then
    local out = output(t):gsub("%s+$", "")
    how = false
    if t.is_error then
      how = (STOPPED[out] or out:find("%[cancelled; process killed%]$")) and "stopped" or "failed"
    else
      local action = type(t.arguments) == "table" and t.arguments.action or "run"
      local _, code = M.split_exit_code(out)
      if action == "run" and (code and code ~= 0 or out:find("%[killed by signal %d+%]$")) then
        how = "failed"
      end
    end
    ended[key] = how
  end
  return how or nil
end

local function halted(t, ctx)
  if t.done or not t.index or (ctx and ctx.region and ctx.region ~= "chat") then return nil end
  local s = bone.chat.session()
  local data = s and bone.chat.item(t.index)
  if not data then return nil end
  if s.running then
    local last = bone.chat.items({ kind = "user", last = 1 })[1]
    local user = last and bone.chat.item(last.index)
    if not (data.turn and user and user.turn and data.turn < user.turn) then return nil end
  end
  for _, n in ipairs(data.turn and bone.chat.items({ turn = data.turn, kind = "notice" }) or {}) do
    if n.text == "cancelled" then return "stopped" end
  end
  return "interrupted"
end

function M.status(t, ctx)
  if not t.done then return halted(t, ctx) or "running" end
  local job = jobs.of(t)
  local state = job and jobs.state(job)
  if state == "running" or state == "failed" then return state end
  return M.outcome(t) or "done"
end

function M.tally(calls, ctx)
  local n = { failed = 0, stopped = 0, interrupted = 0 }
  for _, t in ipairs(calls) do
    local how = M.status(t, ctx)
    if n[how] then n[how] = n[how] + 1 end
  end
  return n
end

function M.agent_state(item, ctx)
  local a, state = require("bone.agents").call_state(item)
  local how = M.outcome(item) or not (a and a.status == "running") and halted(item, ctx)
  if how == "stopped" or how == "interrupted" then state = how end
  return a, state
end

local function anchored(l)
  local n, text = l:match("^(%d+)#%w%w|(.*)$")
  return tonumber(n), text
end

function M.read_rows(text, args)
  if text == "(empty file)" then return { { text = text, notice = true } } end
  local ls, notice = M.lines(text), nil
  local last = ls[#ls]
  if #ls > 1 and ls[#ls - 1] == "" and last and (
      last:match("^%[showing lines %d+%-%d+ of %d+; use offset to read more%]$")
      or last:match("^%[showing lines %d+%-%d+ of %d+; %d+ lines? not shown")
    ) then
    notice = table.remove(ls)
    table.remove(ls)
  end
  local legacy, has_anchor = true, false
  for _, l in ipairs(ls) do
    if anchored(l) then
      has_anchor = true
    elseif l ~= "" and not l:match("^%[lines %d+%-%d+ of %d+%]$") then
      legacy = false
    end
  end
  legacy = legacy and has_anchor
  local rows, next_n = {}, math.max(tonumber(args.offset) or 1, 1)
  for _, l in ipairs(ls) do
    local n, body
    if legacy then
      n, body = anchored(l)
    else
      n, body = next_n, l
      next_n = next_n + 1
    end
    rows[#rows + 1] = { n = n, text = body or l, notice = not n }
  end
  if notice then rows[#rows + 1] = { text = notice, notice = true } end
  return rows
end

function M.read_summary(rows, sep)
  local first, last, n = nil, nil, 0
  for _, r in ipairs(rows) do
    if r.n then first, last, n = first or r.n, r.n, n + 1 end
  end
  if n == 0 then return "0 lines" end
  return "lines " .. first .. "-" .. last .. sep .. n .. " read"
end

local DIFF_LIMIT = 200000

local function common_edges(a, b)
  local s = 0
  while s < #a and s < #b and a[s + 1] == b[s + 1] do s = s + 1 end
  local e = 0
  while e < #a - s and e < #b - s and a[#a - e] == b[#b - e] do e = e + 1 end
  return s, e
end

local function lcs_rows(a, b)
  local n, m = #a, #b
  local len = {}
  for i = 0, n do
    local row, prev = {}, len[i - 1]
    len[i] = row
    for j = 0, m do
      if i == 0 or j == 0 then
        row[j] = 0
      elseif a[i] == b[j] then
        row[j] = prev[j - 1] + 1
      else
        local up, left = prev[j], row[j - 1]
        row[j] = up > left and up or left
      end
    end
  end
  local rev, i, j = {}, n, m
  while i > 0 or j > 0 do
    if i > 0 and j > 0 and a[i] == b[j] then
      rev[#rev + 1] = { sign = " ", text = a[i] }
      i, j = i - 1, j - 1
    elseif j > 0 and (i == 0 or len[i][j - 1] >= len[i - 1][j]) then
      rev[#rev + 1] = { sign = "+", text = b[j] }
      j = j - 1
    else
      rev[#rev + 1] = { sign = "-", text = a[i] }
      i = i - 1
    end
  end
  local rows = {}
  for k = #rev, 1, -1 do rows[#rows + 1] = rev[k] end
  return rows
end

local function trim_context(rows, context)
  local keep, any = {}, false
  for i, r in ipairs(rows) do
    if r.sign ~= " " then
      any = true
      for j = math.max(1, i - context), math.min(#rows, i + context) do keep[j] = true end
    end
  end
  if not any then return {} end
  local out, skipped = {}, {}
  for i, r in ipairs(rows) do
    if keep[i] then
      if #out > 0 and #skipped > 1 then
        out[#out + 1] = { separator = true }
      elseif #out > 0 and #skipped == 1 then
        out[#out + 1] = skipped[1]
      end
      skipped = {}
      out[#out + 1] = r
    else
      skipped[#skipped + 1] = r
    end
  end
  return out
end

local function diff_lines(old, new, context)
  if old ~= "" and new ~= "" and (old:sub(-1) == "\n") ~= (new:sub(-1) == "\n") then
    old, new = old .. "\n", new .. "\n"
  end
  local a, b = M.lines(old), M.lines(new)
  local s, e = common_edges(a, b)
  local ma, mb = {}, {}
  for i = s + 1, #a - e do ma[#ma + 1] = a[i] end
  for i = s + 1, #b - e do mb[#mb + 1] = b[i] end
  if #ma == 0 and #mb == 0 then return {} end
  local mid
  if #ma * #mb <= DIFF_LIMIT then
    mid = lcs_rows(ma, mb)
  else
    mid = {}
    for _, t in ipairs(ma) do mid[#mid + 1] = { sign = "-", text = t } end
    for _, t in ipairs(mb) do mid[#mid + 1] = { sign = "+", text = t } end
  end
  local rows = {}
  for i = math.max(1, s - context + 1), s do rows[#rows + 1] = { sign = " ", text = a[i] } end
  for _, r in ipairs(mid) do rows[#rows + 1] = r end
  local tail = #a - e
  for i = tail + 1, math.min(#a, tail + context) do rows[#rows + 1] = { sign = " ", text = a[i] } end
  return trim_context(rows, context)
end

local function anchored_diff(out)
  local rows, delta, old_n = {}, 0, 0
  for _, l in ipairs(M.lines(out)) do
    local n, text = anchored(l)
    if n then
      old_n = n - delta
      rows[#rows + 1] = { n = old_n, sign = " ", text = text }
    elseif l:sub(1, 1) == "+" then
      n, text = anchored(l:sub(2))
      if n then
        delta = delta + 1
        rows[#rows + 1] = { n = n, sign = "+", text = text }
      end
    elseif l:sub(1, 1) == "-" then
      old_n = old_n + 1
      delta = delta - 1
      rows[#rows + 1] = { n = old_n, sign = "-", text = l:sub(2) }
    elseif l == "..." then
      rows[#rows + 1] = { separator = true }
    end
  end
  return rows
end

function M.edit_rows(item, context)
  local args = type(item.arguments) == "table" and item.arguments or {}
  local edits = type(args.edits) == "table" and args.edits
    or (type(args.old_string) == "string" and { args })
    or nil
  local rows, plus, minus, all = edits and {} or anchored_diff(output(item)), 0, 0, false
  for i, e in ipairs(edits or {}) do
    if i > 1 then rows[#rows + 1] = { separator = true } end
    for _, r in ipairs(diff_lines(e.old_string or "", e.new_string or "", context)) do rows[#rows + 1] = r end
    all = all or e.replace_all == true
  end
  for _, r in ipairs(rows) do
    if r.sign == "+" then plus = plus + 1 elseif r.sign == "-" then minus = minus + 1 end
  end
  return rows, plus, minus, #(edits or {}), all
end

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

function M.folds(item, ctx)
  local c = { summary = true, region = "chat", width = ctx and ctx.width or 80 }
  local content, has_view = M.view(item, c)
  if content and content.fold == false then return false end
  return not M.agent(item, c, content, has_view)
end

function M.own_phrase(t, width)
  local content = M.view(t, { summary = true, region = "chat", width = width })
  local s = content and content.summary or nil
  if type(s) ~= "string" or s == "" then
    return nil
  end
  local many = content.many
  return s, type(many) == "string" and many:find("%d", 1, true) and many or nil
end

function M.group(item, ctx)
  if not item.index or not M.folds(item, ctx) then return false end
  local i = item.index - 1
  local before = bone.chat.item(i)
  while before and before.kind == "reasoning" do
    i = i - 1
    before = bone.chat.item(i)
  end
  if before and before.kind == "tool" and M.folds(before, ctx) then return nil end
  local calls = {}
  for _, t in ipairs(bone.chat.items({ around = item.index, from = item.index, kind = { "tool", "reasoning" } })) do
    if t.kind == "tool" then
      if not M.folds(t, ctx) then break end
      calls[#calls + 1] = t
    end
  end
  return calls
end

return M
