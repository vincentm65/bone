local M = {}

local md = require("bone.desktop.markdown")
local nodes = require("bone.nodes")
local agents = require("bone.agents")
local jobs = require("bone.jobs")
local timing = require("bone.timing")
local keylabel = require("bone.keylabel")
local style = require("bone.nodes.style")
local widgets = require("bone.nodes.widgets")
local td = require("bone.tool_display")

local GUTTER_MAX = 5
local PREVIEW_MAX = 5
local FULL_MAX = 200
local EDIT_MAX = 24
local AGENT_MAX = 3
local PAD = { 5, 12 }

if not pcall(bone.o.info, "tool_detail") or not bone.o.info("tool_detail") then
  bone.o.define("tool_detail", "summary", {
    desc = "tool calls: summary, rows or full (" .. keylabel.for_action("tool_detail") .. ")",
    choices = { "summary", "rows", "full" },
    on_change = function() bone.ui.refresh() end,
  })
end

M.labels = {
  read_file = "Read", write_file = "Wrote", edit_file = "Edited", shell = "Ran",
  grep = "Searched", rg = "Searched", glob = "Listed", list_files = "Listed",
}

M.running_labels = {
  read_file = "Reading", write_file = "Writing", edit_file = "Editing", shell = "Running",
  grep = "Searching", rg = "Searching", glob = "Listing", list_files = "Listing",
}

local KEYS = { "path", "file_path", "command", "pattern", "query", "url", "task", "prompt" }

local function args_of(item)
  return type(item.arguments) == "table" and item.arguments or {}
end

local function without_cd(command)
  return command:match("^%s*cd%s[^;&|\n]+&&%s*(%S.*)$") or command:match("^%s*cd%s[^;&|\n]+[;\n]%s*(%S.*)$") or command
end

local function target(item, max, full)
  local a = args_of(item)
  if item.name == "shell" and td.shell_action(a) then return td.shell_action(a) end
  if item.name == "shell" and type(a.command) == "string" and not full then
    a = { command = without_cd(a.command) }
  end
  if not td.hints(item.name).title then
    for _, k in ipairs(KEYS) do
      if type(a[k]) == "string" and a[k] ~= "" then
        local v = a[k]:gsub("%s+", " ")
        return bone.util.short_path(v, (k == "path" or k == "file_path") and max or nil)
      end
    end
  end
  local v = td.target(item.name, a)
  if not v then return "" end
  if max and #v > max then v = bone.text and bone.text.truncate and bone.text.truncate(v, max) or v:sub(1, max) end
  return v
end
M.target = target

