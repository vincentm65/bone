local keylabel = require("bone.keylabel")

local function catalog()
  return require("bone.catalog")
end

local M = {}

local PACKAGE = "bone-agent"
local REPO = "vincentm65/bone"
local COMPARE = "https://api.github.com/repos/" .. REPO .. "/compare/v%s...v%s"
local RELEASE = "https://api.github.com/repos/" .. REPO .. "/releases/latest"
local SCRIPT = "https://raw.githubusercontent.com/" .. REPO .. "/v%s/scripts/%s"
local GITHUB = { ["Accept"] = "application/vnd.github+json", ["User-Agent"] = "bone" }
local WINDOWS = package.config:sub(1, 1) == "\\"
local NPM = WINDOWS and "npm.cmd" or "npm"
local SPIN = { "⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏" }

local installing = false

local function from_npm()
  return os.getenv("BONE_INSTALL_KIND") == "npm"
end

local function from_source()
  local f = io.open((bone.build.source or "") .. "/Cargo.toml", "rb")
  if f then f:close() end
  return f ~= nil
end

local function trim(s)
  return (tostring(s or ""):gsub("^%s+", ""):gsub("%s+$", ""))
end

local function lines_of(s)
  local out = {}
  for line in tostring(s or ""):gmatch("[^\r\n]+") do
    if line:match("%S") then out[#out + 1] = line end
  end
  return out
end

local function last_lines(s, n)
  local all = lines_of(s)
  return table.concat(all, "\n", math.max(1, #all - n + 1))
end

local function home_short(dir)
  local home = os.getenv("HOME") or os.getenv("USERPROFILE") or ""
  if home ~= "" and (dir == home or dir:sub(1, #home + 1):gsub("\\", "/") == home:gsub("\\", "/") .. "/") then
    return "~" .. dir:sub(#home + 1)
  end
  return dir
end

local function run(argv, opts, cb)
  local tail = {}
  local function line(l)
    tail[#tail + 1] = l
    if #tail > 400 then table.remove(tail, 1) end
    if opts.on_line then opts.on_line(l) end
  end
  local ok, err = pcall(bone.job.start, argv, {
    name = "update", cwd = opts.cwd, env = opts.env, lines = true, timeout = opts.timeout or 60 * 60 * 1000,
    on_stdout = line, on_stderr = line,
    on_exit = function(r)
      local out = table.concat(tail, "\n")
      if r.state == "failed" then out = tostring(r.error or (argv[1] .. " did not start")) end
      cb(r.state == "exited" and r.code == 0, out)
    end,
  })
  if not ok then cb(false, tostring(err)) end
end

local function each(cmds, cwd, cb)
  local outs = {}
  local function step(i)
    if i > #cmds then return cb(outs) end
    run(cmds[i], { cwd = cwd, timeout = 120000 }, function(ok, out)
      outs[i] = ok and out or false
      step(i + 1)
    end)
  end
  step(1)
end

local function latest_version(cb)
  local npm = from_npm()
  local req = npm and { url = "https://registry.npmjs.org/" .. PACKAGE .. "/latest" } or { url = RELEASE, headers = GITHUB }
  req.timeout = 10000
  bone.http(req, function(res)
    local ok, v = pcall(bone.json.decode, res and res.status == 200 and res.body or "")
    local tag = ok and type(v) == "table" and (npm and v.version or v.tag_name)
    local latest = type(tag) == "string" and tag:gsub("^v", ""):match("^%d+%.%d+%.%d+[%w%.%-+]*$") or nil
    cb(latest and not catalog().at_least(bone.version, latest) and latest or nil)
  end)
end

local function release_changes(latest, cb)
  bone.http({ url = COMPARE:format(bone.version, latest), timeout = 10000, headers = GITHUB }, function(res)
    local ok, v = pcall(bone.json.decode, res and res.status == 200 and res.body or "")
    local changes = {}
    for _, c in ipairs(ok and type(v) == "table" and v.commits or {}) do
      local msg = type(c) == "table" and type(c.commit) == "table" and c.commit.message
      if type(msg) == "string" then table.insert(changes, 1, msg:match("^[^\r\n]*")) end
    end
    cb(changes)
  end)
end

local function git_state(cb)
  local commit = (bone.build.commit or ""):gsub("%-dirty$", "")
  local dir = bone.build.source or ""
  if not commit:match("^%x+$") or dir == "" then
    return cb(nil)
  end
  each({
    { "git", "fetch", "--quiet", "origin" },
    { "git", "log", "--format=%s", commit .. "..origin/main" },
    { "git", "status", "--porcelain", "--untracked-files=no" },
    { "git", "rev-list", "--count", "origin/main..HEAD" },
    { "git", "rev-parse", "--abbrev-ref", "HEAD" },
    { "git", "rev-parse", "--short", "origin/main" },
  }, dir, function(o)
    if not o[2] then return cb(nil) end
    local g = { dir = dir, commit = commit:sub(1, 7), changes = lines_of(o[2]), target = trim(o[6]) }
    g.behind = #g.changes
    if g.behind == 0 then return cb(g) end
    if g.target ~= "" and g.target == bone.settings.get("update.installed") then
      g.pending = true
      return cb(g)
    end
    local where = home_short(dir)
    local branch, ahead = trim(o[5]), tonumber(trim(o[4])) or 0
    if not o[1] then
      g.blocked = "git fetch failed in " .. where .. "; check the network and /update again."
    elseif branch ~= "main" then
      g.blocked = where .. " is on branch " .. branch .. "; switch to main to update it here."
    elseif #lines_of(o[3]) > 0 then
      g.blocked = where .. " has uncommitted changes; commit or stash them, then /update."
    elseif ahead > 0 then
      g.blocked = ("%s has %d commit%s that are not on origin/main; rebase or merge, then /update.")
        :format(where, ahead, ahead == 1 and "" or "s")
    end
    cb(g)
  end)
end

local function find(cb)
  catalog().index(function(entries, err)
    local plugins = {}
    for _, e in ipairs(entries or {}) do
      if e.state == "update" and e.kind ~= "tui" and catalog().at_least(bone.version, e.min_bone_version) then
        plugins[#plugins + 1] = e
      end
    end
    local found = { plugins = plugins, changes = {}, err = not entries and tostring(err or "no answer") or nil }
    if from_npm() or not from_source() then
      return latest_version(function(latest)
        if latest and latest == bone.settings.get("update.installed") then
          found.pending = latest
          return cb(found)
        end
        found.latest = latest
        if not latest then return cb(found) end
        release_changes(latest, function(changes)
          found.changes = changes
          cb(found)
        end)
      end)
    end
    git_state(function(g)
      found.git = g
      if g then
        found.changes = g.changes
        found.pending = g.pending and g.target or nil
      end
      cb(found)
    end)
  end)
end

local function core_update(found)
  return found.latest ~= nil or (found.git and found.git.behind > 0 and not found.git.pending) or false
end

local function describe(found)
  local names = {}
  for _, e in ipairs(found.plugins) do
    names[#names + 1] = catalog().label(e) .. " " .. tostring(e.version)
  end
  local what = found.latest and ("bone " .. bone.version .. " → " .. found.latest)
    or core_update(found) and ("bone " .. found.git.commit .. " → " .. found.git.target)
    or ""
  if #names > 0 then
    what = what .. (what ~= "" and "; " or "") .. "plugins: " .. table.concat(names, ", ")
  end
  return what
end

local function brief(found)
  local what = describe(found)
  if bone.text.width(what) <= 48 then return what end
  local parts = {}
  if found.latest then
    parts[1] = "bone " .. found.latest
  elseif core_update(found) then
    parts[1] = ("bone (%d new commit%s)"):format(found.git.behind, found.git.behind == 1 and "" or "s")
  end
  if #found.plugins > 0 then
    parts[#parts + 1] = #found.plugins .. (#found.plugins == 1 and " plugin" or " plugins")
  end
  return table.concat(parts, ", ")
end

local function notify_done(text, level)
  if keylabel.is_gui() and not bone.gui.window_info().focused then bone.gui.notify("bone", text) end
  bone.notify(text, level)
end

local function permission_fix(latest)
  local cmd = "npm install -g " .. PACKAGE .. "@" .. latest
  if WINDOWS then
    return "npm cannot write its global folder. Open a terminal as Administrator and run: " .. cmd, cmd
  end
  local fix = "npm config set prefix ~/.npm-global && " .. cmd
  return "npm cannot write its global folder. Run `sudo " .. cmd .. "`, or move npm to a folder you own: `"
    .. fix .. "`, then add ~/.npm-global/bin to PATH.", fix
end

local function npm_steps(latest, st)
  return {
    { text = "Installing bone " .. latest .. " with npm", fn = function(done, detail)
      run({ NPM, "install", "-g", PACKAGE .. "@" .. latest, "--loglevel=error" }, { on_line = detail }, function(ok, out)
        if ok then return done(true) end
        local low = out:lower()
        if low:find("eacces") or low:find("eperm") or low:find("permission denied") then
          local why, cmd = permission_fix(latest)
          return done(false, why, cmd)
        end
        done(false, last_lines(out, 3) ~= "" and last_lines(out, 3) or "npm failed")
      end)
    end },
    { text = "Updating the desktop app shortcut", fn = function(done)
      run({ NPM, "root", "-g" }, {}, function(ok, out)
        local root = ok and lines_of(out)[1]
        if not root then return done(true) end
        run({ "node", root .. "/" .. PACKAGE .. "/bin/bone.js", "desktop", "--refresh" }, {}, function()
          local exe = bone.build.exe or ""
          local base, name = exe:match("^(.*[\\/]" .. PACKAGE:gsub("%-", "%%-") .. "[\\/]node_modules)[\\/][^\\/]+[\\/]([^\\/]+)$")
          if WINDOWS and base then
            local program = base .. "\\" .. latest .. "\\" .. name
            local f = io.open(program, "rb")
            if f then
              f:close()
              st.program = program
            end
          end
          done(true)
        end)
      end)
    end },
  }
end

local function release_steps(latest, st)
  local exe = bone.build.exe or ""
  local dir, file = exe:match("^(.*)[\\/]([^\\/]+)$")
  st.program = dir and exe or nil
  local argv = WINDOWS and { "powershell.exe", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command",
    "& ([scriptblock]::Create((Invoke-RestMethod $env:BONE_SCRIPT))) -Version $env:BONE_VERSION -Dir $env:BONE_DIR -Name $env:BONE_NAME -NoDesktop" }
    or { "bash", "-c", "set -o pipefail; curl -fsSL \"$BONE_SCRIPT\" | bash -s -- --version \"$BONE_VERSION\" --dir \"$BONE_DIR\" --name \"$BONE_NAME\" --no-desktop" }
  local env = { BONE_SCRIPT = SCRIPT:format(latest, WINDOWS and "install.ps1" or "install.sh"),
    BONE_VERSION = latest, BONE_DIR = dir, BONE_NAME = file and (file:gsub("%.exe$", "")) }
  return {
    { text = "Downloading and installing bone " .. latest, fn = function(done, detail)
      if not dir then return done(false, "bone cannot tell where it is installed; run the install script again") end
      run(argv, { env = env, on_line = detail }, function(ok, out)
        done(ok, not ok and (last_lines(out, 4) ~= "" and last_lines(out, 4) or "the install script failed") or nil)
      end)
    end },
  }
end

local function git_steps(g, st)
  local exe = bone.build.exe or ""
  local slash = function(p) return (p:gsub("\\", "/")) end
  local release = slash(g.dir) .. "/target/release/"
  local in_tree = slash(exe):sub(1, #release) == release
  local steps = {
    { text = "Pulling " .. g.behind .. (g.behind == 1 and " commit" or " commits") .. " from origin/main",
      fn = function(done, detail)
        run({ "git", "pull", "--ff-only", "origin", "main" }, { cwd = g.dir, on_line = detail }, function(ok, out)
          done(ok, not ok and (last_lines(out, 3) .. "\nResolve it in " .. home_short(g.dir) .. ", then /update.") or nil)
        end)
      end },
  }
  local aside
  if WINDOWS and in_tree then
    steps[#steps + 1] = { text = "Moving the running bone aside", fn = function(done)
      aside = exe .. ".old"
      os.remove(aside)
      if io.open(aside, "rb") then aside = exe .. "." .. os.time() .. ".old" end
      local ok, err = os.rename(exe, aside)
      if not ok then aside = nil end
      done(ok, not ok and ("cannot move " .. exe .. " aside: " .. tostring(err)) or nil)
    end }
  end
  local name, dir = exe:match("^(.*)[\\/]([^\\/]+)$")
  name, dir = dir, name
  local build = { "cargo", "build", "--release", "--locked", "-p", "bone" }
  local install = (in_tree or not name) and build
    or WINDOWS and { "powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", g.dir .. "\\scripts\\install.ps1",
      "-Name", (name:gsub("%.exe$", "")), "-Dir", dir, "-NoDesktop" }
    or { g.dir .. "/scripts/install.sh", "--name", name, "--dir", dir, "--no-desktop" }
  steps[#steps + 1] = { text = install == build and "Building bone (this takes a few minutes)"
      or "Building and installing bone as " .. home_short(exe),
    fn = function(done, detail)
      run(install, { cwd = g.dir, on_line = detail }, function(ok, out)
        if not ok then
          if aside then os.rename(aside, exe) end
          return done(false, last_lines(out, 4))
        end
        done(true)
      end)
    end }
  return steps
end

local function plugin_step(e)
  return { text = "Updating " .. catalog().label(e) .. " to " .. tostring(e.version), fn = function(done)
    catalog().install(e, function(ok, err)
      done(ok and not err, err and tostring(err) or nil)
    end)
  end }
end

local function resume_args(session_id)
  local out, given, i = {}, bone.build.args or {}, 1
  while i <= #given do
    local a = given[i]
    if a == "-r" or a == "--resume" then
      if given[i + 1] and not given[i + 1]:match("^%-") then i = i + 1 end
    else
      out[#out + 1] = a
    end
    i = i + 1
  end
  out[#out + 1] = "-r"
  out[#out + 1] = session_id
  return out
end

function M.restart(program, cb)
  bone.request("session/active", {}, function(active)
    if type(active) == "table" and #active > 0 then
      return cb and cb(false, "a reply is still running; restart when it finishes")
    end
    local args
    local ok, s = pcall(function() return bone.chat.session() end)
    if not keylabel.is_gui() and ok and type(s) == "table" and s.session_id then
      args = resume_args(s.session_id)
    end
    local started = false
    local function go()
      if started then return end
      started = true
      bone.restart({ program = program, args = args })
    end
    for _, a in ipairs(bone.build.args or {}) do
      if a == "--connect" then return go() end
    end
    bone.on("server/disconnected", go)
    bone.request("core/stop", {}, function(r, err)
      if (type(r) == "table" and r.stopping == false) or (err and not tostring(err):lower():find("disconnect")) then
        return go()
      end
      bone.defer(5000, go)
    end)
  end)
end

function M.page(opts, hooks)
  local st = { step = "checking", sel = 1, picked = {}, log = {} }
  local redraw, close = hooks.changed, hooks.close

  local function load(found)
    st.found = found
    st.what = describe(found)
    st.core = core_update(found)
    st.blocked = st.core and found.git and found.git.blocked or nil
    for _, e in ipairs(found.plugins) do st.picked[e.name] = true end
    st.step = (st.core or #found.plugins > 0) and "ready" or "none"
    st.sel = 1
    redraw()
  end

  local function rows()
    local out = {}
    local function action(id, label) out[#out + 1] = { action = id, label = label } end
    if st.step == "ready" then
      if not st.blocked then action("apply", "Update now") end
      for _, e in ipairs(st.found.plugins) do
        out[#out + 1] = { plugin = e, label = catalog().label(e) .. " " .. tostring(e.version) }
      end
      if st.blocked and #st.found.plugins > 0 then action("apply", "Update plugins") end
      if not st.blocked then action("skip", "Skip this version") end
      action("close", "Not now")
    elseif st.step == "none" then
      if st.found and st.found.pending then action("restart", "Restart now") end
      action("close", "Close")
    elseif st.step == "done" and st.failed then
      action("retry", "Try again")
      if st.fix and bone.clipboard then action("copy", "Copy the command") end
      action("close", "Close")
    elseif st.step == "done" then
      if st.installed then action("restart", "Restart now") end
      action("close", st.installed and "Later" or "Close")
    end
    return out
  end

  local function apply()
    local steps = {}
    local f = st.found
    local core = st.core and not st.blocked
    if core then
      steps = f.latest and (from_npm() and npm_steps or release_steps)(f.latest, st) or git_steps(f.git, st)
    end
    local core_steps = #steps
    for _, e in ipairs(f.plugins) do
      if st.picked[e.name] then steps[#steps + 1] = plugin_step(e) end
    end
    st.step, st.log, st.failed, st.fix, st.note, st.detail = "applying", {}, nil, nil, nil, nil
    installing = true
    local function finish()
      installing = false
      st.step, st.sel = "done", 1
      if core and not st.failed then
        st.installed = f.latest or f.git.target
        bone.settings.set("update.installed", st.installed)
      end
      if st.closed then
        local said = st.failed and ("bone update failed: " .. st.failed .. " · /update")
          or st.installed and ((f.latest and ("bone " .. f.latest) or "The new bone")
            .. " is installed; it takes effect next start")
          or "plugins updated"
        notify_done(said, (st.failed or st.note) and "error" or nil)
      end
      redraw()
    end
    local function step(i)
      local s = steps[i]
      if not s then return finish() end
      local entry = { text = s.text, state = "active" }
      st.log[#st.log + 1] = entry
      st.detail = nil
      redraw()
      s.fn(function(ok, why, fix)
        entry.state = ok and "done" or "error"
        if not ok and i <= core_steps then
          st.failed, st.fix = trim(why or "it did not finish"), fix
          return finish()
        elseif not ok then
          st.note = { trim(why or "it did not finish"), true }
        end
        step(i + 1)
      end, function(line)
        st.detail = line
        redraw()
      end)
    end
    step(1)
  end

  local function restart()
    st.note = { "Restarting…" }
    redraw()
    M.restart(st.program, function(_, why)
      st.note = { "Not now: " .. why .. ".", true }
      redraw()
    end)
  end

  local function on_key(k)
    if st.step == "applying" or st.step == "checking" then
      if k == "esc" or k == "q" then
        st.closed = true
        close()
        if st.step == "applying" then bone.notify("Updating in the background; bone says when it is done") end
      end
      return true
    end
    local list = rows()
    local row = list[st.sel]
    if k == "esc" or k == "q" or k == "ctrl+c" then
      st.closed = true
      close()
    elseif k == "up" or k == "wheelup" or k == "ctrl+p" then
      st.sel = st.sel > 1 and st.sel - 1 or #list
    elseif k == "down" or k == "wheeldown" or k == "ctrl+n" or k == "tab" then
      st.sel = st.sel < #list and st.sel + 1 or 1
    elseif row and row.plugin and (k == "space" or k == "enter") then
      st.picked[row.plugin.name] = not st.picked[row.plugin.name] or nil
    elseif row and k == "enter" then
      st.note = nil
      if row.action == "apply" or row.action == "retry" then
        apply()
      elseif row.action == "skip" then
        bone.settings.set("update.skip", st.what)
        bone.notify("Skipped: no more notices for it · /update to install it anyway")
        st.closed = true
        close()
      elseif row.action == "restart" then
        restart()
      elseif row.action == "copy" then
        bone.clipboard.copy(st.fix)
        st.note = { "Copied: " .. st.fix }
      else
        st.closed = true
        close()
      end
    end
    return true
  end

  local function hint()
    if st.step == "applying" or st.step == "checking" then return "esc hide (it keeps going)" end
    local row = rows()[st.sel]
    return "↑↓ move · " .. (row and row.plugin and "space pick · " or "enter choose · ") .. "esc close"
  end

  if opts.found then
    load(opts.found)
  else
    find(function(found)
      if found.err and not core_update(found) and not found.pending and #found.plugins == 0 then
        st.note = { "Could not reach the plugin catalog: " .. found.err, true }
      end
      load(found)
    end)
  end

  return { st = st, opts = opts, rows = rows, hint = hint, on_key = on_key, apply = apply }
end

function M.title(st)
  local f = st.found or {}
  if st.step == "checking" then
    return "Checking for updates", "Looking at " .. (from_npm() and "npm" or from_source() and "git" or "GitHub releases")
      .. " and the plugin catalog."
  elseif st.step == "none" then
    if f.pending then
      return "Restart to finish", "A newer bone is installed. Restart now to use it; your chat comes back."
    end
    return "bone is up to date", "bone " .. bone.version .. " and its plugins are the newest."
  elseif st.step == "ready" then
    if st.blocked then return "Can't update this checkout", st.blocked end
    if f.latest then
      return "bone " .. f.latest .. " is out", "You have " .. bone.version .. ". Pick what to install, then Update now."
    end
    if st.core then
      return ("bone has %d new commit%s"):format(f.git.behind, f.git.behind == 1 and "" or "s"),
        "Update pulls, builds and installs it in " .. home_short(f.git.dir) .. "."
    end
    return "Plugin updates", "Pick the plugins to update; they load at once."
  elseif st.step == "applying" then
    return "Updating", (st.log[#st.log] or {}).text or ""
  elseif st.failed then
    return "Update failed", "Nothing was lost; here is what happened."
  elseif st.installed then
    return f.latest and ("bone " .. f.latest .. " is installed") or "The new bone is installed",
      "Restart now to use it; your chat comes back."
  end
  return "Plugins updated", "They are loaded and ready."
end

function M.version_line(st)
  local f = st.found or {}
  if f.latest then return bone.version, f.latest end
  if st.core then return f.git.commit, f.git.target .. " (origin/main)" end
  return nil
end

local function render(page, ctx)
  local setup = require("bone.setup")
  local st = page.st
  local append, pad_to = setup.append, setup.pad_to
  local full_w, full_h = math.max(ctx.width, 30), math.max(ctx.height or 24, 12)
  local w = math.min(full_w - 2, 100)
  local tw = w - 3
  local now = bone.now()
  local spin = SPIN[math.floor(now / 100) % #SPIN + 1]
  local animate = st.step == "applying" or st.step == "checking"
  local title, sub = M.title(st)
  local out = { "" }
  for k = 1, 4 do out[#out + 1] = append({ { "   " } }, setup.MARK[k]) end
  append(out[3], { { "   " }, { title, st.failed and "ErrorMsg" or "SetupBrand" } })
  local subs = bone.text.wrap({ { sub, "Dim" } }, math.max(tw - 10, 10))
  for k = 1, math.min(#subs, 2) do append(append(out[k + 3], { { "   " } }), subs[k]) end
  out[#out + 1] = { { "   " }, { string.rep("─", tw), "WinSeparator" } }
  out[#out + 1] = ""

  local body, foot, at = {}, {}, {}
  local function emit(line) body[#body + 1] = line end
  local function para(text, hl, max)
    local wrapped = {}
    for _, l in ipairs(lines_of(text)) do
      for _, row in ipairs(bone.text.wrap({ { l, hl } }, tw)) do wrapped[#wrapped + 1] = row end
    end
    for i = 1, math.min(#wrapped, max or 4) do emit(append({ { "   " } }, wrapped[i])) end
  end
  local function section(label)
    emit({ { "   " }, { label, "Dim" },
      { " " .. string.rep("─", math.max(tw - bone.text.width(label) - 1, 0)), "WinSeparator" } })
  end

  if st.step == "checking" then
    emit({ { "   " }, { spin .. " ", "SetupSky" }, { "checking…", "Dim" } })
  elseif st.step == "applying" or st.step == "done" then
    for _, e in ipairs(st.log) do
      local mark = e.state == "active" and { spin .. " ", "SetupSky" }
        or e.state == "error" and { "✗ ", "ErrorMsg" } or { "✓ ", "Success" }
      emit({ { "   " }, mark, { bone.text.truncate(e.text, tw - 2), e.state == "active" and "Normal" or "Dim" } })
    end
    if st.step == "applying" and st.detail then
      emit({ { "     " }, { bone.text.truncate(st.detail, tw - 2), "Dim" } })
    end
    if st.failed then
      emit("")
      para(st.failed, "ErrorMsg", 6)
    end
  else
    local from, to = M.version_line(st)
    if from then
      emit({ { "   " }, { from, "Dim" }, { "  →  ", "SetupSky" }, { to, "SetupBrand" } })
      emit("")
    end
    local changes = st.found.changes or {}
    if st.core and #changes > 0 then
      section("What changed")
      local room = math.max(3, full_h - #out - 12 - #page.rows())
      for i = 1, math.min(#changes, room) do
        emit({ { "   • ", "SetupSky" }, { bone.text.truncate(changes[i], tw - 2), "Normal" } })
      end
      if #changes > room then emit({ { ("     … and %d more"):format(#changes - room), "Dim" } }) end
      emit("")
    end
  end

  local list = page.rows()
  st.sel = math.max(1, math.min(st.sel, math.max(#list, 1)))
  local plugins_shown = false
  for i, r in ipairs(list) do
    local on = i == st.sel
    local line = { { on and " › " or "   ", on and "SetupBrand" or nil } }
    if r.plugin then
      if not plugins_shown then
        plugins_shown = true
        if i > 1 then emit("") end
        section("Plugins")
      end
      local picked = st.picked[r.plugin.name]
      append(line, { { "[", on and "Selection" or "Dim" }, { picked and "✓" or " ", on and "Selection" or "Success" },
        { "] ", on and "Selection" or "Dim" }, { r.label, on and "Selection" or "Normal" } })
    else
      if i > 1 and list[i - 1].plugin then emit("") end
      line[#line + 1] = { r.label, on and "Selection" or "SetupBrand" }
    end
    emit(on and pad_to(line, w, "Selection") or line)
    at[i] = #body
  end

  if st.note then
    local wrapped = bone.text.wrap({ { st.note[1], st.note[2] and "ErrorMsg" or "Dim" } }, tw)
    for i = 1, math.min(#wrapped, 3) do foot[#foot + 1] = append({ { "   " } }, wrapped[i]) end
  end
  foot[#foot + 1] = ""
  foot[#foot + 1] = setup.hint_line(page.hint())

  local avail = math.max(full_h - #out - #foot - 1, 3)
  local top = math.max(0, math.min((at[st.sel] or 0) - avail, math.max(#body - avail, 0)))
  for k = top + 1, math.min(#body, top + avail) do out[#out + 1] = body[k] end
  while #out < full_h - #foot do out[#out + 1] = "" end
  append(out, foot)
  if animate then bone.ui.refresh_in(80) end
  local margin = string.rep(" ", math.max(0, math.floor((full_w - w) / 2)))
  for i, l in ipairs(out) do
    if type(l) == "string" then
      out[i] = { { margin .. l } }
    else
      table.insert(l, 1, { margin })
    end
  end
  return out
end

local FULL = 10000

function M.open(found)
  require("bone.setup").brand_colors()
  local id
  local page = M.page({ found = found }, {
    changed = function() if id then bone.ui.update(id, {}) end end,
    close = function() bone.ui.close(id) end,
  })
  local view = bone.ui.windows.update
  local spec = view and view(page) or { lines = function(ctx) return render(page, ctx) end }
  if not spec.anchor then
    spec.anchor, spec.row, spec.col, spec.width, spec.height = "screen", 0, 0, FULL, FULL
  end
  spec.on_key = page.on_key
  id = bone.ui.popup(spec)
  return id
end

local function auto_install(found)
  local st = {}
  local steps = npm_steps(found.latest, st)
  installing = true
  steps[1].fn(function(ok, why)
    if not ok then
      installing = false
      return notify_done("bone " .. found.latest .. " did not install: " .. tostring(why) .. " · /update", "error")
    end
    steps[2].fn(function()
      installing = false
      bone.settings.set("update.installed", found.latest)
      notify_done("bone " .. found.latest .. " installed; it takes effect next start")
    end, function() end)
  end, function() end)
end

function M.check()
  if bone.settings.get("update.check") == false then
    return
  end
  find(function(found)
    local said = {}
    if found.pending then
      said[1] = "A newer bone is installed · /update to restart into it"
    end
    if found.latest and from_npm() and bone.settings.get("update.auto") == true then
      auto_install(found)
      found.latest, found.changes = nil, {}
    end
    local core = core_update(found)
    if (core or #found.plugins > 0) and bone.settings.get("update.skip") ~= describe(found) then
      if keylabel.is_gui() then return M.open(found) end
      said[#said + 1] = "Update available: " .. brief(found) .. " · /update"
    end
    if #said > 0 then
      bone.notify(table.concat(said, "\n"))
    end
  end)
end

bone.on("settings/changed", function(ev)
  if ev.path ~= "update.installed" or installing or type(ev.value) ~= "string" then return end
  if ev.value == bone.version or (bone.build.commit or ""):sub(1, #ev.value) == ev.value then return end
  bone.notify("A newer bone was installed · /update to restart this window into it")
end)

bone.cmd.create("update", function()
  M.open()
end, { desc = "install bone and plugin updates" })

return M
