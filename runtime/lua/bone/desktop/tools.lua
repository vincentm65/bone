-- The desktop library's tool calls, folded the way the TUI's are
-- (bone.o.tool_detail, ctrl+t, a click): "summary" folds each run of calls
-- into one line ("Read 3 files, ran 2 shell commands") that a click opens
-- to a folded card per call, each opened in turn by a click; "rows" is a card per
-- call with its output cut short (shell output to its first and last two
-- lines, other output to its first five), "full" shows everything. Edits
-- show their diff when opened (condensed: just the +/- counts) and failures
-- their output. A call with nothing to
-- show is one line (a status dot, what it did, on what, and its details at
-- the right); one with output is a card, that line as its head over a
-- hairline and the output, diff or report in monospace under it.
local M = {}

local md = require("bone.desktop.markdown")
local nodes = require("bone.nodes")
local agents = require("bone.agents")
local jobs = require("bone.jobs")
local timing = require("bone.timing")
local keylabel = require("bone.keylabel")
local style = require("bone.nodes.style")
local widgets = require("bone.nodes.widgets")
-- Hints tools declare (main argument, output kind, phrases), shared with the TUI.
local td = require("bone.tool_display")

local GUTTER_MAX = 5 -- shell output rows before the first 2, "⋯ N more", last 2
local PREVIEW_MAX = 5 -- other output rows
local FULL_MAX = 200 -- other output rows when expanded
local EDIT_MAX = 24 -- diff rows of an edit
local AGENT_MAX = 3 -- paragraphs of a sub-agent's report
local PAD = { 5, 12 } -- a call's line, and a card's head

if not pcall(bone.o.info, "tool_detail") or not bone.o.info("tool_detail") then
  bone.o.define("tool_detail", "summary", {
    desc = "tool calls: summary, rows or full (" .. keylabel.for_action("tool_detail") .. ")",
    choices = { "summary", "rows", "full" },
    on_change = function() bone.ui.refresh() end,
  })
end

--- What a call's title says it did, by tool name.
M.labels = {
  read_file = "Read", write_file = "Wrote", edit_file = "Edited", shell = "Ran",
  grep = "Searched", rg = "Searched", glob = "Listed", list_files = "Listed",
}

--- The same while the call runs.
M.running_labels = {
  read_file = "Reading", write_file = "Writing", edit_file = "Editing", shell = "Running",
  grep = "Searching", rg = "Searching", glob = "Listing", list_files = "Listing",
}

local KEYS = { "path", "file_path", "command", "pattern", "query", "url", "task", "prompt" }

local function args_of(item)
  return type(item.arguments) == "table" and item.arguments or {}
end

-- What the call acted on, relative to the session's folder; a path cut to
-- `max` characters when there is one.
local function target(item, max)
  local a = args_of(item)
  -- A tool that names its main argument (display.title) is taken at its word.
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

-- ---- text ------------------------------------------------------------------

