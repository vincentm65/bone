-- The plugin catalog: packages to install into ~/.bone/plugins, from
-- settings "catalog.url" (default: the main branch of the bone-catalog
-- repository on GitHub) or a local folder ("~/projects/bone-catalog").
-- The source holds catalog.json, plugins/<name>/<files> and tuis/<name>/<files>
-- (kind "tui": TUI libraries, installed into ~/.bone/libraries); every file is
-- checked against catalog.json's SHA-256 before anything is installed.
--
--   local catalog = require("bone.catalog")
--   catalog.index(function(entries, err) end)   -- with .state for each
--   catalog.install(entry, function(ok, err) end)
--   catalog.remove(name, function(ok, err) end, kind)
--   catalog.open()                              -- the /catalog page
-- The page supports space to select, a to select all available/updated
-- packages, and one confirmation to install the selection.

local M = {}

local OMIT = { history = true, cron = true, themes = true }

M.DEFAULT_URL = "https://raw.githubusercontent.com/vincentm65/bone-catalog/refs/heads/main"

local function home(path)
  if path:sub(1, 2) == "~/" then
    return (os.getenv("HOME") or "") .. path:sub(2)
  end
  return path
end

--- Where packages come from: a URL, or a local folder.
function M.source()
  local s = bone.settings.get("catalog.url")
  return type(s) == "string" and s ~= "" and s or M.DEFAULT_URL
end

local function local_dir(source)
  local dir = source:match("^file://(.+)$") or source
  if dir:sub(1, 1) == "/" or dir:sub(1, 2) == "~/" then
    return home(dir)
  end
end

local function read_file(path)
  local f = io.open(path, "rb")
  if not f then
    return nil
  end
  local text = f:read("*a")
  f:close()
  return text
end

-- One file of the source: cb(text) or cb(nil, err).
local function fetch(rel, cb)
  local source = M.source()
  local dir = local_dir(source)
  if dir then
    local text = read_file(dir .. "/" .. rel)
    if text then
      return cb(text)
    end
    return cb(nil, "cannot read " .. dir .. "/" .. rel)
  end
  bone.http({ url = source:gsub("/$", "") .. "/" .. rel, timeout = 20000 }, function(res, err)
    if not res then
      return cb(nil, tostring(err))
    end
    if res.status < 200 or res.status >= 300 then
      return cb(nil, rel .. ": HTTP " .. tostring(res.status))
    end
    cb(res.body or "")
  end)
end

local function plugins_dir(kind)
  return (bone.config_dir or (os.getenv("HOME") .. "/.bone")) .. (kind == "tui" and "/libraries" or "/plugins")
end

local function installed_names(kind)
  local out = {}
  for _, e in ipairs(bone.fs.list(plugins_dir(kind)) or {}) do
    if e.type == "dir" and e.name:sub(1, 1) ~= "." then
      out[e.name] = true
    end
  end
  return out
end

--- Why `entry` cannot be installed here, or nil: it needs a newer bone,
--- or its catalog entry's `os` list (e.g. { "linux", "macos" }) leaves
--- this system out.
function M.blocked(entry)
  if not M.at_least(bone.version, entry.min_bone_version) then
    return ("needs bone %s or newer (this is %s)"):format(entry.min_bone_version, bone.version)
  end
  local here = bone.api_info().os
  if type(entry.os) == "table" and here then
    for _, os_name in ipairs(entry.os) do
      if os_name == here then
        return nil
      end
    end
    return "does not run on " .. here
  end
  return nil
end

-- A catalog entry's file path must stay inside its package.
local function safe_path(p)
  return type(p) == "string" and p:sub(1, 1) ~= "/" and not p:find("%.%.")
end

