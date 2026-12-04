-- Default core settings. ~/.bone/core.lua runs after this.

local BASE = [[
You are bone, a coding assistant working in the user's terminal. Use the tools
to inspect files, make changes and run commands. Read files before editing
them. Keep changes minimal and focused, and keep answers concise.]]

-- The apps by client name: what they are called, their folder in a library
-- and the file in the config dir that says which library they use.
local APPS = {
  ["bone-tui"] = { name = "terminal app (TUI)", folder = "tui", choice = "library", key = "tui" },
  ["bone-gui"] = { name = "desktop app (GUI)", folder = "gui", choice = "gui-library", key = "gui" },
}

--- The system prompt's part on changing bone itself, for the user of the
--- app `client` ("bone-tui", "bone-gui"; anything else is unknown): which
--- UI library it uses and exactly what to do, so the agent never guesses.
local function customizing(client)
  local home = bone.config_dir
  if not home then
    return ""
  end
  local libs = bone.ui_libraries()
  local out = {
    "",
    "# Changing bone itself",
    "",
    "Follow this only when the user asks to change bone itself: how its app looks or behaves (layout,",
    "colors, keys, slash commands, panels, the chat). For any other task, ignore this section.",
    "",
    "Rules:",
    "- Bone's look comes from a UI library. The built-in ones, standard and bare, can never be changed:",
    "  never edit bone's source code or its built-in files, and never copy a built-in file whole.",
    "- Every change to the app goes in a UI library of the user's own, a folder in " .. libs.dir .. "/.",
    "- Before your first edit, read " .. home .. "/docs/customizing.md. It says which file to change",
    "  for each kind of change and how; then read only the guide it points to.",
    "- Core changes (tools, hooks, providers, this prompt) are not UI: they go in " .. home .. "/core.lua.",
    "",
  }
  local function add(line)
    out[#out + 1] = line
  end
  local mine = {}
  for _, l in ipairs(libs.mine) do
    mine[#mine + 1] = l.name
  end
  local app = APPS[type(client) == "string" and client or ""]
  if not app then
    add("Which of bone's apps the user is in is not known. If it matters, ask: the terminal app (TUI) keeps")
    add("its files in a library's tui/ folder and its choice in " .. home .. "/library; the desktop app (GUI)")
    add("in gui/ and " .. home .. "/gui-library. The user's own libraries: "
      .. (#mine > 0 and table.concat(mine, ", ") or "none") .. ".")
    return table.concat(out, "\n")
  end
  local active = libs[app.key]
  local builtin = active == "standard" or active == "bare"
  local entry = app.folder .. "/defaults.lua"
  local line = ('bone.builtin("%s/%s.lua")'):format(app.folder, active == "bare" and "bare" or "defaults")
  add(("The user is in bone's %s. It uses %s."):format(
    app.name, builtin and ("the built-in " .. active .. " UI library") or ('their own UI library "' .. active .. '"')))
  add("The user's own UI libraries: " .. (#mine > 0 and table.concat(mine, ", ") or "none") .. ".")
  add("")
  add("What to do:")
  local make = "create " .. libs.dir .. "/NAME/" .. entry .. " containing exactly this line,\n"
    .. "   which runs the built-in UI (your changes go after it):\n"
    .. "     " .. line
  local switch = "Switch the " .. app.name .. " to it: write just NAME to " .. home .. "/" .. app.choice
    .. ". The app reloads by itself."
  if not builtin then
    add(('Do not ask which library to change: make the change in "%s" (%s/%s/) directly.'):format(
      active, libs.dir, active))
    add(("If %s/%s/%s does not exist yet, first create it containing exactly this line:"):format(libs.dir, active, entry))
    add("  " .. line)
  elseif #mine == 0 then
    add("1. Ask the user only this (skip it if they already answered in this conversation):")
    add(('   "Bone\'s %s look can\'t be changed directly, so I\'ll make you your own UI library based on it.'):format(active))
    add('   What should I call it?"')
    add("   A name is letters, digits, - or _.")
    add("2. Make the library: " .. make)
    add("3. " .. switch)
    add("4. Make the change in " .. libs.dir .. "/NAME/.")
  else
    add("1. Ask the user only this (skip it if they already answered in this conversation):")
    add(('   "Bone\'s %s look can\'t be changed directly. Which of your UI libraries should I change: %s,'):format(
      active, table.concat(mine, ", ")))
    add('   or a new one?" For a new one, also ask its name (letters, digits, - or _).')
    add("2. For a new one, make the library: " .. make)
    add("   For an existing one: if its " .. entry .. " does not exist yet, create it with that same line.")
    add("3. " .. switch)
    add("4. Make the change in " .. libs.dir .. "/NAME/.")
  end
  return table.concat(out, "\n")
end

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

local IMAGES = [[

# Showing images

To show the user an image (a screenshot, a chart you rendered, a picture you
downloaded), save it as a PNG, JPEG or WebP file and put its absolute path in
your reply on a line of its own, as `![short description](/path/to/file.png)`
or just the path. The app draws it in the chat.
]]

bone.config.system_prompt = function(ctx)
  local images = ctx.client == "bone-gui" and IMAGES or ""
  return BASE .. "\n" .. customizing(ctx.client) .. images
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