local function lines(text)
  local out = {}
  for line in ((text or ""):gsub("%s+$", "") .. "\n"):gmatch("(.-)\n") do out[#out + 1] = line end
  return out
end

-- Lines without blank ones at either end.
local function trimmed_lines(text)
  local ls = lines(text)
  while #ls > 0 and ls[#ls]:match("^%s*$") do ls[#ls] = nil end
  while #ls > 0 and ls[1]:match("^%s*$") do table.remove(ls, 1) end
  return ls
end

local function plural(n, noun)
  return n .. " " .. noun .. (n == 1 and "" or "s")
end

-- Text cut to `max` bytes, "…" at its end (not mid-character).
local function cut_text(text, max)
  if #text <= max then return text end
  return (text:sub(1, max - 1):gsub("[\192-\255][\128-\191]*$", "")) .. "…"
end

-- The shell tool ends its output with "[exit code: N]".
local function split_exit_code(text)
  local t = (text or ""):gsub("%s+$", "")
  local body, last = t:match("^(.*)\n([^\n]*)$")
  if not body then body, last = "", t end
  local code = last:match("^%[exit code: (%-?%d+)%]$")
  if not code then body = text or "" end
  if body:match("^%s*%(no output%)%s*$") then body = "" end
  return body, tonumber(code)
end

-- Stored legacy read_file rows are "LINE#HASH|text".
local function anchored(l)
  local n, text = l:match("^(%d+)#%w%w|(.*)$")
  return tonumber(n), text
end

-- read_file's output as rows { n, text, notice }: numbered lines, and the
-- notices around them (an empty file, a cut-short read).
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

local function read_summary(rows)
  local first, last, n = nil, nil, 0
  for _, r in ipairs(rows) do
    if r.n then first, last, n = first or r.n, r.n, n + 1 end
  end
  if n == 0 then return "0 lines" end
  return "lines " .. first .. "-" .. last .. " · " .. n .. " read"
end

-- Unchanged lines kept around a change. A longer gap is a hunk break.
local CONTEXT = 3
-- Past this many line pairs, fall back to one hunk instead of a full diff.
local DIFF_LIMIT = 200000

local function common_edges(a, b)
  local s = 0
  while s < #a and s < #b and a[s + 1] == b[s + 1] do s = s + 1 end
  local e = 0
  while e < #a - s and e < #b - s and a[#a - e] == b[#b - e] do e = e + 1 end
  return s, e
end

-- Line diff, deletions before additions where a line was replaced.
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

-- Changes, with CONTEXT lines around each. One omitted line is shown (an
-- ellipsis would be no shorter); a longer omission is "···".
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

-- Changed lines, with a little unchanged text around them in sign " ".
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

-- ---- rows ------------------------------------------------------------------
-- A body is a list of rows, each a list of spans; it is drawn as one
-- monospace text, so it selects as one.

local function row(text, hl)
  return { { text = (text:gsub("\t", "    ")), hl = hl } }
end

local function more_row(n)
  return { { text = "⋯ " .. n .. " more line" .. (n == 1 and "" or "s"), hl = "Dim" } }
end

-- The first and last two rows, "⋯ N more lines" between, unless expanded.
local function head_tail(rows, expanded)
  if expanded or #rows <= GUTTER_MAX then return rows end
  return { rows[1], rows[2], more_row(#rows - 4), rows[#rows - 1], rows[#rows] }
end

-- The first `max` rows, "⋯ N more lines" after them, unless expanded.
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

-- Rows as one monospace text, padded as a card's body.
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

-- An edit's changed lines: "- old", "+ new", grey context around them,
-- and a separator between the edits of a batch.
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

-- A card's body of diff rows (bone.nodes.widgets.diff), cut to `cap` rows
-- unless expanded.
local function diff_nodes(rows, cap, expanded)
  return { widgets.diff(rows, { cap = cap, expanded = expanded, size = md.small_size - 1 }) }
end

-- ---- cards -----------------------------------------------------------------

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

-- Item keys are stable within a chat, but can repeat in another session.
local function tool_key(item)
  local s = bone.chat.session()
  return (s and s.session_id or "") .. ":" .. tostring(item.key or item.id)
end

-- A summary line's own key: its first call can be opened on its own too.
local function run_key(item)
  return tool_key(item) .. ":run"
end

-- The status dot: running, done or failed.
-- A line's lead in a slot of one width, so the labels after a dot and
-- after a chevron start at the same x.
local function lead_slot(glyph)
  return { width = 16, shrink = 0, direction = "row", justify = "center", align = "center", glyph }
end

local icons = require("bone.nodes.icons")

-- What a call came to as an icon: a check, a cross, or a spinner while it runs.
local function state_icon(running, failed)
  if running then return widgets.spinner(16) end
  if failed then return icons.node("close", { size = 14, hl = "ToolError" }) end
  return icons.node("check", { size = 14, hl = "ToolDone" })
end

local function dot(item)
  return lead_slot(state_icon(not item.done, item.is_error))
end

-- When each running call was first seen, by key. The core sends no start
-- time, so a call's time so far counts from here (from when the chat
-- opened, for one already running then).
local started = {}
-- The lines that are drawn again in a second, so their time goes on.
local ticking = {}

-- How long running call `t` has run, in seconds. `line` (the item that
-- draws it) is drawn again in a second, once however many calls it holds.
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

-- A call's line: `lead` (its dot), what it did (`spans`), and `meta` at the
-- right. Cut to the width unless `wrap`.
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

-- A call as a node: its line alone, or a card of it over `body` (nodes)
-- below a hairline. Outlined under the pointer, as a click opens or folds it.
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

-- A TUI line (a string, `{ "text", "Group" }`, `{ fill = … }`) as spans.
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

-- A result as a call's card shows it: JSON as rows, Markdown when the tool
-- says so (paragraphs), else text, cut to PREVIEW_MAX rows folded and
-- FULL_MAX opened; an error as text in the error color. Returns rows for a
-- band, or paragraph nodes as its second result.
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

-- Paragraph nodes as a card's report: padded the way its text is.
local function report_node(paras)
  local report = { direction = "column", padding = { 2, 12, 8, 0 } }
  nodes.append(report, paras)
  return report
end

-- A call `bone.ui.tool_views[name]` draws: its `title` (a line, or a list
-- of them) in the window's font, and its `lines` in monospace under it;
-- with `output`, the result (or that text) the way other calls show theirs;
-- or a `node` of its own. An error shows when nothing else is under it.
local function custom_card(item, content, expanded)
  if content.node then return { content.node } end
  -- A list of lines, as the TUI tells them from one line.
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

-- A sub-agent: one line, what it does and at the right its name, model,
-- step, tokens and time, live while it works (it works on after its call
-- returns). Folded ("summary") that is all; otherwise its report, the
-- agent's last answer, under it. `spec` is td.agent's { task, name }.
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
  -- An agent from before a restart has no clock of this run: its report's
  -- fetch says how long it took.
  if a and not a.started_at and state ~= "running" then agents.report(a) end
  local ms
  if a and a.started_at then
    ms = (state == "running" and bone.now() or a.finished_at or bone.now()) - a.started_at
  elseif a and a.took_ms then
    ms = a.took_ms
  elseif item.duration_ms and item.duration_ms >= 1000 then
    ms = item.duration_ms -- a call that waited for its agent (older chats)
  end
  if ms and ms >= 1000 then extra(bone.util.duration(ms / 1000)) end
  if state == "failed" then
    extra(a and a.status == "cancelled" and "stopped" or "failed", "ToolError")
  end
  -- Drawn again in a second while it works, or its model is still loading.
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
  return { frame(line(lead, title, meta, expanded, more), under) }
end

--- The nodes of one call: its title, then its body. `expanded`: all of the
--- output, not the folded form.
local function card(item, expanded, width)
  -- The tool's own view, if it has one; a sub-agent (its view's `agent`,
  -- or a call that started an agent session) is drawn as one.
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
  -- A background job the call started stands for it until it ends.
  local job = jobs.of(item)
  local job_state = job and jobs.state(job)
  -- Room for the label, the extras and the mark besides the path.
  local what = target(item, not expanded and math.min(60, math.max(24, width - 40)) or nil)
  local title = { { text = label, hl = "ToolName", medium = true } }
  if what ~= "" then
    if name == "shell" then
      -- A command in the font it is typed in, a step smaller to sit level
      -- with the label, and quiet: green would read as "it worked".
      title[#title + 1] = { text = "  ", hl = "ToolArgs" }
      title[#title + 1] = { text = what, hl = "ToolArgs", font = "mono", size = md.small_size - 1 }
    else
      title[#title + 1] = { text = "  " .. what, hl = "ToolPath" }
    end
  end
  -- Details at the right, "·" between.
  local meta = {}
  local function extra(text, hl)
    if #meta > 0 then meta[#meta + 1] = { text = " · ", hl = "Dim" } end
    meta[#meta + 1] = { text = text, hl = hl or "Dim" }
  end

  local body, paras = nil, nil -- rows as one band; or nodes as they are
  local out = item.output or ""
  local ok = item.done and not failed
  -- What other tools show: the result's display text, else its output.
  local shown = td.text(item)
  if failed then
    body = head_tail(text_rows(shown, "ToolError"), expanded)
  elseif job then
    if job_state == "failed" then extra(jobs.line(job, job_state):match("^%S+ %S+") or "failed", "ToolError") end
    if job_state == "running" then running_for(item, item) end
    body = { row(jobs.line(job, job_state), job_state == "failed" and "ToolError" or "ToolOutput") }
  elseif name == "shell" then
    local text, code = split_exit_code(item.done and out or (item.live or ""))
    if code and code ~= 0 then extra("exit " .. code, "ToolError") end
    body = head_tail(text_rows(text, code and code ~= 0 and "ToolError" or "ToolOutput"), expanded)
  elseif name == "read_file" then
    local rows = ok and read_rows(out, a) or {}
    if ok then extra(read_summary(rows)) end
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
    if ok then extra("+" .. plural(#content, "line"), "DiffAdd") end
    if ok and expanded then
      local rows = {}
      for _, l in ipairs(content) do rows[#rows + 1] = { sign = "+", text = l } end
      paras = diff_nodes(rows, #rows, true)
    end
    -- Condensed: the stub line only, "+N lines" in the add color.
  elseif name == "edit_file" then
    local rows, plus, minus, n, all = diff_rows(a)
    if ok or not item.done then
      -- "(+2 −1)", the amounts in the diff colors.
      extra("(")
      meta[#meta + 1] = { text = "+" .. plus, hl = "DiffAdd" }
      meta[#meta + 1] = { text = " −" .. minus, hl = "DiffDelete" }
      meta[#meta + 1] = { text = ")", hl = "Dim" }
      if n > 1 then extra(plural(n, "edit")) end
      if all then extra("replace all") end
      -- Condensed: the stub line only (the counts carry the edit's size,
      -- in the diff colors); the diff appears when the card is opened.
      if expanded then paras = diff_nodes(rows, EDIT_MAX, true) end
    end
  else
    -- Anything else: its other arguments as a short key=value preview at
    -- the right; its output as JSON rows, Markdown when the tool says so,
    -- else text, cut to FULL_MAX rows even when expanded.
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
    -- A report is paragraphs; a diff fills the card itself.
    if name == "write_file" or name == "edit_file" then
      nodes.append(under, paras)
    else
      under[#under + 1] = report_node(paras)
    end
  end
  -- A folded card with output under it shows the same mark the summary's
  -- line does, so a cut short (or "…") row reads as one you can open.
  local more = not expanded and #under > 0 and icons.node("chevron_right", { size = 12, hl = "Dim" }) or nil
  local lead = job and lead_slot(state_icon(job_state == "running", job_state == "failed")) or dot(item)
  return { frame(line(lead, title, meta, expanded, more), under) }
end

-- ---- summaries -------------------------------------------------------------

-- Folded into a summary line: everything but a sub-agent (td.agent) or a
-- call whose view says fold = false, which are lines of their own. Edits
-- fold too, counted: the line ends "edited 5 files (+34 -234)", the counts
-- in the diff colors; a click opens the run, and each edit its diff.
local function foldable(t, width)
  return td.folds(t, { width = width })
end

-- The phrase a tool view gives a call for summary lines ("loaded the money
-- skill"): called with ctx.summary, it may return { summary = "..." }. With
-- many = "loaded %d skills" too, its second result, calls that differ are
-- said as one phrase.
local function own_phrase(t, width)
  local content = td.view(t, { summary = true, region = "chat", width = width })
  local s = content and content.summary or nil
  if type(s) ~= "string" or s == "" then return nil end
  local many = content.many
  return s, type(many) == "string" and many:find("%d", 1, true) and many or nil
end

-- The longest command a summary line names; the rest of the line stays in view.
local COMMAND_MAX = 60

-- A command cut to `max` characters, "…" at its end (not mid-character).
local function cut(text, max)
  if #text <= max then return text end
  return (text:sub(1, max - 1):gsub("[\192-\255][\128-\191]*$", "")) .. "…"
end

-- What a run of calls did, in the order first seen, as spans: one call by
-- what it acted on ("Read ledger/store.py, ran `make test`"), more by
-- their count ("read 3 files, ran 2 shell commands, called web_search 2
-- times"), or a tool view's own phrase; "reading", "running", … while one
-- of them runs. And how many of them failed.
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
    s.running = s.running or not t.done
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
  -- A file: by its path while it is the only one.
  local function files(done, doing)
    return function(s)
      local verb = s.running and doing or done
      local path = s.n == 1 and target(s.first, 48) or ""
      return { said(verb .. " " .. (path ~= "" and path or plural(s.n, "file"))) }
    end
  end
  for _, t in ipairs(calls) do
    local path = args_of(t).path
    local own, many = own_phrase(t, width)
    if own then
      -- With `many`, calls that say different things are counted by what
      -- they say ("loaded 3 skills"); one thing said is said as it is.
      bump(many and "many:" .. many or "own:" .. own, t, function(s)
        if many and s.n > 1 then return { said((many:gsub("%%d", tostring(s.n), 1))) } end
        return { said(own .. (s.calls > 1 and " " .. s.calls .. " times" or "")) }
      end, many and own or nil)
    elseif t.name == "read_file" then
      bump("read", t, files("read", "reading"), type(path) == "string" and path or t.id)
    elseif t.name == "write_file" then
      bump("write", t, files("wrote", "writing"), type(path) == "string" and path or t.id)
    elseif t.name == "edit_file" then
      -- One file: by its path; a batch: just the count. The +/- ride at
      -- the line's end (below), in the diff colors.
      bump("edit", t, function(s)
        local verb = s.running and "editing" or "edited"
        local one = s.n == 1 and target(s.first, 48) or ""
        return { said(verb .. " " .. (one ~= "" and one or plural(s.n, "file"))) }
      end, type(path) == "string" and path or t.id)
      local s = seen.edit
      local _, p, m = diff_rows(args_of(t))
      s.plus, s.minus = s.plus + p, s.minus + m
    elseif t.name == "shell" then
      bump("shell", t, function(s)
        local verb = s.running and "running" or "ran"
        local command = s.n == 1 and target(s.first) or ""
        if command == "" then return { said(verb .. " " .. plural(s.n, "shell command")) } end
        -- The command in the font it is typed in, a step smaller to sit
        -- level with the words around it.
        return { said(verb .. " "),
          { text = cut(command, COMMAND_MAX), hl = "ToolArgs", font = "mono", size = md.small_size - 1 } }
      end)
    else
      -- The tool's own phrase (display.summary / display.running), else
      -- "called <name>"; a lone call says what it was about.
      bump("tool:" .. t.name, t, function(s)
        return { said(td.phrase(t.name, args_of(s.first), s.n, s.running)) }
      end)
    end
  end
  local spans = {}
  for _, s in ipairs(order) do
    -- The edit phrase always closes the chain, so its counts sit right
    -- after it, at the line's end.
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
      -- The counts, in the diff colors.
      spans[#spans + 1] = said(" (")
      spans[#spans + 1] = { text = "+" .. edit.plus, hl = "DiffAdd" }
      spans[#spans + 1] = said(" ")
      spans[#spans + 1] = { text = "−" .. edit.minus, hl = "DiffDelete" }
      spans[#spans + 1] = said(")")
    end
  end
  if spans[1] then spans[1].text = spans[1].text:sub(1, 1):upper() .. spans[1].text:sub(2) end
  -- A background job that ended badly failed, as its command would have.
  local failed = 0
  for _, t in ipairs(calls) do
    local job = jobs.of(t)
    if (t.done and t.is_error) or (job and jobs.state(job) == "failed") then failed = failed + 1 end
  end
  return spans, failed
end

--- In "summary": the line for the first call of a stretch (the calls between
--- edits, reasoning aside); nil for the rest; false when this
--- call is not folded. A click on the line opens every call of it.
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
  -- How long the calls took; while one runs, its time so far too.
  local running, ms, live = false, 0, 0
  for _, t in ipairs(stretch) do
    local job = t.done and jobs.of(t)
    if job and jobs.state(job) == "running" then
      -- A background job keeps the line running until it ends.
      running = true
      running_for(t, item)
    elseif t.done then
      ms = ms + (t.duration_ms or 0)
      started[tool_key(t)] = nil
    else
      running = true
      live = math.max(live, running_for(t, item))
    end
  end
  local spans, failed = summary(stretch, width)
  local open = toggled[run_key(item)]
  -- The state, what the run did, how long it took, and a chevron that
  -- says it opens.
  local meta = {}
  local secs = running and math.floor(ms / 1000 + live) or ms / 1000
  if (running and secs >= 1) or (not running and ms >= 100) then
    meta[#meta + 1] = { text = bone.util.duration(secs), hl = "Dim", font = "mono" }
  end
  if failed > 0 then
    spans[#spans + 1] = { text = ", ", hl = "ToolArgs" }
    spans[#spans + 1] = { text = failed .. " failed", hl = "ToolError" }
  end
  local text = md.text(spans, { size = md.small_size })
  text.shrink, text.wrap, text.text_overflow = 1, false, "ellipsis"
  -- A cross only when every call failed: a run that went on past a failed
  -- call came to something, and its failures are counted in red.
  local head = { direction = "row", align = "center", gap = 8, padding = PAD,
    lead_slot(state_icon(running, failed > 0 and failed == #stretch)), text }
  if #meta > 0 then
    local m = md.text(meta, { size = style.size.micro })
    m.wrap = false
    head[#head + 1] = m
  end
  head[#head + 1] = icons.node(open and "chevron_down" or "chevron_right", { size = 13, hl = "Dim" })
  local paras = { frame(head) }
  -- Open, the run is its calls, folded, on a guide under the chevron; a
  -- click opens one in full.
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
  -- Opening or folding it (a click, ctrl+t, output arriving) eases its
  -- height rather than jumping the chat under it.
  local node = style.finish({
    direction = "column", margin = { 3, 0, 3, 0 }, id = "tool-view:" .. tool_key(item),
    transition = { duration = style.motion.slow, easing = "ease-out", height = true },
  })
  nodes.append(node, paras)
  return { node = node, lines = fallback, click = function() M.toggle(item, key) end }
end

--- Open or fold a call, or with `key` what that key names in the item (a
--- summary line, one call of an open summary).
function M.toggle(item, key)
  detail() -- local choices end when ctrl+t changes the level
  key = key or tool_key(item)
  toggled[key] = not toggled[key] or nil
  bone.chat.redraw(item.index)
end

--- Whether a call (or a job's report) shows all of itself: ctrl+t's "full",
--- turned the other way by a click.
function M.expanded(item)
  return (detail() == "full") ~= (toggled[tool_key(item)] or false)
end

-- tool_detail shortcut: every call one step more (or less) detailed.
local next_detail = { summary = "rows", rows = "full", full = "summary" }
bone.keymap.set(keylabel.binding("tool_detail"), function()
  bone.o.tool_detail = next_detail[bone.o.tool_detail] or "rows"
  bone.settings.set("gui.tool_detail", bone.o.tool_detail)
end)

return M
