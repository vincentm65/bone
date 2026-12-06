-- How the transcript looks. Rust hands each item over as data and draws
-- whatever lines come back; all spacing, prefixes and colors are here.
-- Override any of these from tui.lua, e.g.:
--   bone.ui.views.reasoning = function(item, ctx) return nil end   -- hide it
--
-- item: { kind, index, text, streaming }           user/reasoning/assistant
--       (a user item's `source` says who sent it when not the user: "job", "agent")
--       { kind, index, text, error }                notice
--       { kind, index, id, name, arguments, raw_arguments,
--         output, is_error, done }                   tool
--       { kind, index, id, text, mode, position }  queued (mode: "steer" or "next")
-- ctx:  { width, region, prev = { kind } }
-- Returns a list of lines; each line is a list of { "text", "Group" }.

local views = bone.ui.views
local wrap = bone.text.wrap

local function append(out, rows)
  for _, r in ipairs(rows) do
    out[#out + 1] = r
  end
  return out
end

-- Like Rust's str::lines: split on "\n", no trailing empty line.
local function lines(s)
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

local function trim(s)
  return (s:gsub("^%s+", ""):gsub("%s+$", ""))
end

-- `line` behind a `prefix` span that a mouse copy leaves out.
local function nest(prefix, line)
  local c = line.copy or {}
  return append({ prefix, copy = { skip = bone.text.width(prefix[1]) + (c.skip or 0), lead = c.lead, join = c.join } }, line)
end

-- A blank line between exchanges.
local function starts(kind, ctx)
  if not ctx.prev then
    return {}
  end
  return { {} }
end

-- bone.ui.markdown (Markdown text to lines) is in the base API, ui/api.lua.

-- A streaming item is drawn in two parts: a settled start, drawn once and
-- kept, and the rest, drawn every frame, so a long reply doesn't cost more
-- with every token. `cut(text, from)` is where the settled part may end,
-- since nothing after it changes how the text before it draws.
local kept = {}

local function streamed(item, text, width, cut, draw)
  if not item.streaming then
    kept = {}
    return draw(text)
  end
  local id = item.kind .. item.key
  local k = kept[id]
  if not (k and k.width == width and text:sub(1, #k.text) == k.text) then
    k = { text = "", width = width, lines = {} }
    kept[id] = k
  end
  local at = cut(text, #k.text + 1)
  if at then
    append(k.lines, draw(text:sub(#k.text + 1, at - 1)))
    k.text = text:sub(1, at - 1)
  end
  return append(append({}, k.lines), draw(text:sub(#k.text + 1)))
end

-- After the last line break.
local function after_line(text, from)
  return text:match("^.*\n()", from)
end

-- Before the last line that follows a blank one outside a code block:
-- Markdown blocks never run past such a line (see markdown.rs).
local function after_blank(text, from)
  local at, blank, fence = nil, false, false
  for line in text:sub(from):gmatch("([^\n]*)\n") do
    local empty = line:find("^%s*$")
    if blank and not empty then
      at = from
    end
    blank = empty and not fence
    if line:find("^%s*```") or line:find("^%s*~~~") then
      fence = not fence
    end
    from = from + #line + 1
  end
  return at
end

-- ---- markdown -------------------------------------------------------------
-- bone.ui.markdown, with what the chat adds: level 1-2 headings that stand
-- out, a code bar that can be seen, and bare URLs drawn as links.

bone.hl.set("MdHeading1", { default = true, link = "Accent", underline = true })
bone.hl.set("MdHeading2", { default = true, link = "Accent" })
bone.hl.set("MdCodeBar", { default = true, link = "Dim" })

local URL = "https?://[^%s<>\"'`]+"
local CHAR = "[%z\1-\127\194-\244][\128-\191]*"

-- `spans` with the bare URLs in them as MdLink (code and colored text stay).
local function link_urls(spans)
  local out = {}
  for _, sp in ipairs(spans) do
    local text, group, at = sp[1], sp[2], 1
    if not (group:find("^MdCode") or group == "Dim" or group:find("#")) then
      while true do
        local from, to = text:find(URL, at)
        if not from then break end
        -- Punctuation after a URL is the sentence's; so is a ")" the URL
        -- never opened.
        local url = text:sub(from, to)
        while url:find("[%.,;:!%?%]]$")
          or url:sub(-1) == ")" and select(2, url:gsub("%)", "")) > select(2, url:gsub("%(", "")) do
          url = url:sub(1, -2)
        end
        if from > at then out[#out + 1] = { text:sub(at, from - 1), group } end
        out[#out + 1] = { url, "MdLink" }
        at = from + #url
      end
    end
    if at == 1 then
      out[#out + 1] = sp
    elseif at <= #text then
      out[#out + 1] = { text:sub(at), group }
    end
  end
  return out
end

local function spans_width(spans)
  local n = 0
  for _, sp in ipairs(spans) do n = n + bone.text.width(sp[1]) end
  return n
end

-- bone.text.wrap breaks a word longer than the row anywhere. When a URL is
-- that long, break it after / ? or & instead; a copy still joins it.
local function link_wrap(spans, width, opts)
  spans = link_urls(spans)
  opts = opts or {}
  local first = opts.first or {}
  local indent = spans_width(first)
  local rest = opts.rest or (indent > 0 and { { string.rep(" ", indent), first[1][2] } } or {})
  local body = math.max(width - math.max(indent, spans_width(rest)), 1)
  local all = {}
  for i, sp in ipairs(spans) do all[i] = sp[1] end
  local long = false
  for url in table.concat(all):gmatch(URL) do
    long = long or bone.text.width(url) > body
  end
  if not long then return wrap(spans, width, opts) end

  -- Words (and the spaces before each), then a URL's segments.
  local words, word, glue, glue_hl = {}, nil, "", "Normal"
  for _, sp in ipairs(spans) do
    for c in sp[1]:gmatch(CHAR) do
      if c == " " then
        word, glue, glue_hl = nil, glue .. c, sp[2]
      else
        if not word then
          word, glue = { glue = glue, hl = glue_hl, text = "" }, ""
          words[#words + 1] = word
        end
        word[#word + 1] = { c, sp[2] }
        word.text = word.text .. c
      end
    end
  end
  local atoms = {}
  for _, w in ipairs(words) do
    local url = w.text:find("://", 1, true) and bone.text.width(w.text) > body
    local atom = { glue = w.glue, hl = w.hl, width = 0 }
    for i, c in ipairs(w) do
      local n = bone.text.width(c[1])
      local after = url and i > 1 and (w[i - 1][1] == "/" or w[i - 1][1] == "?" or w[i - 1][1] == "&") and c[1] ~= "/"
      if #atom > 0 and (after or atom.width + n > body) then
        atoms[#atoms + 1] = atom
        atom = { glue = "", width = 0 }
      end
      atom[#atom + 1] = c
      atom.width = atom.width + n
    end
    atoms[#atoms + 1] = atom
  end

  local out, row, used, join = {}, {}, 0, nil
  local function put(c)
    local last = row[#row]
    if last and last[2] == c[2] then
      last[1] = last[1] .. c[1]
    else
      row[#row + 1] = { c[1], c[2] }
    end
  end
  local function flush()
    local head = #out == 0
    local rows = wrap(row, width, {
      first = head and first or rest, rest = rest, pad = opts.pad, copy = head and opts.copy or nil,
    })
    if not head and rows[1] and rows[1].copy then rows[1].copy.join = join end
    append(out, rows)
    row, used = {}, 0
  end
  for _, atom in ipairs(atoms) do
    if #row > 0 and used + #atom.glue + atom.width > body then
      flush()
      join = atom.glue
    elseif #atom.glue > 0 then
      put({ atom.glue, atom.hl }) -- the space's own group, not the link's
      used = used + #atom.glue
    end
    for _, c in ipairs(atom) do put(c) end
    used = used + atom.width
  end
  flush()
  return out
end

local function heading(line, level, width, indent)
  local block = bone.markdown.parse(line)[1]
  local spans = {}
  for _, s in ipairs(block and block.spans or {}) do
    local hl = s.code and "MdCode" or s.link and "MdLink" or "MdHeading" .. level
    spans[#spans + 1] = { s.text, hl .. (s.color or "") }
    if s.link and s.link ~= s.text then spans[#spans + 1] = { " <" .. s.link .. ">", "Dim" } end
  end
  local pre = { { indent, "Normal" } }
  return bone.text.wrap(spans, width, { first = pre, rest = pre })
end

-- Level 1 and 2 headings are drawn here; the text between them by
-- bone.ui.markdown, which drops a part's outer blank lines (added back).
local function blocks(text, width, indent)
  local out, part, fence = {}, {}, nil
  local function blank()
    if #out > 0 and #out[#out] > 0 then out[#out + 1] = {} end
  end
  local function flush()
    if #part == 0 then return end
    local chunk = table.concat(part, "\n")
    local head, tail = part[1]:find("^%s*$"), part[#part]:find("^%s*$")
    part = {}
    if head then blank() end
    append(out, bone.ui.markdown(chunk, width, indent))
    if tail then blank() end
  end
  for _, line in ipairs(lines(text)) do
    local mark = line:match("^%s*(```)") or line:match("^%s*(~~~)")
    local hashes = not fence and line:match("^%s*(##?) ")
    if hashes then
      flush()
      append(out, heading(line, #hashes, width, indent))
    else
      if mark and not fence then
        fence = mark
      elseif mark == fence then
        fence = nil
      end
      part[#part + 1] = line
    end
  end
  flush()
  while #out > 0 and #out[#out] == 0 do out[#out] = nil end
  return out
end

local function markdown(text, width, indent)
  indent = indent or ""
  -- bone.ui.markdown wraps through bone.text.wrap: ours while it runs.
  local original = bone.text.wrap
  bone.text.wrap = link_wrap
  local ok, out = pcall(blocks, text, width, indent)
  bone.text.wrap = original
  if not ok then error(out, 0) end
  for _, line in ipairs(out) do
    for i, sp in ipairs(line) do
      if sp[2] == "ToolGutter" and sp[1] == "▎ " then line[i] = { sp[1], "MdCodeBar" } end
    end
  end
  return out
end

-- ---- messages -------------------------------------------------------------

local function images(item, out, width)
  for _, image in ipairs(item.images or {}) do
    append(out, wrap({ { ("  [Image: %s · %d×%d]"):format(image.name, image.width, image.height), "Dim" } }, width))
  end
  return out
end

local report -- a message the user did not type; drawn below, with the tool views

function views.user(item, ctx)
  if item.source then return report(item, ctx) end
  local out = { {} } -- A blank line above every user message, including the first.
  local band = "UserMessage"
  for i, line in ipairs(lines(item.text)) do
    local first = i == 1 and { { "› ", "UserPrompt" } } or { { "  ", band } }
    append(out, wrap({ { line, band } }, ctx.width, { first = first, rest = { { "  ", band } }, pad = band }))
  end
  return images(item, out, ctx.width)
end

function views.reasoning(item, ctx)
  local text = trim(item.text)
  if not bone.o.show_reasoning or text == "" then
    return nil
  end
  local prefix = item.streaming and "∴ " or "│ "
  return append(starts("reasoning", ctx), streamed(item, text, ctx.width, after_line, function(part)
    local out = {}
    for _, line in ipairs(lines(part)) do
      append(out, wrap({ { line, "Reasoning" } }, ctx.width,
        { first = { { prefix, "Reasoning" } }, rest = { { "  ", "Reasoning" } } }))
    end
    return out
  end))
end

function views.assistant(item, ctx)
  local out = starts("assistant", ctx)
  local text = trim(item.text)
  if text == "" then
    if item.streaming then
      out[#out + 1] = { { "  …", "Dim" } }
    end
    return out
  end
  local md = streamed(item, text, ctx.width, after_blank, function(part)
    local md = markdown(part, ctx.width, "  ")
    -- A settled part ends in a blank line, which is left out at the end.
    if part:sub(-1) == "\n" then
      md[#md + 1] = {}
    end
    return md
  end)
  if item.streaming then
    if #md > 0 then
      md[#md] = append({ copy = md[#md].copy }, md[#md])
      table.insert(md[#md], { "▍", "Dim" })
    else
      md[1] = { { "  ▍", "Dim" } }
    end
  end
  return append(out, md)
end

-- A failed turn, when bone can say what it means: { head, detail, next } in
-- plain words (couldn't reach X, the key was refused), else nil.
local function failed_turn(item)
  local errors = require("bone.errors")
  local message = (item.text or ""):gsub("^error:%s*", "")
  local ok, provider = pcall(function()
    local s = bone.chat.session()
    return s and require("bone.usage").of(s.session_id).provider
  end)
  local head = errors.explain(message, ok and provider or nil)
  if not head then
    return nil
  end
  return head, errors.detail(message), errors.next_step(message)
end

function views.notice(item, ctx)
  -- A turn you stopped: its footer ("Stopped after 4s · 2:52 PM") says so.
  if not item.error and item.text == "cancelled" and require("bone.timing").footer(item, ctx) then
    return nil
  end
  local hl = item.error and "ErrorMsg" or "Notice"
  local head, detail, next_step
  if item.error then
    head, detail, next_step = failed_turn(item)
  end
  if head then
    local out = append(starts("notice", ctx), wrap({ { head, hl } }, ctx.width, { first = { { "  ! ", hl } } }))
    local pad = { first = { { "    " } }, rest = { { "    " } } }
    append(out, wrap({ { detail, "Dim" } }, ctx.width, pad))
    append(out, wrap({ { (next_step and (next_step .. " ") or "") .. "/setup changes the provider.", "Dim" } },
      ctx.width, pad))
    return out
  end
  return append(starts("notice", ctx), wrap({ { item.text, hl } }, ctx.width, { first = { { "  ! ", hl } } }))
end

-- A compaction (see /compact): one line; the chat above it stays.
function views.compacted(item, ctx)
  return append(starts("compacted", ctx), wrap({ { item.text or "", "Dim" } }, ctx.width,
    { first = { { "◇ ", "Accent" } }, rest = { { "  ", "Dim" } } }))
end

function views.queued(item, ctx)
  local s = bone.chat.session()
  local note = s and s.queue_paused and "paused · /queue resume" or item.mode == "steer" and "steers this turn" or "runs next"
  local out = starts("queued", ctx)
  for i, line in ipairs(lines(item.text)) do
    local first = i == 1 and { { "◦ ", "Dim" } } or { { "  ", "Dim" } }
    append(out, wrap({ { line, "Dim" } }, ctx.width, { first = first }))
  end
  for _, image in ipairs(item.images or {}) do
    append(out, wrap({ { ("  [Image: %s · %d×%d]"):format(image.name, image.width, image.height), "Dim" } }, ctx.width))
  end
  out[#out + 1] = { { "  " .. note, "StatusLineDim" } }
  return out
end

-- ---- tools ----------------------------------------------------------------
-- Laid out like the first bone: a label row ("shell cmd", "read_file path
-- (lines 1-20, 20 read)"), shell output and errors in a │ ╰ gutter, edits as
-- a numbered diff (condensed views show just the file and its +/- counts,
-- until a click or ctrl+t opens the diff). bone.o.tool_detail picks how much: "summary" folds each
-- run of calls into one line ("Read 3 files, ran 2 shell commands"), "rows"
-- is one call per row and "full" shows everything. ctrl+t steps through.

-- How much of each tool call the chat shows: "summary" (one line per run
-- of calls, edits and failures in full), "rows" (a row per call, output
-- cut short) or "full" (everything). The views read it, so it is defined
-- with them, for every frontend.
bone.o.define("tool_detail", "summary", {
  desc = "tool calls: summary, rows or full (ctrl+t)",
  choices = { "summary", "rows", "full" },
  on_change = function()
    bone.ui.refresh()
  end,
})

local HINT = " (click or ctrl+t)"
local toggled = {}
local last_detail

-- Item keys are stable within a chat, but can repeat in another session.
local function tool_key(item)
  local s = bone.chat.session()
  return (s and s.session_id or "") .. ":" .. item.key
end

local LABEL_MAX = 10 -- label rows before "⋮ +N lines"
local GUTTER_MAX = 5 -- gutter rows before the first 2, "⋮ +N", last 2
local PREVIEW_MAX = 5 -- output lines of other tools
local FULL_MAX = 200 -- output rows of other tools when expanded

-- Hints tools declare (main argument, output kind, summary phrase).
local td = require("bone.tool_display")
local AGENT_PREVIEW_MAX = 3 -- rendered report rows under a sub-agent's task

local function detail()
  local d = bone.o.tool_detail
  d = (d == "rows" or d == "full") and d or "summary"
  if d ~= last_detail then
    toggled = {}
    last_detail = d
  end
  return d
end

local function expanded(ctx)
  if ctx and ctx.tool_expanded ~= nil then return ctx.tool_expanded end
  return detail() == "full"
end

local function running_mark(item)
  bone.chat.refresh_in(300)
  local now = bone.now()
  local start = item.started_at or now
  if now - start > 86400000 then start = now end
  return math.floor((now - start) / 300) % 2 == 0 and "◌" or "·"
end

local function plural(n, noun)
  return n .. " " .. noun .. (n == 1 and "" or "s")
end

-- What the core and the shell tool answer for a call the user stopped.
local STOPPED = {
  ["Cancelled by the user before this tool call ran."] = true,
  ["Cancelled by the user while running."] = true,
}

local ended = {} -- finished calls, so a summary reads each output once

--- How a finished call went wrong: "failed" (an error, or a command that
--- exited non-zero), "stopped" (by the user), else nil.
local function outcome(t)
  if not t.done or not (t.is_error or t.name == "shell") then return nil end
  local s = bone.chat.session()
  local key = (s and s.session_id or "") .. ":" .. tostring(t.key) .. ":" .. tostring(t.id)
  local how = ended[key]
  if how == nil then
    local out = t.output
    if out == nil and t.index then out = (bone.chat.item(t.index, { full = true }) or {}).output end
    out = (out or ""):gsub("%s+$", "")
    how = false
    if t.is_error then
      how = (STOPPED[out] or out:find("%[cancelled; process killed%]$")) and "stopped" or "failed"
    else
      local action = type(t.arguments) == "table" and t.arguments.action or "run"
      local code = out:match("%[exit code: (%-?%d+)%]$")
      if action == "run" and (code and tonumber(code) ~= 0 or out:find("%[killed by signal %d+%]$")) then
        how = "failed"
      end
    end
    ended[key] = how
  end
  return how or nil
end

--- For a call with no result whose turn is over: "stopped" (the turn was
--- cancelled before it ran), else "interrupted" (bone quit mid-turn).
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

-- Whole seconds a running call has taken, once it is at least one.
local function elapsed(t)
  local secs = t.started_at and (bone.now() - t.started_at) / 1000
  if secs and secs >= 1 and secs < 86400 then return bone.util.duration(math.floor(secs)) end
end

-- A line that is only rule characters ("------") is cut, not wrapped.
local function clip_rule(l, width)
  local rest = l:gsub("[%-=_~%*#%+%s]", ""):gsub("─", ""):gsub("━", ""):gsub("═", "")
  if rest ~= "" or bone.text.width(l) <= width then return l end
  return bone.text.truncate(l, math.max(width, 1))
end

local function more(n, noun, ctx)
  return "⋮ +" .. plural(n, noun or "line") .. (expanded(ctx) and "" or HINT)
end

local function trimmed_lines(text)
  local ls = lines(text)
  while #ls > 0 and trim(ls[#ls]) == "" do
    ls[#ls] = nil
  end
  while #ls > 0 and trim(ls[1]) == "" do
    table.remove(ls, 1)
  end
  return ls
end

--- Up to `max` rows of text: all of it if it fits, else the first row, a
--- "⋮ +N lines" marker and the last rows.
function bone.ui.preview(text, max, group)
  local ls = trimmed_lines(text)
  max = math.max(max, 1)
  local row = function(l)
    return { { l, group } }
  end
  local out = {}
  if #ls <= max then
    for _, l in ipairs(ls) do
      out[#out + 1] = row(l)
    end
  elseif max < 3 then
    for i = 1, max - 1 do
      out[#out + 1] = row(ls[i])
    end
    out[#out + 1] = { { more(#ls - (max - 1)), "ToolSummary" } }
  else
    local tail = max - 2
    out[1] = row(ls[1])
    out[2] = { { more(#ls - 1 - tail), "ToolSummary" } }
    for i = #ls - tail + 1, #ls do
      out[#out + 1] = row(ls[i])
    end
  end
  return out
end

-- The shell tool ends its output with "[exit code: N]".
local function split_exit_code(text)
  local t = (text or ""):gsub("%s+$", "")
  local body, last = t:match("^(.*)\n([^\n]*)$")
  if not body then
    body, last = "", t
  end
  local code = last:match("^%[exit code: (%-?%d+)%]$")
  if not code then
    body = text or ""
  end
  if trim(body) == "(no output)" then
    body = ""
  end
  return body, tonumber(code)
end

-- Background shell jobs: the call that started one shows it, live.
local jobs = require("bone.jobs")

-- Stored legacy read_file rows are "LINE#HASH|text".
local function anchored(l)
  local n, text = l:match("^(%d+)#%w%w|(.*)$")
  return tonumber(n), text
end

-- Recognize an entire anchored transcript, not individual anchor-looking lines
-- in a plain file. Notices are metadata, not file lines (including their spacer).
local function read_rows(text, args)
  if text == "(empty file)" then
    return { { text = text, notice = true } }
  end
  local ls, notice = lines(text), nil
  local notice_line = ls[#ls]
  if #ls > 1 and ls[#ls - 1] == "" and notice_line and (
      notice_line:match("^%[showing lines %d+%-%d+ of %d+; use offset to read more%]$")
      or notice_line:match("^%[showing lines %d+%-%d+ of %d+; %d+ lines? not shown")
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
    if r.n then
      first, last, n = first or r.n, r.n, n + 1
    end
  end
  if n == 0 then return "0 lines" end
  return "lines " .. first .. "-" .. last .. ", " .. n .. " read"
end

--- Output rows in the shell gutter: "│ " before each, "╰ " before the last.
--- Collapsed to the first and last two rows unless tools are expanded.
local function gutter(text, width, group, gutter_group, ctx)
  local rows = {}
  for _, l in ipairs(trimmed_lines(text)) do
    for _, r in ipairs(wrap({ { clip_rule(l, width - 8), group } }, math.max(width - 8, 1))) do
      rows[#rows + 1] = r
    end
  end
  if not expanded(ctx) and #rows > GUTTER_MAX then
    local hidden = #rows - 4
    rows[#rows - 1].copy = nil -- no longer continues the row above
    rows = { rows[1], rows[2], { { more(hidden, "terminal line", ctx), group } }, rows[#rows - 1], rows[#rows] }
  end
  local out = {}
  for i, r in ipairs(rows) do
    out[#out + 1] = nest({ i == #rows and "      ╰ " or "      │ ", gutter_group }, r)
  end
  return out
end

--- Other tools' output in the gutter, the same for results and errors: the
--- text the tool gave for the screen (`display`) or its output; JSON as
--- "key: value" rows, Markdown when the tool says so. Collapsed, the first
--- rows; expanded, up to FULL_MAX; then "⋮ +N more lines".
local function output_rows(item, text, width, ctx, gutter_group)
  local w = math.max(width - 8, 1)
  local rows, src = {}, {} -- src[row]: the text line it comes from
  local kind = td.kind(item.name, text)
  if kind == "markdown" then
    rows = markdown(trim(text), w)
    while #rows > 0 and #rows[#rows] == 0 do rows[#rows] = nil end
  else
    local ls
    if kind == "json" then
      ls = {}
      for _, r in ipairs(td.json_rows(td.decode(text))) do
        local indent = string.rep("  ", math.max(r.depth - (r.item and 1 or 0), 0)) .. (r.item and "- " or "")
        if r.cont then indent = indent .. "  " end
        local spans = { { indent, "ToolOutput" } }
        if r.key then spans[#spans + 1] = { r.key .. ":" .. (r.value and " " or ""), "ToolArgs" } end
        if r.value then spans[#spans + 1] = { r.value, "ToolOutput" } end
        ls[#ls + 1] = spans
      end
    else
      ls = trimmed_lines(text)
    end
    for i, l in ipairs(ls) do
      local spans = type(l) == "table" and l or { { clip_rule(l, w), "ToolOutput" } }
      local lead = type(l) == "table" and l[1][1]:match("^[%s%-]*") or l:match("^%s*")
      local opts
      if #lead > 0 and #lead < w / 2 then
        -- The indent leads the first row and the rows it wraps to, so they
        -- hang under the text (and a long word never leaves it alone on a row).
        local hang = { { string.rep(" ", #lead), "ToolOutput" } }
        if type(l) == "table" then
          spans = {}
          for j = 2, #l do spans[#spans + 1] = l[j] end
          opts = { first = { l[1] }, rest = hang }
        else
          spans = { { spans[1][1]:sub(#lead + 1), "ToolOutput" } }
          opts = { first = { { lead, "ToolOutput" } }, rest = hang }
        end
      end
      for _, r in ipairs(link_wrap(spans, w, opts)) do
        rows[#rows + 1] = r
        src[#rows] = i
      end
    end
  end
  if #rows == 0 then return {} end
  local max = expanded(ctx) and FULL_MAX or PREVIEW_MAX - 1
  if #rows > max + 1 then
    -- Counted in the tool's own lines, not wrapped rows, so it is the same
    -- at any width; a line cut short counts as hidden.
    local hidden = #rows - max
    if src[max] then
      hidden = src[#rows] - src[max] + (src[max + 1] == src[max] and 1 or 0)
    end
    for i = #rows, max + 1, -1 do rows[i] = nil end
    rows[#rows + 1] = { { more(hidden, "line", ctx), "ToolSummary" } }
  end
  local out = {}
  for i, r in ipairs(rows) do
    out[#out + 1] = nest({ i == #rows and "      ╰ " or "      │ ", gutter_group or "ToolGutter" }, r)
  end
  return out
end

--- Numbered rows ("   12   text") for expanded file contents.
local function numbered(rows, width)
  local out = {}
  for _, r in ipairs(rows) do
    local prefix = r.n and ("  " .. string.format("%5d", r.n) .. "   ") or "          "
    append(out, wrap({ { clip_rule(r.text, width - 10), r.notice and "ToolSummary" or "ToolOutput" } }, width, {
      first = { { prefix, "ToolGutter" } },
      rest = { { string.rep(" ", 10), "ToolGutter" } },
    }))
  end
  return out
end

-- Only the lines that changed: drop lines shared at the start and end.
local function diff_lines(old, new)
  local a, b = lines(old), lines(new)
  local s = 0
  while s < #a and s < #b and a[s + 1] == b[s + 1] do
    s = s + 1
  end
  local e = 0
  while e < #a - s and e < #b - s and a[#a - e] == b[#b - e] do
    e = e + 1
  end
  local rows = {}
  for i = s + 1, #a - e do
    rows[#rows + 1] = { sign = "-", text = a[i] }
  end
  for i = s + 1, #b - e do
    rows[#rows + 1] = { sign = "+", text = b[i] }
  end
  return rows
end

--- An anchored edit's result as diff rows with line numbers: context
--- "LINE#HASH|text", "+LINE#HASH|text", "-text" and "..." between hunks.
local function anchored_diff(out)
  local rows, delta, old_n = {}, 0, 0
  for _, l in ipairs(lines(out)) do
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

--- Diff rows as the first bone drew them: "   12 - text" on a full-width band.
local function diff_view(rows, width)
  local out = {}
  for _, r in ipairs(rows) do
    if r.separator then
      out[#out + 1] = { { "    ...", "ToolSummary" } }
    else
      local num = r.n and string.format("%5d", r.n) or "     "
      local group = r.sign == "+" and "DiffAdd" or r.sign == "-" and "DiffDelete" or "ToolOutput"
      local band = r.sign ~= " " and group or nil
      local indent = r.text:match("^%s*")
      append(out, wrap({ { r.text:sub(#indent + 1), group } }, width, {
        first = { { "  " .. num .. " " .. r.sign .. " " .. indent, group } },
        rest = { { string.rep(" ", 10) .. indent, group } },
        pad = band,
        copy = r.sign .. indent, -- a copy reads as a unified diff
      }))
    end
  end
  return out
end

local function count(rows, sign)
  local n = 0
  for _, r in ipairs(rows) do
    if r.sign == sign then
      n = n + 1
    end
  end
  return n
end

local function file_label(name, path, summary)
  local t = { { name, "ToolName" }, { " " .. bone.util.short_path(path or "", 48), "ToolPath" } }
  if summary then
    t[#t + 1] = { " (" .. summary .. ")", "ToolArgs" }
  end
  return { t }
end

--- "shell" then the command, one label row per command line.
local function shell_label(args)
  local action = args.action or "run"
  if action ~= "run" then
    return { { { "shell", "ToolName" }, { " " .. action .. (args.id and " " .. args.id or ""), "ToolArgs" } } }
  end
  local out = {}
  for _, l in ipairs(lines(args.command or "")) do
    if trim(l) ~= "" then
      local row = { { #out == 0 and "shell " or " ", "ToolName" } }
      append(row, bone.text.shell(l))
      out[#out + 1] = row
    end
  end
  return #out > 0 and out or { { { "shell", "ToolName" } } }
end

-- A delegated task is one row: what it does, then its name, model, step,
-- tokens and time, live while it works. Collapsed (summary) that is all;
-- otherwise its report follows, with its own hierarchy and Markdown, in a
-- gutter so it cannot be mistaken for the main assistant's answer. `args`
-- is td.agent's { task, name }.
local function agent_content(item, ctx, args)
  local a, state = require("bone.agents").call_state(item)
  local name = a and a.name or (type(args.name) == "string" and trim(args.name)) or ""
  if name == "" then name = "agent" end
  local task = type(args.task) == "string" and trim(args.task):gsub("%s+", " ") or ""
  if task == "" then task = name end
  local usage = a and require("bone.usage").of(a.id)
  -- Its model and totals load on first use; draw again once they are in.
  if usage and not usage.loaded then bone.chat.refresh_in(1000) end
  -- An agent from before a restart has no clock of this run: its report's
  -- fetch says how long it took.
  if a and not a.started_at and state ~= "running" then require("bone.agents").report(a) end
  -- A call with no result whose agent isn't working will never get one.
  local gone = not item.done and not (a and a.status == "running") and halted(item, ctx)
  local how = gone or outcome(item)
  if how == "stopped" or how == "interrupted" then state = how end
  local parts = {}
  local function part(text, group) parts[#parts + 1] = { " · " .. text, group or "Dim" } end
  if task ~= name then part(name) end
  if usage and usage.model then part(usage.model) end
  if state == "running" and a and a.step then part(a.step) end
  local tokens = math.max(usage and (usage.input or 0) + (usage.output or 0) or 0,
    a and a.tokens + (a.extra_tokens or 0) or 0)
  if tokens > 0 then part(bone.util.tokens(tokens) .. " tok") end
  -- The agent's own clock; a call that waited for its agent (older chats)
  -- took as long as it did.
  local ms
  if a and a.started_at then
    ms = (state == "running" and bone.now() or a.finished_at or bone.now()) - a.started_at
  elseif not item.done and not gone and item.started_at then
    ms = bone.now() - item.started_at
  elseif a and a.took_ms then
    ms = a.took_ms
  elseif item.duration_ms and item.duration_ms >= 1000 then
    ms = item.duration_ms
  end
  if ms then part(bone.util.duration(math.max(ms, 0) / 1000)) end
  if state == "stopped" or state == "interrupted" then part(state) end
  if state == "failed" then
    local why = a and a.status == "cancelled" and "stopped" or "failed"
    if not a and item.is_error then why = why .. ": " .. (trim(item.output or ""):match("^[^\n]*") or "") end
    part(why, "ToolError")
  end
  if state == "running" then bone.chat.refresh_in(1000) end

  -- Collapsed: one line, the task cut so the rest always fits.
  if detail() == "summary" and not expanded(ctx) then
    local room = ctx.width - 4
    for _, p in ipairs(parts) do room = room - bone.text.width(p[1]) end
    local title = { { bone.text.truncate(task, math.max(room, 12)), "Accent" } }
    append(title, parts)
    return { title = { bone.text.clip(title, math.max(ctx.width - 4, 1)) }, body = {}, state = state }
  end
  local title = { { task, "Accent" } }
  append(title, parts)

  -- The report: the agent's last answer once it is known, else the call's
  -- output (an error, or an answer from before agents worked on their own).
  local text = a and require("bone.agents").report(a)
  if not text and not a then text = item.output or item.live end
  local failed = state == "failed"
  local report = markdown(trim(text or ""), math.max(ctx.width - 8, 1))
  local shown = (expanded(ctx) or failed) and #report or math.min(#report, AGENT_PREVIEW_MAX)
  if not expanded(ctx) and not failed then
    -- Stop at the end of the opening paragraph, rather than leaving a
    -- dangling "Changes:" label. A leading heading can keep its paragraph.
    local heading = false
    for _, span in ipairs(report[1] or {}) do heading = heading or tostring(span[2]):find("^MdHeading") ~= nil end
    for i = 2, shown do
      if #report[i] == 0 and not (heading and i == 2) then
        shown = i - 1
        break
      end
    end
  end
  -- A blank at the preview boundary adds space without saying anything.
  while shown > 0 and #report[shown] == 0 do shown = shown - 1 end
  local body = {}
  for i = 1, shown do body[#body + 1] = report[i] end
  if shown < #report then
    body[#body + 1] = { { more(#report - shown, "report line", ctx), "ToolSummary" } }
  end
  local gutter_group = failed and "ToolError" or "ToolGutter"
  local rows = {}
  for i, line in ipairs(body) do
    rows[#rows + 1] = nest({ i == #body and "      ╰ " or "      │ ", gutter_group }, line)
  end
  return { title = title, body = rows, state = state }
end

-- A message from someone other than the user (item.source). One that
-- reports on work the chat started (source "result" from agents, "job"
-- from a background shell job) is not drawn: the call's own row shows how
-- it went. Others (an agent's "From …:"): collapsed, one line, the first
-- line then the start of the rest; else the first line, then the rest as a
-- short preview in a gutter, like a sub-agent's report. A click or ctrl+t
-- shows all of it.
local HIDDEN = { result = true, job = true }

report = function(item, ctx)
  if HIDDEN[item.source] then return nil end
  local full = detail() == "full"
  if toggled[tool_key(item)] then full = not full end
  local head, rest = trim(item.text):match("^([^\n]*)\n?(.*)$")
  head = (trim(head):gsub(":$", ""))
  if detail() == "summary" and not toggled[tool_key(item)] then
    local line = { { "  ◆ ", "Accent" }, { head, "Dim" } }
    local gist = trim(rest):match("^[^\n]*") or ""
    if gist ~= "" then
      line[#line + 1] = { " · ", "Dim" }
      append(line, markdown(gist, 100000)[1] or { { gist, "Normal" } })
    end
    return images(item, { {}, bone.text.clip(line, math.max(ctx.width, 1)) }, ctx.width)
  end
  local out = { {} }
  append(out, wrap({ { head, "Dim" } }, ctx.width,
    { first = { { "  ◆ ", "Accent" } }, rest = { { "    ", "Normal" } } }))
  local rows = markdown(trim(rest), math.max(ctx.width - 8, 1))
  local shown = full and #rows or math.min(#rows, AGENT_PREVIEW_MAX)
  while shown > 0 and #rows[shown] == 0 do shown = shown - 1 end
  local body = {}
  for i = 1, shown do body[#body + 1] = rows[i] end
  if shown < #rows then
    body[#body + 1] = { { more(#rows - shown, "line", { tool_expanded = full }), "ToolSummary" } }
  end
  for i, line in ipairs(body) do
    out[#out + 1] = nest({ i == #body and "      ╰ " or "      │ ", "ToolGutter" }, line)
  end
  return images(item, out, ctx.width)
end

-- An edit call's diff rows, its edits and whether one replaces all: from
-- its arguments (a preview, not the file's diff: offsets and replace_all
-- occurrences are unknown), else the anchored diff in its output.
local function edit_rows(args, out)
  local edits = type(args.edits) == "table" and args.edits or
    (type(args.old_string) == "string" and { args } or nil)
  if not edits then return anchored_diff(out), nil, false end
  local rows, all = {}, false
  for i, edit in ipairs(edits) do
    if i > 1 then rows[#rows + 1] = { separator = true } end
    append(rows, diff_lines(edit.old_string or "", edit.new_string or ""))
    all = all or edit.replace_all == true
  end
  return rows, edits, all
end

-- Group `from`'s color without its background (that is for the diff's own
-- lines), as group `name`; set again when a colorscheme changes it.
local function fg_only(name, from)
  local fg = (bone.hl.get(from) or {}).fg
  if (bone.hl.get(name) or {}).fg ~= fg then bone.hl.set(name, { fg = fg }) end
  return name
end

-- " (+2 −1)": what an edit added and removed, the amounts in the diff colors.
local function amounts(plus, minus)
  return {
    { " (", "ToolArgs" }, { "+" .. plus, fg_only("ToolAdded", "DiffAdd") }, { " ", "ToolArgs" },
    { "−" .. minus, fg_only("ToolRemoved", "DiffDelete") }, { ")", "ToolArgs" },
  }
end

--- The built-in content for a tool call: { title = spans or { spans, ... },
--- lines = { spans, ... }, body = rows drawn as they are (gutter, diff) }.
function bone.ui.tool_content(item, ctx)
  local args = type(item.arguments) == "table" and item.arguments or {}
  local out = item.output or ""
  local done, ok = item.done, item.done and not item.is_error
  local width = ctx.width
  local name = item.name
  local err = done and item.is_error
    and gutter(out, width, "ToolOutput", outcome(item) == "stopped" and "ToolGutter" or "ToolError", ctx) or nil

  -- Other tools' results and errors share one gutter.
  local function shown(group)
    return done and output_rows(item, td.text(item), width, ctx, group) or {}
  end
  local failed_group = outcome(item) == "stopped" and "ToolGutter" or "ToolError"

  if name == "shell" then
    local body, code = split_exit_code(out)
    local failed = item.is_error or (code ~= nil and code ~= 0)
    if not done then
      -- What it has printed so far (tool/output).
      return { title = shell_label(args), body = gutter(item.live or "", width, "ToolOutput", "ToolGutter", ctx) }
    end
    local job = jobs.of(item)
    if job then
      local st = jobs.state(job)
      return {
        title = shell_label(args), state = st,
        body = gutter(jobs.line(job, st), width, "ToolOutput", st == "failed" and "ToolError" or "ToolGutter", ctx),
      }
    end
    local how = outcome(item)
    local group = failed and how ~= "stopped" and "ToolError" or "ToolGutter"
    -- start/status/read/kill answer with JSON: as rows, not raw.
    if type(args.action) == "string" and args.action ~= "run" and td.decode(out) then
      return { title = shell_label(args), state = how, body = output_rows(item, out, width, ctx, group) }
    end
    return {
      title = shell_label(args), state = how,
      body = gutter(body, width, "ToolOutput", group, ctx),
    }
  elseif name == "read_file" then
    local rows = ok and read_rows(out, args) or {}
    local summary = ok and read_summary(rows) or nil
    return {
      title = file_label(name, args.path, summary),
      body = err or (ok and expanded(ctx) and numbered(rows, width)) or {},
    }
  elseif name == "write_file" then
    local body = {}
    if ok and expanded(ctx) then
      for _, l in ipairs(lines(args.content or "")) do
        append(body, wrap({ { l, "ToolOutput" } }, width, { first = { { "      ", "Normal" } }, rest = { { "      ", "Normal" } } }))
      end
    end
    return { title = file_label(name, args.path), body = err or body }
  elseif name == "edit_file" then
    if not ok then
      return { title = file_label(name, args.path), body = err or {} }
    end
    -- "edit_file path (+2 −1)", then a batch's size and replace_all. Never
    -- multiply a batch preview by the replacement count in the output.
    local rows, edits, all = edit_rows(args, out)
    local title = { { "edit_file", "ToolName" }, { " " .. bone.util.short_path(args.path or "", 48), "ToolPath" } }
    append(title, amounts(count(rows, "+"), count(rows, "-")))
    local extra = {}
    if edits and #edits > 1 then extra[#extra + 1] = plural(#edits, "edit") end
    if all then extra[#extra + 1] = "replace_all" end
    -- (Inside the amounts' brackets.)
    if #extra > 0 then table.insert(title, #title, { "; " .. table.concat(extra, "; "), "ToolArgs" }) end
    if not expanded(ctx) then
      -- Condensed: the diff waits for a click or ctrl+t.
      local body = {}
      if #rows > 0 then
        body[1] = nest({ "      ", "Normal" }, { { more(#rows, "diff row", ctx), "ToolSummary" } })
      end
      return { title = { title }, body = body }
    end
    return { title = { title }, body = diff_view(rows, width) }
  end

  -- Anything else: its name, the argument it is about, then the others as
  -- a dim key=value preview (cut short unless expanded).
  local open = expanded(ctx)
  local target, key = td.target(name, args)
  local title = { { name, "ToolName" } }
  -- Collapsed, the title keeps to one row: the target gets what is left
  -- after the name, the preview what is left after both (whole pairs only).
  local room = width - 4 - bone.text.width(name)
  if target then
    local shown = open and target or bone.text.truncate(target, math.max(room - 1, 20))
    title[#title + 1] = { " " .. shown, "ToolArgs" }
    room = room - 1 - bone.text.width(shown)
  end
  local fits = math.min(room - 2, 80)
  local rest = (open or fits >= 12)
    and td.preview(name, args, { skip = key, max = not open and 40 or nil, width = not open and fits or nil })
    or ""
  if rest ~= "" then
    title[#title + 1] = { "  " .. rest, "Dim" }
  end
  return { title = { title }, body = shown(item.is_error and failed_group or nil) }
end

local function as_spans(v, group)
  if type(v) == "string" then
    return { { v, group } }
  end
  return v or {}
end

-- A title is one line of spans or a list of them.
local function title_lines(title)
  if type(title) == "table" and type(title[1]) == "table" and type(title[1][1]) == "table" then
    return title
  end
  return { as_spans(title, "ToolName") }
end

-- ---- tool summaries ------------------------------------------------------

-- Folded into a summary line: everything but a sub-agent (td.agent) or a
-- call whose view says fold = false, which get a row of their own. Edits
-- fold too, counted: the line ends "edited N files (+34 -234)".
local foldable = td.folds

local function arg(t, key)
  local args = type(t.arguments) == "table" and t.arguments or {}
  local v = args[key]
  return type(v) == "string" and v or nil
end

-- The phrase a tool view gives a call for summary lines ("loaded the money
-- skill"): called with ctx.summary, it may return { summary = "..." }. With
-- many = "loaded %d skills" too, its second result, calls that differ are
-- said as one phrase.
local function own_phrase(t, width)
  local content = td.view(t, { summary = true, region = "chat", width = width })
  local s = content and content.summary or nil
  if type(s) ~= "string" or s == "" then
    return nil
  end
  local many = content.many
  return s, type(many) == "string" and many:find("%d", 1, true) and many or nil
end


-- What a run of calls did, in the order first seen: "read 3 files",
-- "ran 2 shell commands", "edited 5 files (+34 -234)", or
-- a tool view's own phrase, then how many went wrong. Returns spans.
local function summary(calls, ctx)
  local width = ctx.width
  local order, seen = {}, {}
  local function bump(key, phrase, unique)
    local s = seen[key]
    if not s then
      s = { phrase = phrase, n = 0, calls = 0, unique = {}, plus = 0, minus = 0, counted = false }
      seen[key] = s
      order[#order + 1] = s
    end
    s.calls = s.calls + 1
    if unique then
      if not s.unique[unique] then
        s.unique[unique] = true
        s.n = s.n + 1
      end
    else
      s.n = s.n + 1
    end
  end
  for _, t in ipairs(calls) do
    local own, many = own_phrase(t, width)
    if own then
      -- With `many`, calls that say different things are counted by what
      -- they say ("loaded 3 skills"); one thing said is said as it is.
      bump(many and "many:" .. many or "own:" .. own, function(n, calls)
        if many and n > 1 then return (many:gsub("%%d", tostring(n), 1)) end
        return own .. (calls > 1 and " " .. calls .. " times" or "")
      end, many and own or nil)
    elseif t.name == "read_file" then
      bump("read", function(n) return "read " .. plural(n, "file") end, arg(t, "path") or t.id)
    elseif t.name == "write_file" then
      bump("write", function(n) return "wrote " .. plural(n, "file") end, arg(t, "path") or t.id)
    elseif t.name == "edit_file" then
      -- One file: by its path; a batch: just the count.
      bump("edit", function(n)
        local path = arg(t, "path")
        return "edited " .. (n == 1 and path and bone.util.short_path(path, 48) or plural(n, "file"))
      end, arg(t, "path") or t.id)
      local s = seen.edit
      if not s.counted then
        -- The summary query strips output: ask for the full call once.
        s.counted = true
        for _, e in ipairs(calls) do
          if e.kind == "tool" and e.name == "edit_file" and e.done and not e.is_error then
            local full = bone.chat.item(e.index, { full = true })
            local rows = edit_rows(type(full.arguments) == "table" and full.arguments or {}, full.output or "")
            s.plus, s.minus = s.plus + count(rows, "+"), s.minus + count(rows, "-")
          end
        end
      end
    elseif t.name == "shell" then
      bump("shell", function(n) return "ran " .. plural(n, "shell command") end)
    else
      -- The tool's own phrase (display.summary / display.running), else
      -- "called <name>"; a lone call says what it was about when it is the
      -- whole summary (next to other phrases it stays short).
      bump("tool:" .. t.name, function(n)
        return td.phrase(t.name, t.arguments, n, not t.done and not halted(t, ctx), #order > 1)
      end)
    end
  end
  local parts, tail = {}, {}
  for _, s in ipairs(order) do
    -- The edit phrase always closes the chain, so its counts sit at the
    -- line's end rather than floating away from it.
    if s ~= seen.edit then
      parts[#parts + 1] = s.phrase(s.n, s.calls)
    end
  end
  local edit = seen.edit
  if edit and edit.n > 0 then
    parts[#parts + 1] = edit.phrase(edit.n)
    if edit.plus + edit.minus > 0 then
      -- The counts, in the diff colors, right after it.
      tail = amounts(edit.plus, edit.minus)
      tail.plain = " (+" .. edit.plus .. " −" .. edit.minus .. ")"
      parts[#parts] = parts[#parts] .. tail.plain
    end
  end
  local text = table.concat(parts, ", ")
  text = text:sub(1, 1):upper() .. text:sub(2)
  local spans = {}
  if tail.plain then
    spans[1] = { text:sub(1, #text - #tail.plain), "ToolArgs" }
    for _, sp in ipairs(tail) do spans[#spans + 1] = sp end
  else
    spans[1] = { text, "ToolArgs" }
  end
  local wrong = { failed = 0, stopped = 0, interrupted = 0 }
  for _, t in ipairs(calls) do
    local job = jobs.of(t)
    local how = job and jobs.state(job) == "failed" and "failed" or outcome(t) or halted(t, ctx)
    if how then wrong[how] = wrong[how] + 1 end
  end
  -- They close the line; the comma stays with the summary, the same way the
  -- desktop line draws it.
  for _, w in ipairs({ { "failed", "ToolError" }, { "stopped", "ToolArgs" }, { "interrupted", "Dim" } }) do
    local n = wrong[w[1]]
    if n > 0 then
      spans[#spans + 1] = { ", ", "ToolArgs" }
      spans[#spans + 1] = { n .. " " .. w[1], w[2] }
    end
  end
  return spans
end

-- Type live summaries, preserving their common prefix when the text changes.
-- Completed history appears immediately; keys include the session.
local TYPE_MS = 12
local typing = {}

local function chars(s)
  local t = {}
  for c in s:gmatch("[%z\1-\127\194-\244][\128-\191]*") do
    t[#t + 1] = c
  end
  return t
end

local function typed(id, text, running)
  local now = bone.now()
  local st = typing[id] or { shown = running and "" or text, at = now }
  typing[id] = st
  if st.shown ~= text then
    local want, have = chars(text), chars(st.shown)
    local keep = 0
    while keep < #have and keep < #want and have[keep + 1] == want[keep + 1] do
      keep = keep + 1
    end
    local n = math.min(#want, keep + math.max(1, math.floor((now - st.at) / TYPE_MS)))
    st.shown = table.concat(want, "", 1, n)
    if n < #want then bone.chat.refresh_in(TYPE_MS) end
  end
  st.at = now
  return st.shown
end

--- In summary mode: the line for the first foldable call of a stretch (the
--- calls between edits and failures, reasoning aside), nil for the rest.
--- false when this call is not folded.
local render_tool

local function summary_view(item, ctx)
  if not foldable(item, ctx) then
    return false
  end
  -- Not the first of its stretch: the call before it (reasoning aside)
  -- folds too. Only the first reads the stretch, so a long one costs one
  -- read rather than one per call.
  local i = item.index - 1
  local before = bone.chat.item(i)
  while before and before.kind == "reasoning" do
    i = i - 1
    before = bone.chat.item(i)
  end
  if before and before.kind == "tool" and foldable(before, ctx) then
    return nil
  end
  -- This call and the ones after it (reasoning between them does not
  -- break the stretch; a sub-agent does).
  local stretch = {}
  for _, t in ipairs(bone.chat.items({ around = item.index, from = item.index, kind = { "tool", "reasoning" } })) do
    if t.kind == "tool" then
      if not foldable(t, ctx) then
        break
      end
      stretch[#stretch + 1] = t
    end
  end
  -- A background job keeps its line running until it ends.
  local running = {}
  for _, t in ipairs(stretch) do
    local job = t.done and jobs.of(t)
    if (not t.done and not halted(t, ctx)) or (job and jobs.state(job) == "running") then
      running[#running + 1] = t
    end
  end
  local out = starts("tool", ctx)
  local all = summary(stretch, ctx)
  local text = {}
  for i, sp in ipairs(all) do text[i] = sp[1] end
  -- What is typed so far, in the colors of the whole line.
  local left = #typed(tool_key(item), table.concat(text), #running > 0)
  local spans = {}
  for _, sp in ipairs(all) do
    if left <= 0 then break end
    spans[#spans + 1] = { sp[1]:sub(1, left), sp[2] }
    left = left - #sp[1]
  end
  if #spans == 0 then spans[1] = { "", "ToolArgs" } end
  local mark = #running > 0 and { "  " .. running_mark(item) .. " ", "ToolRunning" } or { "    ", "Normal" }
  append(out, wrap(spans, ctx.width, { first = { mark }, rest = { { "    ", "Normal" } } }))
  if toggled[tool_key(item)] then
    for _, t in ipairs(stretch) do
      -- The summary query omits costly output; fetch it only when expanded.
      append(out, render_tool(bone.chat.item(t.index, { full = true }), ctx, true))
    end
  end
  return out
end

--- The label rows (marker on the first), then the output.
render_tool = function(item, ctx, full)
  ctx = {
    width = ctx.width, region = ctx.region, prev = ctx.prev,
    -- `full` is the call's effective expansion (the caller folds the per-call
    -- click toggle in), so views that fold their own bodies (the condensed
    -- edit stub) see it too.
    tool_expanded = full == true,
  }
  -- The tool's own view, if it has one; a sub-agent (its view's `agent`,
  -- or a call that started an agent session) is drawn as one; `output`
  -- puts the result under a view's own title.
  local content, has_view = td.view(item, ctx)
  local agent = td.agent(item, ctx, content, has_view)
  local custom = content ~= nil and not agent
  if agent then
    content = agent_content(item, ctx, agent)
  elseif not content then
    content = bone.ui.tool_content(item, ctx)
  elseif content.output and not content.body then
    local text = type(content.output) == "string" and content.output or (item.done and td.text(item))
    local group = item.is_error and (outcome(item) == "stopped" and "ToolGutter" or "ToolError") or nil
    content.body = text and output_rows(item, text, ctx.width, ctx, group) or {}
  end

  -- A view may say how the call stands when that outlives the call (an
  -- agent or a background job still working, or failing later).
  local state = content.state or (not item.done and "running") or outcome(item) or "done"
  local suffix
  if not agent then
    if state == "running" and not item.done then
      state = halted(item, ctx) or state
      suffix = state == "running" and elapsed(item) or nil
    end
    if state == "stopped" or state == "interrupted" then suffix = state end
  end
  local marker
  if state == "stopped" or state == "interrupted" then
    marker = { "  ⊘ ", "Dim" }
  elseif state == "running" then
    marker = { "  " .. running_mark(item) .. " ", "ToolRunning" }
  elseif state == "failed" then
    marker = { "  ✕ ", "ToolError" }
  elseif agent then
    marker = { "  ✓ ", "Accent" }
  else
    marker = { "    ", "Normal" }
  end
  local out = starts("tool", ctx)
  local label = {}
  local titles = title_lines(content.title)
  for i, t in ipairs(titles) do
    if suffix and i == #titles then
      t = append(append({}, t), { { " · " .. suffix, "Dim" } })
    end
    append(label, wrap(t, ctx.width, {
      first = { i == 1 and marker or { "    ", "Normal" } },
      rest = { { "    ", "Normal" } },
    }))
  end
  if not expanded(ctx) and #label > LABEL_MAX then
    local hidden = #label - (LABEL_MAX - 1)
    for i = #label, LABEL_MAX, -1 do
      label[i] = nil
    end
    label[#label + 1] = { { "    " .. more(hidden, item.name == "shell" and "command line" or "line", ctx), "ToolArgs" } }
  end
  append(out, label)

  if content.body then
    append(out, content.body)
  end
  -- Custom views' lines sit under the label; errors always show.
  local body = {}
  for _, l in ipairs(content.lines or {}) do
    for _, r in ipairs(wrap(as_spans(l, "ToolOutput"), math.max(ctx.width - 6, 1), { rest = { { "  ", "Normal" } } })) do
      body[#body + 1] = nest({ "    ", "Normal" }, r)
    end
  end
  if custom and item.is_error and #body == 0 and not (content.body and #content.body > 0) then
    body = output_rows(item, td.text(item), ctx.width, ctx, "ToolError")
  end
  append(out, body)
  return out
end

function views.tool(item, ctx)
  local mode = detail()
  if mode == "summary" then
    local folded = summary_view(item, ctx)
    if folded ~= false then return folded end
  end
  local full = mode == "full"
  if toggled[tool_key(item)] then full = not full end
  return render_tool(item, ctx, full)
end

local press
bone.on("mouse", function(ev)
  local down = press
  press = ev.action == "down" and not ev.popup and not ev.panel and ev or nil
  -- Leave selection events alone; only a release without a drag toggles.
  if ev.action ~= "up" or ev.button ~= "left" or not down or down.button ~= "left"
      or down.x ~= ev.x or down.y ~= ev.y or down.index ~= ev.index
      or not ev.index or ev.popup or ev.panel then
    return
  end
  local item = bone.chat.item(ev.index)
  if not item or not (item.kind == "tool" or item.kind == "user" and item.source) then return end
  -- A live sub-agent's title still opens its session; its report toggles.
  if item.kind == "tool" and (ev.line or 1) <= 2 and require("bone.agents").for_call(item.id) then
    return
  end
  detail() -- reset local overrides after ctrl+t changes the global level
  toggled[tool_key(item)] = not toggled[tool_key(item)]
  bone.chat.redraw(ev.index)
end)