-- "update" when an installed file differs from the catalog's; for a TUI,
-- which is yours to edit, only when the catalog's version is newer.
-- A plugin newer than the catalog's (a local build) is never an "update":
-- installing the catalog's copy would downgrade it.
-- "unavailable" when it is not installed and cannot be here (M.blocked).
local function state_of(entry, installed)
  if not installed[entry.name] then
    return M.blocked(entry) and "unavailable" or "available"
  end
  local dir = plugins_dir(entry.kind) .. "/" .. entry.name
  local ok, m = pcall(bone.json.decode, read_file(dir .. "/manifest.json") or "")
  local have = ok and type(m) == "table" and m.version
  if entry.kind == "tui" then
    return have and not M.at_least(have, entry.version) and "update" or "installed"
  end
  if have and entry.version and have ~= entry.version and M.at_least(have, entry.version) then
    return "installed"
  end
  for _, f in ipairs(entry.files or {}) do
    local text = safe_path(f.path) and read_file(dir .. "/" .. f.path)
    if not text or bone.sha256(text) ~= f.sha256 then
      return "update"
    end
  end
  return "installed"
end

--- Which frontends a package's UI runs in: its catalog entry's
--- `frontends` list when it has one, else what its files say (ui.lua is
--- both, tui.lua and gui.lua one each). Returns the list and whether it has
--- a core half.
function M.frontends(entry)
  local core, ui, tui, gui = false, false, false, false
  for _, f in ipairs(entry.files or {}) do
    core = core or f.path == "core.lua"
    ui = ui or f.path == "ui.lua"
    tui = tui or f.path == "tui.lua"
    gui = gui or f.path == "gui.lua"
  end
  if type(entry.frontends) == "table" then
    return entry.frontends, core
  end
  local list = {}
  if ui or tui then list[#list + 1] = "tui" end
  if ui or gui then list[#list + 1] = "gui" end
  return list, core
end

--- Whether this is the desktop app (its libraries are GUIs, not TUIs).
function M.desktop()
  return bone.gui ~= nil and type(bone.gui.view) == "function"
end

--- Whether library `entry` draws the desktop app: a gui/ folder, or
--- "gui" in its `frontends`.
function M.has_gui(entry)
  for _, f in ipairs(type(entry.frontends) == "table" and entry.frontends or {}) do
    if f == "gui" then return true end
  end
  for _, f in ipairs(entry.files or {}) do
    if tostring(f.path):match("^gui/") then return true end
  end
  return false
end

--- A short label of where a package runs: "both", "tui", "gui", or "core".
function M.supports(entry)
  if entry.kind == "tui" then
    return "tui"
  end
  local list, core = M.frontends(entry)
  if #list == 2 then
    return "both"
  end
  return list[1] or (core and "core" or "")
end

--- A package's display name: its catalog title ("Git Diff"), else its name.
function M.label(entry)
  return type(entry.title) == "string" and entry.title ~= "" and entry.title or entry.name
end

--- Whether version `have` is at least `need` ("3.0.2"; a missing `need`
--- always is).
function M.at_least(have, need)
  local a, b = {}, {}
  for n in tostring(have or ""):gmatch("%d+") do
    a[#a + 1] = tonumber(n)
  end
  for n in tostring(need or ""):gmatch("%d+") do
    b[#b + 1] = tonumber(n)
  end
  for i = 1, math.max(#a, #b) do
    if (a[i] or 0) ~= (b[i] or 0) then
      return (a[i] or 0) > (b[i] or 0)
    end
  end
  return true
end

--- The catalog's packages, each with .state: "available", "installed",
--- "update" or "unavailable" (.blocked says why). cb(entries) or cb(nil, err).
function M.index(cb)
  fetch("catalog.json", function(text, err)
    if not text then
      return cb(nil, "cannot get the catalog from " .. M.source() .. ": " .. tostring(err))
    end
    local ok, entries = pcall(bone.json.decode, text)
    if not ok or type(entries) ~= "table" then
      return cb(nil, "the catalog's catalog.json is not valid")
    end
    local installed = { plugin = installed_names(), tui = installed_names("tui") }
    local kept = {}
    for _, e in ipairs(entries) do
      if not OMIT[e.name] then
        e.state = state_of(e, e.kind == "tui" and installed.tui or installed.plugin)
        e.blocked = e.state == "unavailable" and M.blocked(e) or nil
        kept[#kept + 1] = e
      end
    end
    entries = kept
    table.sort(entries, function(a, b)
      return M.label(a):lower() < M.label(b):lower()
    end)
    cb(entries)
  end)
end

-- POSIX tmpname creates a file; Windows only supplies a name.
local function temp_name()
  local ok, tmp, err = pcall(os.tmpname)
  if not ok or not tmp then
    return nil, tostring(err or tmp or "cannot create temporary name")
  end
  local removed, why, code = os.remove(tmp)
  if not removed and code ~= 2 then
    return nil, tostring(why)
  end
  return tmp:match("[^/\\]+$")
end

local function backup_dir()
  local tmp, err = temp_name()
  return tmp and ((bone.config_dir or (os.getenv("HOME") .. "/.bone")) .. "/plugins-backup/" .. tmp), err
end

-- Load, reload or unload a package's halves now: the core's, and this
-- frontend's (its ui.lua, or tui.lua / gui.lua).
local function switch(name, files, on, cb)
  local side = bone.api_info().side
  local has_core, has_tui, tui_error = false, false
  for _, f in ipairs(files or {}) do
    has_core = has_core or f.path == "core.lua"
    has_tui = has_tui or f.path == "ui.lua" or f.path == side .. ".lua"
  end
  if has_tui then
    local loaded = false
    for _, p in ipairs(bone.plugin.list()) do
      loaded = loaded or (p.name == name and p.loaded)
    end
    if on or loaded then
      local action = on and (loaded and bone.plugin.reload or bone.plugin.load) or bone.plugin.unload
      local ok, err = pcall(action, name)
      if not ok then
        return cb(false, tostring(err))
      end
      for _, p in ipairs(bone.plugin.list()) do
        if on and p.name == name and p.error then
          tui_error = p.error
        end
      end
    end
  end
  if not has_core then
    return cb(not tui_error, tui_error)
  end
  bone.request(on and "plugin/load" or "plugin/unload", { name = name }, function(_, err)
    cb(err == nil and not tui_error, err or tui_error)
  end)
end

--- Fetch every file, check each against the catalog, stage them, then put
--- the package in place (a version already there goes to plugins-backup/)
--- and load it. cb(true) or cb(false, err).
function M.install(entry, cb)
  local files = entry.files or {}
  local name = entry.name
  if not M.at_least(bone.version, entry.min_bone_version) then
    return cb(false, ("%s needs bone %s or newer (this is %s); update bone first")
      :format(tostring(name), entry.min_bone_version, bone.version))
  end
  if type(name) ~= "string" or not name:match("^[%w_%-]+$") then
    return cb(false, "bad package name")
  end
  local tmp, err = temp_name()
  if not tmp then
    return cb(false, err)
  end
  local tui = entry.kind == "tui"
  local stage = plugins_dir(entry.kind) .. "/." .. name .. "." .. tmp .. ".staging"
  local ok, err = bone.fs.mkdir(stage)
  if not ok then
    return cb(false, tostring(err))
  end
  local function fail(why)
    local cleaned, e = bone.fs.remove_tree(stage)
    cb(false, tostring(why) .. (cleaned and "" or ("; cannot clean staging: " .. tostring(e))))
  end
  local i = 0
  local function finish()
    local dest, backup = plugins_dir(entry.kind) .. "/" .. name
    if installed_names(entry.kind)[name] then
      local b, err = backup_dir()
      if not b then
        return fail(err)
      end
      backup = b .. "/" .. name
      bone.fs.mkdir(b)
      local moved, e = os.rename(dest, backup)
      if not moved then
        return fail("cannot move the old version aside: " .. tostring(e))
      end
    end
    local moved, e = os.rename(stage, dest)
    if not moved then
      if backup then
        local restored, why = os.rename(backup, dest)
        if not restored then
          e = tostring(e) .. "; cannot restore the old version: " .. tostring(why)
        end
      end
      return fail("cannot install " .. name .. ": " .. tostring(e))
    end
    if tui then
      return cb(true)
    end
    switch(name, files, true, function(loaded, why)
      -- Without the RPC and Lua wrapping ("rpc error -32602: runtime error: …").
      why = why and tostring(why):gsub("rpc error %-?%d+: ", ""):gsub("runtime error: ", "")
      cb(loaded, why and ("installed, but loading failed: " .. why) or nil)
    end)
  end
  local function next_file()
    i = i + 1
    local f = files[i]
    if not f then
      return finish()
    end
    if not safe_path(f.path) then
      return fail("bad file path in the catalog: " .. tostring(f.path))
    end
    fetch((tui and "tuis/" or "plugins/") .. name .. "/" .. f.path, function(text, err)
      if not text then
        return fail(tostring(err))
      end
      if bone.sha256(text) ~= f.sha256 then
        return fail(name .. "/" .. f.path .. " does not match the catalog (hash)")
      end
      local ok, werr = bone.fs.write(stage .. "/" .. f.path, text)
      if not ok then
        return fail(tostring(werr))
      end
      next_file()
    end)
  end
  next_file()
end

--- Unload a package and move it to plugins-backup/ (a TUI: delete it with
--- bone.library.delete, which keeps a copy). cb(true) or cb(false, err).
function M.remove(name, cb, kind)
  if kind == "tui" then
    local ok, err = pcall(bone.library.delete, name)
    return cb(ok, not ok and tostring(err) or nil)
  end
  local dest = plugins_dir() .. "/" .. name
  if not installed_names()[name] then
    return cb(false, name .. " is not installed")
  end
  local files = {}
  for _, e in ipairs(bone.fs.list(dest) or {}) do
    files[#files + 1] = { path = e.name }
  end
  switch(name, files, false, function(unloaded, err)
    if not unloaded then
      return cb(false, err)
    end
    local b, err = backup_dir()
    if not b then
      return cb(false, err)
    end
    bone.fs.mkdir(b)
    local ok, err = os.rename(dest, b .. "/" .. name)
    if not ok then return cb(false, tostring(err)) end
    cb(true)
  end)
end

-- ---- the /catalog page -------------------------------------------------------

local function pad(s, w)
  s = tostring(s or "")
  local n = bone.text.width(s)
  if n >= w then
    return bone.text.truncate(s, w)
  end
  return s .. string.rep(" ", w - n)
end

local ORDER = { update = 1, installed = 2, available = 3, unavailable = 4 }
M.HEAD = { update = "Updates", installed = "Installed", available = "Available", unavailable = "Not available here" }

local PAST = { install = "installed", update = "updated", reinstall = "reinstalled" }
local SCAN_TIMEOUT = 20000

-- Why the catalog could not be read, without the source's long address
-- (the page's title already says it).
local function reason(err)
  local prefix = "cannot get the catalog from " .. M.source() .. ": "
  err = tostring(err)
  if err:sub(1, #prefix) == prefix then
    err = err:sub(#prefix + 1)
  end
  local root = M.source():gsub("/$", "") .. "/"
  if err:sub(1, #root) == root then
    err = err:sub(#root + 1)
  end
  return (err:gsub(" for url %b()", ""):gsub("%s+", " "))
end

--- The catalog's state and what its keys do, drawn by whoever opens it:
--- `hooks.changed()` asks for a redraw, `hooks.close()` closes the window.
--- Returns { st, rows(), selected_rows(list), note(), hint(), on_key }.
function M.page(hooks)
  local st = {
    entries = nil,
    err = nil,
    sel = 1,
    selected = {},
    page = "plugin", -- "plugin" or "tui"; tab switches
    note = nil,
    ask = nil,
    busy = false,
    progress = nil,
    loading = false,
    scanning = nil,
    gen = 0, -- only the newest load may answer
  }
  local redraw = hooks.changed

  local function rows()
    local list = {}
    for _, e in ipairs(st.entries or {}) do
      -- The libraries page lists what this app can use: GUIs in the
      -- desktop app, TUIs in the terminal.
      if (e.kind == "tui") == (st.page == "tui")
          and not (e.kind == "tui" and M.desktop() and not M.has_gui(e)) then
        list[#list + 1] = e
      end
    end
    table.sort(list, function(a, b)
      if ORDER[a.state] ~= ORDER[b.state] then
        return ORDER[a.state] < ORDER[b.state]
      end
      return M.label(a):lower() < M.label(b):lower()
    end)
    return list
  end

  local function selected_rows(list)
    local out = {}
    for _, e in ipairs(list) do
      if st.selected[e.name] then
        out[#out + 1] = e
      end
    end
    return out
  end

  local function actionable(e)
    return e.state == "available" or e.state == "update"
  end

  -- The list re-sorts as states change: the selection stays on its package.
  local function follow(name)
    for i, e in ipairs(rows()) do
      if e.name == name then
        st.sel = i
        return
      end
    end
  end

  local function scan_result()
    local n = 0
    for _, e in ipairs(rows()) do
      n = n + (e.state == "update" and 1 or 0)
    end
    return n == 0 and "scan done: no updates" or ("scan done: %d update%s"):format(n, n == 1 and "" or "s")
  end

  -- (Re)read the catalog. A list already shown stays up until the new one is
  -- in, and a source that never answers is given up on.
  local function load(scan)
    st.gen = st.gen + 1
    local gen = st.gen
    st.err = nil
    st.loading, st.scanning = true, scan or nil
    local function finish(entries, err)
      if gen ~= st.gen or not st.loading then
        return
      end
      st.loading, st.scanning = false, nil
      if entries then
        local current = rows()[st.sel]
        st.entries = entries
        local present = {}
        for _, e in ipairs(entries) do
          present[e.name] = true
        end
        for name in pairs(st.selected) do
          if not present[name] then
            st.selected[name] = nil
          end
        end
        if current then
          follow(current.name)
        end
        if scan and not st.busy then
          st.note = { scan_result() }
        end
      elseif st.entries then
        -- Keep what happened ("X updated") in front of the failure.
        local said = st.note
        st.note = { (said and (said[1] .. " · ") or "") .. "scan failed: " .. reason(err) .. " · r retry",
          said and said[2], "ErrorMsg" }
      else
        st.err = tostring(err)
      end
      redraw()
    end
    bone.defer(SCAN_TIMEOUT, function()
      finish(nil, ("no answer after %d s"):format(SCAN_TIMEOUT / 1000))
    end)
    local ok, err = pcall(M.index, finish)
    if not ok then
      finish(nil, err)
    end
    redraw()
  end

  --- What happened, or what is asked: the line under the list.
  local function note()
    return st.ask and st.ask.text
      or (st.note and ((st.note[2] and "error: " or "") .. st.note[1]))
      or (st.progress and ("installing %d/%d…"):format(st.progress.done, st.progress.total))
      or (st.busy and "working…")
      or (st.scanning and "scanning for updates…")
      or ""
  end

  -- Every page of the catalog answers tab and esc, working or not.
  local NAV = " · tab page · esc close"

  --- The keys that do something now.
  local function hint()
    local e = rows()[st.sel]
    if st.ask then
      return "y yes · n no"
    elseif st.busy then
      return "working…" .. NAV
    elseif e and e.state == "unavailable" then
      return e.blocked .. " · ↑↓ move" .. NAV
    elseif e and #selected_rows(rows()) > 0 then
      return "space toggle · enter install selected · a all · n clear · u scan · x remove" .. NAV
    elseif e and e.state == "available" then
      return "↑↓ move · space select · enter install · a all · u scan" .. NAV
    elseif e then
      return "↑↓ move · space select · enter " .. (e.state == "update" and "update" or "reinstall")
        .. " · a all · u scan · x remove" .. NAV
    end
    return "r refresh" .. NAV
  end

  -- Show an action's result at once; the rescan that follows confirms it.
  local function mark(entry, state)
    local current = rows()[st.sel]
    for _, e in ipairs(st.entries or {}) do
      if e.name == entry.name and e.kind == entry.kind then
        e.state = state
        e.blocked = state == "unavailable" and M.blocked(e) or nil
      end
    end
    if current then
      follow(current.name)
    end
  end

  local function done(entry, what, state)
    return function(ok, err)
      st.busy = false
      st.progress = nil
      if ok then
        mark(entry, state)
        st.note = { what .. (err and (" (" .. err .. ")") or "") }
      else
        st.note = { tostring(err), true }
      end
      follow(entry.name)
      load()
    end
  end

  -- "installed 1, updated 2 packages", from the states they had before.
  local function summary(counts)
    local parts, n = {}, 0
    for _, s in ipairs({ { "available", "installed" }, { "update", "updated" }, { "installed", "reinstalled" } }) do
      local c = counts[s[1]]
      if c then
        parts[#parts + 1] = s[2] .. " " .. c
        n = n + c
      end
    end
    return n > 0 and (table.concat(parts, ", ") .. " package" .. (n == 1 and "" or "s")) or nil
  end

  local function install_selected(entries)
    st.busy = true
    st.progress = { done = 0, total = #entries, failures = {} }
    local remaining = #entries
    local counts = {}
    local function finished()
      local p = st.progress
      st.busy, st.progress = false, nil
      st.selected = {}
      local did = summary(counts)
      if #p.failures == 0 then
        st.note = { did }
      else
        st.note = { (did and (did .. "; ") or "") .. "failed: " .. table.concat(p.failures, ", "), true }
      end
      load()
    end
    for _, e in ipairs(entries) do
      local before = e.state
      redraw()
      M.install(e, function(ok, err)
        if ok then
          counts[before] = (counts[before] or 0) + 1
          mark(e, "installed")
        else
          st.progress.failures[#st.progress.failures + 1] = M.label(e) .. " (" .. tostring(err or "unknown error") .. ")"
        end
        st.progress.done = st.progress.done + 1
        remaining = remaining - 1
        if remaining == 0 then
          finished()
        else
          redraw()
        end
      end)
    end
  end

  local function on_key(k)
    local list = rows()
    local e = list[st.sel]
    if st.ask then
      if k == "y" then
        local action = st.ask.action
        st.ask, st.busy = nil, true
        action()
      elseif k == "n" or k == "esc" then
        st.ask = nil
      end
      return true
    end
    st.note = nil
    if k == "esc" or k == "q" or k == "ctrl+c" then
      hooks.close()
    elseif k == "up" or k == "k" or k == "wheelup" then
      st.sel = math.max(1, st.sel - 1)
    elseif k == "down" or k == "j" or k == "wheeldown" then
      st.sel = math.min(math.max(#list, 1), st.sel + 1)
    elseif k == "tab" or k == "shift+tab" or k == "backtab" then
      -- Two pages, so back and forward are the same step; works while busy.
      st.page, st.sel, st.selected = st.page == "tui" and "plugin" or "tui", 1, {}
    elseif (k == "r" or k == "u") and not st.busy and not st.loading then
      load(k == "u")
    elseif (k == "space" or k == "enter") and e and e.state == "unavailable" then
      st.note = { M.label(e) .. " " .. e.blocked, true }
    elseif k == "space" and e and not st.busy then
      st.selected[e.name] = not st.selected[e.name] or nil
    elseif k == "a" and not st.busy then
      for _, item in ipairs(list) do
        if actionable(item) then
          st.selected[item.name] = true
        end
      end
      st.note = { "selected available and updated packages" }
    elseif k == "n" and not st.busy then
      st.selected = {}
      st.note = { "selection cleared" }
    elseif k == "enter" and e and not st.busy then
      local chosen = selected_rows(list)
      if #chosen > 0 then
        st.ask = {
          text = ("install %d selected package%s? Its Lua runs with your permissions."):format(#chosen, #chosen == 1 and "" or "s"),
          action = function()
            install_selected(chosen)
          end,
        }
        return true
      end
      local verb = e.state == "available" and "install" or (e.state == "update" and "update" or "reinstall")
      st.ask = {
        text = verb .. " " .. M.label(e) .. "? Its Lua runs with your permissions.",
        action = function()
          M.install(e, done(e, M.label(e) .. " " .. PAST[verb] .. (e.kind == "tui" and ("; /" .. (M.desktop() and "gui" or "tui") .. " use " .. e.name .. " to switch") or ""), "installed"))
        end,
      }
    elseif k == "x" and e and e.state ~= "available" and e.state ~= "unavailable" and not st.busy then
      st.ask = {
        text = "remove " .. M.label(e) .. "? It is moved to ~/.bone/"
          .. (e.kind == "tui" and "libraries/.deleted-…" or "plugins-backup/") .. ".",
        action = function()
          M.remove(e.name, done(e, M.label(e) .. " removed", M.blocked(e) and "unavailable" or "available"), e.kind)
        end,
      }
    end
    return true
  end

  load()
  return { st = st, rows = rows, selected_rows = selected_rows, note = note, hint = hint, on_key = on_key }
end

-- What to drop first when the hint bar is too narrow; the last hint (the
-- exit key) always stays.
local DROP = { "^↑↓", "^a all", "^u scan", "^n clear", "^x remove", "^space", "^tab", "^enter" }

local function fit_hint(text, width)
  local parts = {}
  for part in (text .. " · "):gmatch("(.-) · ") do
    parts[#parts + 1] = part
  end
  local function joined()
    return table.concat(parts, " · ")
  end
  for _, pattern in ipairs(DROP) do
    if bone.text.width(joined()) <= width then
      break
    end
    for i = #parts - 1, 1, -1 do
      if parts[i]:find(pattern) then
        table.remove(parts, i)
      end
    end
  end
  if bone.text.width(joined()) <= width or #parts < 2 then
    return bone.text.truncate(joined(), width)
  end
  local exit = table.remove(parts)
  return bone.text.truncate(joined(), math.max(width - bone.text.width(exit) - 3, 1)) .. " · " .. exit
end

-- A message cut to fit that keeps its "r retry".
local function fit_note(text, width)
  local tail = " · r retry"
  if bone.text.width(text) > width and text:sub(-#tail) == tail then
    return bone.text.truncate(text:sub(1, -#tail - 1), math.max(width - bone.text.width(tail), 1)) .. tail
  end
  return bone.text.truncate(text, width)
end

-- The first and last body line to show in `cap` lines, keeping line `at`
-- in view; a line is given up at each end that has more beyond it.
local function window(n, cap, at, top, head_above)
  if n <= cap then
    return 1, n
  end
  local function last_of(first)
    local slots = cap - (first > 1 and 1 or 0)
    return first + slots - 1 >= n and n or first + slots - 2
  end
  if at <= top then
    top = head_above and at - 1 or at
  end
  while last_of(top) < at do
    top = top + 1
  end
  while top > 1 and last_of(top - 1) == n do
    top = top - 1
  end
  if top == 2 then
    top = last_of(1) >= at and 1 or 3
  end
  return top, last_of(top)
end

-- Where the page names sit, for drawing and for clicks.
local PILL_ROW, PILLS = 4, { plugin = { 4, 12 }, tui = { 14, 19 } }

local function render(page, ctx)
  local st, rows, selected_rows = page.st, page.rows, page.selected_rows
  local w = math.max(ctx.width, 30)
  local out = { { { fill = "─", hl = "WinSeparator" } } }
  local list = rows()
  local selected = selected_rows(list)
  local updates = 0
  for _, item in ipairs(list) do
    if item.state == "update" then
      updates = updates + 1
    end
  end
  out[#out + 1] = {
    { " Catalog  ", "Accent" },
    { bone.text.truncate(M.source(), w - 11), "Dim" },
  }
  out[#out + 1] = {
    { (" Updates: %d"):format(updates), "Accent" },
    { (" · Selected: %d"):format(#selected), "Dim" },
  }
  out[#out + 1] = {
    { "   " },
    { " Plugins ", st.page == "plugin" and "Selection" or "Dim" },
    { " " },
    { " TUIs ", st.page == "tui" and "Selection" or "Dim" },
  }
  out[#out + 1] = ""
  st.sel = math.max(1, math.min(st.sel, math.max(#list, 1)))
  if st.err then
    out[#out + 1] = { { fit_note("   scan failed: " .. reason(st.err) .. " · r retry", w), "ErrorMsg" } }
  elseif not st.entries then
    out[#out + 1] = { { "   loading…", "Dim" } }
  elseif #list == 0 then
    out[#out + 1] = { { st.page == "tui" and "   no TUIs in the catalog" or "   the catalog is empty", "Dim" } }
  end
  local name_w = 0
  for _, e in ipairs(list) do
    name_w = math.max(name_w, bone.text.width(M.label(e)))
  end
  name_w = name_w + 3
  -- Headings and rows as one list of lines, scrolled together.
  local body, counts, at = {}, {}, 1
  for i, e in ipairs(list) do
    if not counts[e.state] then
      counts[e.state] = 0
      body[#body + 1] = { head = e.state }
    end
    counts[e.state] = counts[e.state] + 1
    body[#body + 1] = { row = i }
    if i == st.sel then
      at = #body
    end
  end
  -- Eight lines of the window are not the list.
  local cap = math.max(math.min((ctx.height or 24) - 8, 20), 3)
  local first, last = window(#body, cap, at, st.top or 1, at > 1 and body[at - 1].head)
  st.top = first
  local function more(from, to, arrow)
    local n, sections = 0, {}
    for i = from, to do
      local line = body[i]
      if line.row then
        n = n + 1
      elseif arrow == "↓" then
        sections[#sections + 1] = (" · %s (%d)"):format(M.HEAD[line.head], counts[line.head])
      end
    end
    if arrow == "↑" and body[first].row then
      sections[1] = " · " .. M.HEAD[list[body[first].row].state]
    end
    return { { bone.text.truncate(("   %s %d more%s"):format(arrow, n, table.concat(sections)), w), "Dim" } }
  end
  if first > 1 then
    out[#out + 1] = more(1, first - 1, "↑")
  end
  for line = first, last do
    local i = body[line].row
    if not i then
      local state = body[line].head
      out[#out + 1] = { { ("   %s (%d)"):format(M.HEAD[state], counts[state]), "MdHeading" } }
      goto continue
    end
    local e = list[i]
    local cursor = i == st.sel and "›" or " "
    local check = st.selected[e.name] and "x" or " "
    local row_hl = i == st.sel and "Selection" or "Normal"
    local muted_hl = i == st.sel and "Selection" or "Dim"
    local prefix = { { cursor, i == st.sel and "Accent" or "Dim" }, { "[", "Dim" } }
    prefix[#prefix + 1] = { check, st.selected[e.name] and "Accent" or "Dim" }
    prefix[#prefix + 1] = { "] ", "Dim" }
    prefix[#prefix + 1] = { pad(M.label(e), name_w), row_hl }
    prefix[#prefix + 1] = { pad(e.version or "", 8), muted_hl }
    prefix[#prefix + 1] = { pad(M.supports(e), 6), muted_hl }
    prefix[#prefix + 1] = { bone.text.truncate(e.blocked or e.description or "", math.max(w - name_w - 19, 1)), muted_hl }
    out[#out + 1] = prefix
    ::continue::
  end
  if last < #body then
    out[#out + 1] = more(last + 1, #body, "↓")
  end
  out[#out + 1] = ""
  local note_hl = st.ask and "Accent" or (st.note and st.note[3]) or "Dim"
  out[#out + 1] = { { fit_note("   " .. page.note(), w), note_hl } }
  local hint = page.hint()
  if st.ask then
    hint = "y yes · n/esc no"
  elseif not st.entries and st.loading then
    hint = "loading… · tab page · esc close"
  elseif st.err then
    hint = "r retry · tab page · esc close"
  end
  out[#out + 1] = { { "   " .. fit_hint(hint, w - 3), "Dim" } }
  return out
end

--- /catalog: the page in a window. A library draws it differently by
--- setting `bone.ui.windows.catalog(page)`, which returns the window's spec.
function M.open(keep)
  local id, mouse
  local page = M.page({
    changed = function() if id then bone.ui.update(id, {}) end end,
    close = function()
      if mouse then bone.off(mouse) end
      bone.ui.close(id)
      if keep then keep() end
    end,
  })
  local view = bone.ui.windows.catalog
  local spec = view and view(page) or { lines = function(ctx) return render(page, ctx) end, anchor = "prompt" }
  spec.on_key = page.on_key
  id = bone.ui.popup(spec)
  if not view then
    -- A press on the other page's name is the tab key.
    mouse = bone.on("mouse", function(ev)
      if ev.popup ~= id or ev.action ~= "down" or ev.button ~= "left" or ev.popup_row ~= PILL_ROW then
        return
      end
      for name, cols in pairs(PILLS) do
        if ev.popup_col >= cols[1] and ev.popup_col <= cols[2] then
          if name ~= page.st.page and not page.st.ask then
            page.on_key("tab")
            bone.ui.update(id, {})
          end
          return true
        end
      end
    end)
  end
  return id
end

return M
