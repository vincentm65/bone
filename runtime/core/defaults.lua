local BASE = [[
You are bone, a coding agent working in a software repository. Use the tools to inspect files,
make changes and run commands. Be concise.

- Find the root cause, then make the smallest correct change. Prefer changing existing code to
  adding new code: no workarounds, special cases or new helpers.
- Verify with the reproduction and the existing tests for the code you changed, not the whole
  suite.
- Stop as soon as the change is verified, and reply with a short summary.]]

local MAX_IMAGE_BYTES = 20 * 1024 * 1024
local B64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
local b64_enc = {}
for i = 0, 63 do
  b64_enc[i] = B64:sub(i + 1, i + 1)
end

local function base64_encode(s)
  local n = #s
  if n == 0 then
    return ""
  end
  local chunks, out, k = {}, {}, 0
  local byte, rshift, lshift, band = string.byte, bit.rshift, bit.lshift, bit.band
  local i = 1
  while i + 2 <= n do
    local a, b, c = byte(s, i, i + 2)
    local v = lshift(a, 16) + lshift(b, 8) + c
    out[k + 1] = b64_enc[rshift(v, 18)]
    out[k + 2] = b64_enc[band(rshift(v, 12), 63)]
    out[k + 3] = b64_enc[band(rshift(v, 6), 63)]
    out[k + 4] = b64_enc[band(v, 63)]
    k, i = k + 4, i + 3
    if k == 65536 then
      chunks[#chunks + 1] = table.concat(out)
      out, k = {}, 0
    end
  end
  local rem = n - i + 1
  if rem == 1 then
    local a = byte(s, i)
    out[k + 1] = b64_enc[rshift(a, 2)]
    out[k + 2] = b64_enc[lshift(band(a, 3), 4)]
    out[k + 3] = "="
    out[k + 4] = "="
  elseif rem == 2 then
    local a, b = byte(s, i, i + 1)
    local v = lshift(a, 8) + b
    out[k + 1] = b64_enc[rshift(v, 10)]
    out[k + 2] = b64_enc[band(rshift(v, 4), 63)]
    out[k + 3] = b64_enc[lshift(band(v, 15), 2)]
    out[k + 4] = "="
  end
  if #out > 0 then
    chunks[#chunks + 1] = table.concat(out)
  end
  return #chunks == 1 and chunks[1] or table.concat(chunks)
end

bone.rpc.register("image/attach", function(args)
  local raw = type(args) == "table" and args.path or nil
  if type(raw) ~= "string" or raw == "" then
    error("image path is required", 0)
  end
  local path = raw
  if path:sub(1, 2) == "~/" then
    local home = os.getenv("HOME") or os.getenv("USERPROFILE")
    if home and home ~= "" then
      path = home:gsub("[/\\]+$", "") .. path:sub(2)
    end
  end
  local abs = path:sub(1, 1) == "/" or path:match("^%a:[/\\]") ~= nil or path:sub(1, 2) == "\\\\"
  if not abs then
    error("image path must be absolute: " .. raw, 0)
  end
  local f, oerr = io.open(path, "rb")
  if not f then
    error("cannot read " .. path .. (oerr and (": " .. oerr) or ""), 0)
  end
  local bytes, rerr = f:read(MAX_IMAGE_BYTES + 1)
  f:close()
  if not bytes then
    error("cannot read " .. path .. (rerr and (": " .. rerr) or ""), 0)
  end
  if #bytes > MAX_IMAGE_BYTES then
    error("image exceeds the 20 MiB limit", 0)
  end
  local name = (type(args.name) == "string" and args.name ~= "") and args.name
    or path:match("([^/\\]+)$")
    or "image"
  local ref, uerr = bone.attachments.upload(base64_encode(bytes), name)
  if not ref then
    error(uerr or "cannot upload image", 0)
  end
  return ref
end)

local REST = [[
If asked to change bone itself (look, keys, commands, panels): first read docs/customizing.md in
bone's config folder (~/.bone, or $BONE_CONFIG_DIR), and never edit the built-in standard or bare
libraries.
To show an image, save a PNG, JPEG or WebP and put its absolute path on a line of its own.
]]

local SHOW = [[
To show a chart, table, comparison, progress or a list to click through, or to give the user
something to use (a search, a calculator, a quiz), put a live panel beside this chat:
first read docs/show.md in bone's config folder. Do it when the user asks to see something, or
when a picture explains it better than text. This chat's ID is ]]

bone.config.system_prompt = function(ctx)
  local prompt = BASE .. "\n\nOS: " .. bone.api_info().os
  if not bone.config_dir then
    return prompt
  end
  local chat = ctx and ctx.session_id
  return prompt .. "\n\n" .. REST .. (chat and SHOW .. chat .. ".\n" or "")
end

bone.config.request_retries = 5
local RETRY_WAITS = { 2000, 4000, 8000, 15000, 20000 }

local function retryable_status(code)
  code = tonumber(code)
  return code ~= nil and (code >= 500 or code == 429 or code == 408)
end

local function transient(ev)
  local err = tostring(ev.error or "")
  local status = type(ev.response) == "table" and ev.response.status or err:match("^HTTP (%d%d%d)")
  if status then
    return retryable_status(status)
  end
  if err:match("^request failed") or err:match("^stream error") then
    return true
  end
  if not err:match("^provider error") then
    return false
  end
  local lower = err:lower()
  return lower:find("overload", 1, true) ~= nil
    or lower:find("rate limit", 1, true) ~= nil
    or retryable_status(err:match("%f[%d](5%d%d)%f[%D]") or err:match("%f[%d](429)%f[%D]"))
end

bone.hook("request_error", function(ev)
  if ev.attempt > (tonumber(bone.config.request_retries) or 0) or not transient(ev) then
    return
  end
  local headers = type(ev.response) == "table" and ev.response.headers or {}
  local after = tonumber(headers["retry-after"]) or 0
  local wait = RETRY_WAITS[ev.attempt] or RETRY_WAITS[#RETRY_WAITS]
  return { retry = math.floor(math.max(wait, math.min(after, 30) * 1000)) }
end)

local read, saved_off = pcall(function()
  return bone.settings.get("tools.disabled")
end)
local tools_off = {}
for _, name in ipairs(read and type(saved_off) == "table" and saved_off or {}) do
  tools_off[name] = true
end
if next(tools_off) then
  bone.hook("request", function(ev)
    local kept = {}
    for _, t in ipairs(ev.tools) do
      if not tools_off[t.name] then kept[#kept + 1] = t end
    end
    return { tools = kept }
  end)
  bone.hook("tool_call", function(ev)
    if tools_off[ev.name] then
      return { deny = "the user turned the " .. ev.name .. " tool off" }
    end
  end)
end

bone.config.notify_job_exit = true
bone.hook("process_exit", function(ev)
  if not bone.config.notify_job_exit or ev.state == "cancelled" then
    return
  end
  local how = ev.state == "exited" and ("exited " .. tostring(ev.code))
    or ev.state == "timed_out" and "timed out"
    or ("failed (" .. tostring(ev.error or ev.signal) .. ")")
  local secs = math.floor((ev.elapsed_ms or 0) / 1000)
  local took = secs >= 60 and ("%dm %02ds"):format(math.floor(secs / 60), secs % 60) or (secs .. "s")
  local text = ("Background job %s %s after %s: `%s`"):format(ev.id, how, took, ev.command)
  if ev.output and ev.output ~= "" then
    text = text .. "\n\nLast output:\n```\n" .. ev.output .. "\n```"
  end
  pcall(bone.queue.add, ev.session_id, text, "steer", nil, "job")
end)

bone.config.stop_thinking_loops = true
bone.config.cut_retries = 2
bone.config.empty_retries = 2

local LOOP = "the thinking kept repeating itself"
local ACT = "Take the next concrete step now (a tool call, or a short answer), and settle open "
  .. "questions by running a quick check instead of reasoning at length."
local LOOP_NOTE = "[Your last reply's thinking went in a loop, repeating the same lines, so it was "
  .. "stopped and discarded. Do not restart that line of thought. " .. ACT .. "]"
local CUT_NOTE = "[Your last reply hit the output token limit before you acted, so it was cut off. "
  .. "Do not redo that deliberation. " .. ACT .. "]"
local WINDOW, REPEATS, MIN_SENTENCE = 200, 15, 40
local TAIL, MAX_CODE = 4000, 12000

local loops, cuts = {}, {}

local function repeated(t, sentence)
  sentence = sentence:match("^%s*(.-)%s*$")
  if #sentence < MIN_SENTENCE then
    return false
  end
  t.window[#t.window + 1] = sentence
  t.counts[sentence] = (t.counts[sentence] or 0) + 1
  if #t.window > WINDOW then
    local old = table.remove(t.window, 1)
    t.counts[old] = t.counts[old] - 1
  end
  return t.counts[sentence] >= REPEATS
end

local function sentences(text, each)
  local from = 1
  for after in text:gmatch("[.!?]%s+()") do
    each(text:sub(from, after - 1))
    from = after
  end
  return text:sub(from)
end

bone.hook("stream", function(ev)
  if not bone.config.stop_thinking_loops or ev.reasoning == "" then
    return
  end
  local t = loops[ev.session_id]
  if not t or t.reply ~= ev.reply then
    t = { reply = ev.reply, rest = "", mid = false, fenced = false, window = {}, counts = {} }
    loops[ev.session_id] = t
  end
  local looped = false
  local function check(s)
    looped = repeated(t, s) or looped
  end
  local text, from = t.rest .. ev.reasoning, 1
  for line, after in text:gmatch("([^\n]*)\n()") do
    if not t.mid and line:match("^%s*```") then
      t.fenced = not t.fenced
    elseif not t.fenced then
      check(sentences(line, check))
    end
    t.mid, from = false, after
  end
  t.rest = text:sub(from)
  if not t.fenced and (t.mid or not t.rest:match("^%s*`")) then
    local rest = sentences(t.rest, check)
    t.mid = t.mid or #rest < #t.rest
    t.rest = rest
  end
  if looped then
    t.stopped = true
    return { stop = LOOP }
  end
end)

local function last_code(text)
  local found, lang, lines
  for line in (text .. "\n"):gmatch("([^\n]*)\n") do
    if lines and line:match("^%s*```%s*$") then
      found, lines = { lang = lang, body = table.concat(lines, "\n") }, nil
    elseif lines then
      lines[#lines + 1] = line
    else
      lang = line:match("^%s*```%s*([%w_+.-]*)%s*$")
      lines = lang and {} or nil
    end
  end
  return found
end

local function tail(text, keep)
  if #text <= keep then
    return text
  end
  local from = #text - keep + 1
  while from <= #text and text:byte(from) >= 0x80 and text:byte(from) < 0xC0 do
    from = from + 1
  end
  return "[…] " .. text:sub(from)
end

local function cut_note(reasoning)
  local kept, note = tail(reasoning, TAIL), CUT_NOTE
  local code = last_code(reasoning)
  if code and #code.body <= MAX_CODE and not kept:find(code.body, 1, true) then
    note = note .. "\n\nThe last code you drafted in that thinking. Write it into the file now and "
      .. "test it, rather than drafting it again:\n```" .. code.lang .. "\n" .. code.body .. "\n```"
  end
  if kept ~= "" then
    note = note .. "\n\nWhere that thinking had got to:\n" .. kept
  end
  return note
end

bone.hook("message", function(ev)
  local c = cuts[ev.session_id] or { count = 0 }
  cuts[ev.session_id] = c
  c.note = nil
  if not ev.ended or c.count >= (tonumber(bone.config.cut_retries) or 0) then
    return
  end
  local loop = loops[ev.session_id]
  if ev.ended == "length" then
    c.note = cut_note(ev.reasoning)
  elseif ev.ended == "stopped" and loop and loop.stopped then
    c.note = LOOP_NOTE
  else
    return
  end
  return { reasoning = "" }
end)

bone.hook("settle", function(ev)
  if ev.ended or (ev.content or ""):match("%S") then
    return
  end
  if (ev.continued or 0) < (tonumber(bone.config.empty_retries) or 0) then
    return { continue = "Continue.", source = "bone" }
  end
end)

bone.hook("settle", function(ev)
  local c = cuts[ev.session_id]
  if not ev.ended or not c or not c.note then
    return
  end
  local note = c.note
  c.note, c.count = nil, c.count + 1
  return { continue = note, source = "bone" }
end)

bone.hook("turn_end", function(ev)
  loops[ev.session_id], cuts[ev.session_id] = nil, nil
end)
