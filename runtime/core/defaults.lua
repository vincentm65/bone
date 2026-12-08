-- Default core settings. ~/.bone/core.lua runs after this.

local BASE = [[
You are bone, a coding assistant working in the user's terminal. Use the tools
to inspect files, make changes and run commands. Read files before editing
them. Keep changes minimal and focused, and keep answers concise.]]

-- The desktop and phone apps draw images the model points to in its reply.
-- Reading the file here (core Lua) means it also works over SSH and on phones
-- without adding path-based uploads to the core protocol.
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

# Changing bone itself

Only when the user asks to change bone itself (its look, keys, commands, panels, chat).
Otherwise ignore this section.

- Bone's look comes from UI libraries. The built-in standard and bare ones are never edited,
  and bone's built-in files are never copied whole.
- Changes go in a UI library of the user's own (a folder under libraries/), or in core.lua
  for tools, hooks, providers and this prompt.
- Before your first change, read docs/customizing.md in bone's config folder (~/.bone, or
  $BONE_CONFIG_DIR), then only the guide it points to.
- If the app uses a built-in library, ask the user first (unless they already said): which of
  their libraries to change, or a new one and its name.

# Showing images

To show the user an image, save it as a PNG, JPEG or WebP file and put its absolute path in
your reply on a line of its own, as `![description](/path/to/file.png)` or just the path.
The app draws it in the chat.
]]

bone.config.system_prompt = function(ctx)
  if not bone.config_dir then
    return BASE
  end
  return BASE .. "\n" .. REST
end

-- A background shell job the agent started has stopped: tell that session,
-- so the agent need not poll. Jobs cancelled on purpose stay quiet.
-- Set bone.config.notify_job_exit = false in core.lua to turn this off.
bone.config.notify_job_exit = true
bone.hook("process_exit", function(ev)
  if not bone.config.notify_job_exit or ev.state == "cancelled" then
    return
  end
  -- How it ended first, so a long command never hides it. The chat draws
  -- no row for this message: the call that started the job shows it.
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