local function lines(text)
  local out = {}
  for line in ((text or ""):gsub("%s+$", "") .. "\n"):gmatch("(.-)\n") do out[#out + 1] = line end
  return out
end

local function trimmed_lines(text)
  local ls = lines(text)
  while #ls > 0 and ls[#ls]:match("^%s*$") do ls[#ls] = nil end
  while #ls > 0 and ls[1]:match("^%s*$") do table.remove(ls, 1) end
  return ls
end

local function cut_text(text, max)
  if #text <= max then return text end
  return (text:sub(1, max - 1):gsub("[\192-\255][\128-\191]*$", "")) .. "…"
end

local function anchored(l)
  local n, text = l:match("^(%d+)#%w%w|(.*)$")
  return tonumber(n), text
end

local function read_rows(text, args)
  if text == "(empty file)" then return { { text = text, notice = true } } end
  local ls, notice = lines(text), nil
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

local CONTEXT = 3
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

local function trim_context(rows)
  local keep, any = {}, false
  for i, r in ipairs(rows) do
    if r.sign ~= " " then
      any = true
      for j = math.max(1, i - CONTEXT), math.min(#rows, i + CONTEXT) do keep[j] = true end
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

local function diff_lines(old, new)
  local a, b = lines(old), lines(new)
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
  for i = math.max(1, s - CONTEXT + 1), s do rows[#rows + 1] = { sign = " ", text = a[i] } end
  for _, r in ipairs(mid) do rows[#rows + 1] = r end
  local tail = #a - e
  for i = tail + 1, math.min(#a, tail + CONTEXT) do rows[#rows + 1] = { sign = " ", text = a[i] } end
  return trim_context(rows)
end

local function row(text, hl)
  return { { text = (text:gsub("\t", "    ")), hl = hl } }
end

local function more_row(n)
  return { { text = "⋯ " .. n .. " more line" .. (n == 1 and "" or "s"), hl = "Dim" } }
end

local function head_tail(rows, expanded)
  if expanded or #rows <= GUTTER_MAX then return rows end
  return { rows[1], rows[2], more_row(#rows - 4), rows[#rows - 1], rows[#rows] }
end

local function head(rows, max, expanded)
  if expanded or #rows <= max then return rows end
  local out = {}
  for i = 1, max do out[i] = rows[i] end
  out[#out + 1] = more_row(#rows - max)
  return out
end

local function text_rows(text, hl)
  local out = {}
  for _, l in ipairs(trimmed_lines(text)) do out[#out + 1] = row(l, hl) end
  return out
end

local function band(rows)
  local spans = {}
  for i, r in ipairs(rows) do
    if i > 1 then spans[#spans + 1] = { text = "\n", hl = "ToolOutput" } end
    for _, s in ipairs(r) do spans[#spans + 1] = s end
  end
  return style.finish({
    padding = { 8, 12 },
    md.text(spans, { size = md.small_size - 1, font = "mono" }),
  })
end

local function diff_rows(args)
  local edits = type(args.edits) == "table" and args.edits
    or (type(args.old_string) == "string" and { args })
    or nil
  local rows, plus, minus, all = {}, 0, 0, false
  for i, e in ipairs(edits or {}) do
    if i > 1 then rows[#rows + 1] = { separator = true } end
    for _, r in ipairs(diff_lines(e.old_string or "", e.new_string or "")) do
      rows[#rows + 1] = r
      if r.sign == "+" then plus = plus + 1 elseif r.sign == "-" then minus = minus + 1 end
    end
    all = all or e.replace_all == true
  end
  return rows, plus, minus, #(edits or {}), all
end

local function diff_nodes(rows, cap, expanded)
  return { widgets.diff(rows, { cap = cap, expanded = expanded, size = md.small_size - 1 }) }
end

local toggled = {}
local last_detail

local function detail()
  local d = bone.o.tool_detail
  d = (d == "rows" or d == "full") and d or "summary"
  if d ~= last_detail then
    toggled = {}
    last_detail = d
  end
  return d
end

local function tool_key(item)
  local s = bone.chat.session()
  return (s and s.session_id or "") .. ":" .. tostring(item.key or item.id)
end

local function run_key(item)
  return tool_key(item) .. ":run"
end

local function lead_slot(glyph)
  return { width = 16, shrink = 0, direction = "row", justify = "center", align = "center", glyph }
end

local icons = require("bone.nodes.icons")

local function state_icon(running, failed)
  if running then return widgets.spinner(16) end
  if failed then return icons.node("close", { size = 14, hl = "ToolError" }) end
  return icons.node("check", { size = 14, hl = "ToolDone" })
end

local function dot(item)
  return lead_slot(state_icon(not item.done, td.outcome(item)))
end

local started = {}
local ticking = {}

local function running_for(t, line)
  local key = tool_key(t)
  started[key] = t.started_at or started[key] or bone.now()
  local line_key = tool_key(line)
  if line.index and not ticking[line_key] then
    ticking[line_key] = true
    local index = line.index
    bone.defer(1000, function()
      ticking[line_key] = nil
      local now = bone.chat.item(index)
      if now and tool_key(now) == line_key then bone.chat.redraw(index) end
    end)
  end
  return math.max(0, (bone.now() - started[key]) / 1000)
end

local function line(lead, spans, meta, wrap, tail)
  local text = md.text(spans, { size = md.small_size })
  text.shrink = 1
  if not wrap then text.wrap, text.text_overflow = false, "ellipsis" end
  local out = { direction = "row", align = "center", gap = 8, padding = PAD, lead, text, { grow = 1 } }
  if meta and #meta > 0 then
    local m = md.text(meta, { size = style.size.small })
    m.wrap = false
    out[#out + 1] = m
  end
  if tail then out[#out + 1] = tail end
  return out
end

local function frame(head, body)
  local node = {
    direction = "column", radius = style.radius.md, overflow = "visible", cursor = "pointer",
    border = 1, border_color = "transparent", hover = { border_color = "PromptBorder" },
    transition = style.motion.base, head,
  }
  if body and #body > 0 then
    node.bg = "CodeBlock"
    node[#node + 1] = { height = 1, bg = style.alpha("PromptBorder", "80", "fg", "#3a3a3a80") }
    nodes.append(node, body)
  end
  return style.finish(node)
end

local function line_spans(line, hl)
  if type(line) == "string" then return { { text = line, hl = hl } } end
  local out = {}
  for _, s in ipairs(line or {}) do
    if type(s) == "string" then
      out[#out + 1] = { text = s, hl = hl }
    elseif type(s) == "table" and s.fill == nil then
      out[#out + 1] = { text = s.text or s[1] or "", hl = s.hl or s[2] or hl }
    end
  end
  return out
end

local function result_nodes(item, text, expanded)
  if item.is_error then return head_tail(text_rows(text, "ToolError"), expanded) end
  local kind = td.kind(item.name, text)
  if kind == "markdown" then
    local paras = {}
    local opts = { size = md.small_size, indent = 12, redraw = function() bone.chat.redraw(item.index) end }
    for i, n in ipairs(md.nodes(text, "ToolOutput", opts)) do
      if not expanded and i > AGENT_MAX then break end
      paras[#paras + 1] = n
    end
    return nil, paras
  end
  local rows = {}
  if kind == "json" then
    for _, l in ipairs(td.json_lines(td.decode(text))) do rows[#rows + 1] = row(l, "ToolOutput") end
  else
    rows = text_rows(text, "ToolOutput")
  end
  return expanded and head(rows, FULL_MAX, false) or head(rows, PREVIEW_MAX, false)
end

local function report_node(paras)
  local report = { direction = "column", padding = { 2, 12, 8, 0 } }
  nodes.append(report, paras)
  return report
end

local function custom_card(item, content, expanded)
  if content.node then return { content.node } end
  local title = content.title or item.name
  if not (type(title) == "table" and type(title[1]) == "table" and type(title[1][1]) == "table") then
    title = { title }
  end
  local rows = {}
  for i, t in ipairs(title) do
    if i > 1 then rows[#rows + 1] = line_spans(t, "ToolName") end
  end
  for _, l in ipairs(content.lines or {}) do rows[#rows + 1] = line_spans(l, "ToolOutput") end
  local under = {}
  if #rows > 0 then under[1] = band(rows) end
  local text
  if content.output then
    text = type(content.output) == "string" and content.output or (item.done and td.text(item)) or nil
  elseif item.is_error and #rows == 0 then
    text = td.text(item)
  end
  if text then
    local body, paras = result_nodes(item, text, expanded)
    if body and #body > 0 then under[#under + 1] = band(body) end
    if paras and #paras > 0 then under[#under + 1] = report_node(paras) end
  end
  local more = not expanded and #under > 0 and icons.node("chevron_right", { size = 12, hl = "Dim" }) or nil
  return { frame(line(dot(item), line_spans(title[1], "ToolName"), nil, nil, more), #under > 0 and under or nil) }
end

local function agent_card(item, expanded, width, spec)
  local a, state = agents.call_state(item)
  local name = a and a.name or spec.name or "agent"
  local task = spec.task and spec.task:match("%S") and spec.task:gsub("%s+", " ") or name
  local title = {
    { text = "Agent", hl = "ToolName", medium = true },
    { text = "  " .. task, hl = "ToolPath" },
  }
  local meta = {}
  local function extra(text, hl)
    if #meta > 0 then meta[#meta + 1] = { text = " · ", hl = "Dim" } end
    meta[#meta + 1] = { text = text, hl = hl or "Dim" }
  end
  if task ~= name then extra(name) end
  local usage = a and require("bone.usage").of(a.id)
  if usage and usage.model then extra(usage.model) end
  if state == "running" and a and a.step then extra(a.step) end
  local tokens = math.max(usage and (usage.input or 0) + (usage.output or 0) or 0,
    a and a.tokens + (a.extra_tokens or 0) or 0)
  if tokens > 0 then extra(bone.util.tokens(tokens) .. " tok") end
  if a and not a.started_at and state ~= "running" then agents.report(a) end
  local ms
  if a and a.started_at then
    ms = (state == "running" and bone.now() or a.finished_at or bone.now()) - a.started_at
  elseif a and a.took_ms then
    ms = a.took_ms
  elseif item.duration_ms and item.duration_ms >= 1000 then
    ms = item.duration_ms
  end
  if ms and ms >= 1000 then extra(bone.util.duration(ms / 1000)) end
  if state == "failed" then
    extra(a and a.status == "cancelled" and "stopped" or "failed", "ToolError")
  end
  if state == "running" or (usage and not usage.loaded) then running_for(item, item) end

  local under = {}
  if expanded or detail() ~= "summary" then
    local text = a and agents.report(a)
    if not text and not a then text = item.output end
    if text and text:match("%S") then
      local report = { direction = "column", padding = { 2, 12, 8, 0 } }
      local opts = { size = md.small_size, indent = 12, redraw = function() bone.chat.redraw(item.index) end }
      for i, n in ipairs(md.nodes(text, state == "failed" and "ToolError" or "ToolOutput", opts)) do
        if not expanded and i > AGENT_MAX then break end
        report[#report + 1] = n
      end
      under[1] = report
    end
  end
  local more = not expanded and #under > 0 and icons.node("chevron_right", { size = 12, hl = "Dim" }) or nil
  local lead = lead_slot(state_icon(state == "running", state == "failed"))
  local head = line(lead, title, meta, expanded, more)
  if a then head.on_click = function() bone.api.open_session(a.id) end end
  return { frame(head, under) }
end

local function card(item, expanded, width)
  local ctx = { width = width, region = "chat", tool_expanded = expanded }
  local content, has_view = td.view(item, ctx)
  local spec = td.agent(item, ctx, content, has_view)
  if spec then return agent_card(item, expanded, width, spec) end
  if content then return custom_card(item, content, expanded) end
  local failed = item.is_error
  local a = args_of(item)
  local name = item.name
  local hint = td.hints(name)
  local function cap(s) return type(s) == "string" and s ~= "" and (s:sub(1, 1):upper() .. s:sub(2)) or nil end
  local label = (not item.done and (M.running_labels[name] or cap(hint.running)))
    or M.labels[name] or cap(hint.summary) or name
  local job = jobs.of(item)
  local job_state = job and jobs.state(job)
  local what = target(item, not expanded and math.min(60, math.max(24, width - 40)) or nil, expanded)
  local title = { { text = label, hl = "ToolName", medium = true } }
  if what ~= "" then
    if name == "shell" then
      title[#title + 1] = { text = "  ", hl = "ToolArgs" }
      title[#title + 1] = { text = what, hl = "ToolArgs", font = "mono", size = md.small_size - 1 }
    else
      title[#title + 1] = { text = "  " .. what, hl = "ToolPath" }
    end
  end
  local meta = {}
  local function extra(text, hl)
    if #meta > 0 then meta[#meta + 1] = { text = " · ", hl = "Dim" } end
    meta[#meta + 1] = { text = text, hl = hl or "Dim" }
  end

  local body, paras = nil, nil
  local out = item.output or ""
  local ok = item.done and not failed
  local shown = td.text(item)
  if failed then
    body = head_tail(text_rows(shown, "ToolError"), expanded)
  elseif job then
    if job_state == "failed" then extra(jobs.line(job, job_state):match("^%S+ %S+") or "failed", "ToolError") end
    if job_state == "running" then running_for(item, item) end
    body = { row(jobs.line(job, job_state), job_state == "failed" and "ToolError" or "ToolOutput") }
  elseif name == "shell" then
    local text, code = td.split_exit_code(item.done and out or (item.live or ""))
    if code and code ~= 0 then extra("exit " .. code, "ToolError") end
    body = head_tail(text_rows(text, code and code ~= 0 and "ToolError" or "ToolOutput"), expanded)
  elseif name == "read_file" then
    local rows = ok and read_rows(out, a) or {}
    if ok then extra(td.read_summary(rows, " · ")) end
    if ok and expanded then
      body = {}
      for _, r in ipairs(rows) do
        if r.n then
          body[#body + 1] = { { text = string.format("%4d  ", r.n), hl = "ToolGutter" }, { text = r.text:gsub("\t", "    "), hl = "ToolOutput" } }
        else
          body[#body + 1] = row(r.text, "Dim")
        end
      end
    end
  elseif name == "write_file" then
    local content = trimmed_lines(a.content or "")
    if ok then extra("+" .. td.plural(#content, "line"), "DiffAdd") end
    if ok and expanded then
      local rows = {}
      for _, l in ipairs(content) do rows[#rows + 1] = { sign = "+", text = l } end
      paras = diff_nodes(rows, #rows, true)
    end
  elseif name == "edit_file" then
    local rows, plus, minus, n, all = diff_rows(a)
    if ok or not item.done then
      extra("(")
      meta[#meta + 1] = { text = "+" .. plus, hl = "DiffAdd" }
      meta[#meta + 1] = { text = " −" .. minus, hl = "DiffDelete" }
      meta[#meta + 1] = { text = ")", hl = "Dim" }
      if n > 1 then extra(td.plural(n, "edit")) end
      if all then extra("replace all") end
      if expanded then paras = diff_nodes(rows, EDIT_MAX, true) end
    end
  else
    local _, key = td.target(name, a)
    if not td.hints(name).title then
      for _, k in ipairs(KEYS) do
        if type(a[k]) == "string" and a[k] ~= "" then key = k break end
      end
    end
    local rest = td.preview(name, a, { skip = key, max = not expanded and 32 or nil })
    if rest ~= "" then
      if not expanded then rest = cut_text(rest, math.max(math.floor(width / 3), 24)) end
      extra(rest)
    end
    if ok then body, paras = result_nodes(item, shown, expanded) end
  end

  if item.done then started[tool_key(item)] = nil end
  if item.duration_ms and item.duration_ms >= 1000 then
    extra(bone.util.duration(item.duration_ms / 1000))
  elseif not item.done then
    local secs = running_for(item, item)
    if secs >= 1 then extra(bone.util.duration(math.floor(secs))) end
  end
  local under = {}
  if body and #body > 0 then under[1] = band(body) end
  if paras and #paras > 0 then
    if name == "write_file" or name == "edit_file" then
      nodes.append(under, paras)
    else
      under[#under + 1] = report_node(paras)
    end
  end
  local more = not expanded and #under > 0 and icons.node("chevron_right", { size = 12, hl = "Dim" }) or nil
  local lead = job and lead_slot(state_icon(job_state == "running", job_state == "failed")) or dot(item)
  return { frame(line(lead, title, meta, expanded, more), under) }
end

local function foldable(t, width)
  return td.folds(t, { width = width })
end

local function own_phrase(t, width)
  local content = td.view(t, { summary = true, region = "chat", width = width })
  local s = content and content.summary or nil
  if type(s) ~= "string" or s == "" then return nil end
  local many = content.many
  return s, type(many) == "string" and many:find("%d", 1, true) and many or nil
end

local COMMAND_MAX = 60

local function cut(text, max)
  if #text <= max then return text end
  return (text:sub(1, max - 1):gsub("[\192-\255][\128-\191]*$", "")) .. "…"
end

local function live(t)
  local job = t.done and jobs.of(t)
  return not t.done or (job and jobs.state(job) == "running") or false
end

local function summary(calls, width)
  local order, seen = {}, {}
  local function bump(key, t, phrase, unique)
    local s = seen[key]
    if not s then
      s = { phrase = phrase, n = 0, calls = 0, unique = {}, first = t, running = false, plus = 0, minus = 0 }
      seen[key] = s
      order[#order + 1] = s
    end
    s.calls = s.calls + 1
    s.running = s.running or live(t)
    if unique then
      if not s.unique[unique] then
        s.unique[unique] = true
        s.n = s.n + 1
      end
    else
      s.n = s.n + 1
    end
  end
  local function said(text) return { text = text, hl = "ToolArgs" } end
  local function files(done, doing)
    return function(s)
      local verb = s.running and doing or done
      local path = s.n == 1 and target(s.first, 48) or ""
      return { said(verb .. " " .. (path ~= "" and path or td.plural(s.n, "file"))) }
    end
  end
  for _, t in ipairs(calls) do
    local path = args_of(t).path
    local own, many = own_phrase(t, width)
    if own then
      bump(many and "many:" .. many or "own:" .. own, t, function(s)
        if many and s.n > 1 then return { said((many:gsub("%%d", tostring(s.n), 1))) } end
        return { said(own .. (s.calls > 1 and " " .. s.calls .. " times" or "")) }
      end, many and own or nil)
    elseif t.name == "read_file" then
      bump("read", t, files("read", "reading"), type(path) == "string" and path or t.id)
    elseif t.name == "write_file" then
      bump("write", t, files("wrote", "writing"), type(path) == "string" and path or t.id)
    elseif t.name == "edit_file" then
      bump("edit", t, function(s)
        local verb = s.running and "editing" or "edited"
        local one = s.n == 1 and target(s.first, 48) or ""
        return { said(verb .. " " .. (one ~= "" and one or td.plural(s.n, "file"))) }
      end, type(path) == "string" and path or t.id)
      local s = seen.edit
      local _, p, m = diff_rows(args_of(t))
      s.plus, s.minus = s.plus + p, s.minus + m
    elseif t.name == "shell" then
      bump("shell", t, function(s)
        local verb = s.running and "running" or "ran"
        local command = s.n == 1 and target(s.first) or ""
        if command == "" then return { said(verb .. " " .. td.plural(s.n, "shell command")) } end
        return { said(verb .. " "),
          { text = cut(command, COMMAND_MAX), hl = "ToolArgs", font = "mono", size = md.small_size - 1 } }
      end)
    else
      bump("tool:" .. t.name, t, function(s)
        return { said(td.phrase(t.name, args_of(s.first), s.n, s.running)) }
      end)
    end
  end
  local spans = {}
  for _, s in ipairs(order) do
    if s ~= seen.edit then
      if #spans > 0 then spans[#spans + 1] = said(", ") end
      for _, span in ipairs(s.phrase(s)) do spans[#spans + 1] = span end
    end
  end
  local edit = seen.edit
  if edit and edit.n > 0 then
    if #spans > 0 then spans[#spans + 1] = said(", ") end
    for _, span in ipairs(edit.phrase(edit)) do spans[#spans + 1] = span end
    if edit.plus > 0 or edit.minus > 0 then
      spans[#spans + 1] = said(" (")
      spans[#spans + 1] = { text = "+" .. edit.plus, hl = "DiffAdd" }
      spans[#spans + 1] = said(" ")
      spans[#spans + 1] = { text = "−" .. edit.minus, hl = "DiffDelete" }
      spans[#spans + 1] = said(")")
    end
  end
  if spans[1] then spans[1].text = spans[1].text:sub(1, 1):upper() .. spans[1].text:sub(2) end
  local failed = 0
  for _, t in ipairs(calls) do
    local job = jobs.of(t)
    if td.outcome(t) or (job and jobs.state(job) == "failed") then failed = failed + 1 end
  end
  return spans, failed
end

local function summary_nodes(item, width)
  if not item.index or not foldable(item, width) then return false end
  local i = item.index - 1
  local before = bone.chat.item(i)
  while before and before.kind == "reasoning" do
    i = i - 1
    before = bone.chat.item(i)
  end
  if before and before.kind == "tool" and foldable(before, width) then return nil end
  local stretch = {}
  for _, t in ipairs(bone.chat.items({ around = item.index, from = item.index, kind = { "tool", "reasoning" } })) do
    if t.kind == "tool" then
      if not foldable(t, width) then break end
      stretch[#stretch + 1] = t
    end
  end
  local now = td.activity(stretch, live)
  local ms = 0
  for _, t in ipairs(now.finished) do
    local job = jobs.of(t)
    ms = ms + (job and job.elapsed_ms or t.duration_ms or 0)
    started[tool_key(t)] = nil
  end
  local spans, failed = summary(now.finished, width)
  if failed > 0 then
    spans[#spans + 1] = { text = ", ", hl = "ToolArgs" }
    spans[#spans + 1] = { text = failed .. " failed", hl = "ToolError" }
  end
  local open = toggled[run_key(item)]
  local head = { direction = "row", align = "center", gap = 8, padding = PAD,
    lead_slot(state_icon(now.open, failed == #now.finished)) }
  local function say(s)
    local text = md.text(s, { size = md.small_size })
    text.shrink, text.wrap, text.text_overflow = 1, false, "ellipsis"
    head[#head + 1] = text
  end
  if #spans > 0 then say(spans) end
  local meta = {}
  local secs = ms / 1000
  if now.current then
    local doing = now.goal and { { text = now.goal, hl = "ToolArgs" } } or summary({ now.current }, width)
    if #spans > 0 then head[#head + 1] = md.text({ { text = "·", hl = "Dim" } }, { size = md.small_size }) end
    say(doing)
    if now.more > 0 then meta[1] = { text = now.more .. " more", hl = "Dim", font = "mono" } end
    secs = math.floor(running_for(now.current, item))
  end
  if (now.current and secs >= 1) or (not now.open and ms >= 100) then
    if #meta > 0 then meta[#meta + 1] = { text = " · ", hl = "Dim", font = "mono" } end
    meta[#meta + 1] = { text = bone.util.duration(secs), hl = "Dim", font = "mono" }
  end
  if #meta > 0 then
    local m = md.text(meta, { size = style.size.micro })
    m.wrap = false
    head[#head + 1] = m
  end
  head[#head + 1] = icons.node(open and "chevron_down" or "chevron_right", { size = 13, hl = "Dim" })
  local paras = { frame(head) }
  if open then
    local calls = {
      direction = "column", gap = 4, margin = { 2, 0, 0, PAD[2] + 4 }, padding = { 0, 0, 0, 8 },
      border = { 0, 0, 0, 1 }, border_color = "PromptBorder",
    }
    for _, t in ipairs(stretch) do
      local call = bone.chat.item(t.index, { full = true })
      local key = tool_key(call)
      local one = card(call, toggled[key] or false, width)[1]
      one.on_click = function() M.toggle(item, key) end
      calls[#calls + 1] = one
    end
    paras[#paras + 1] = style.finish(calls)
  end
  return paras
end

function M.view(item, ctx)
  local mode = detail()
  local paras = false
  if mode == "summary" then paras = summary_nodes(item, ctx.width) end
  if paras == nil then return nil end
  local key = paras and run_key(item) or tool_key(item)
  if paras == false then paras = card(item, M.expanded(item), ctx.width) end
  local text = timing.footer(item, ctx)
  if text then
    paras[#paras + 1] = md.text({ { text, "Dim" } }, { size = md.small_size, gap = 10 })
  end
  local fallback = { { { (M.labels[item.name] or item.name) .. " " .. target(item), "ToolName" } } }
  local node = style.finish({
    direction = "column", margin = { 3, 0, 3, 0 }, id = "tool-view:" .. tool_key(item),
    transition = { duration = style.motion.slow, easing = "ease-out", height = true },
  })
  nodes.append(node, paras)
  return { node = node, lines = fallback, click = function() M.toggle(item, key) end }
end

function M.toggle(item, key)
  detail()
  key = key or tool_key(item)
  toggled[key] = not toggled[key] or nil
  bone.chat.redraw(item.index)
end

function M.expanded(item)
  return (detail() == "full") ~= (toggled[tool_key(item)] or false)
end

local next_detail = { summary = "rows", rows = "full", full = "summary" }
bone.keymap.set(keylabel.binding("tool_detail"), function()
  bone.o.tool_detail = next_detail[bone.o.tool_detail] or "rows"
  bone.settings.set("gui.tool_detail", bone.o.tool_detail)
end)

return M
