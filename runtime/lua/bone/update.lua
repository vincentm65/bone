-- On start, in the background: is a newer bone out, or a catalog plugin
-- update? An npm install (BONE_INSTALL_KIND=npm) can update in place; a
-- build from a git checkout is told how far behind origin/main it is.
-- Plugins that need a newer bone wait until bone is updated.
-- The desktop app asks at once; the terminal only says so (a popup would
-- take what is being typed), and /update opens the choices.
-- `update.check = false` in settings turns the check on start off.

local keylabel = require("bone.keylabel")

-- Loaded when needed: the terminal loads this module with its layout, only
-- for /update.
local function catalog()
  return require("bone.catalog")
end

local M = {}

local PACKAGE = "bone-agent"

-- cb(the newer version on npm, or nil)
local function npm_latest(cb)
  local url = "https://registry.npmjs.org/" .. PACKAGE .. "/latest"
  bone.http({ url = url, timeout = 10000 }, function(res)
    local ok, v = pcall(bone.json.decode, res and res.status == 200 and res.body or "")
    -- It goes into a shell command: nothing but a version.
    local latest = ok and type(v) == "table" and type(v.version) == "string"
      and v.version:match("^%d+%.%d+%.%d+[%w%.%-+]*$") or nil
    cb(latest and not catalog().at_least(bone.version, latest) and latest or nil)
  end)
end

-- cb(how many commits this build is behind origin/main, or nil)
local function behind(cb)
  local commit = (bone.build.commit or ""):gsub("%-dirty$", "")
  if not commit:match("^%x+$") or bone.build.source == "" then
    return cb(nil)
  end
  local cmd = "git fetch --quiet origin && git rev-list --count " .. commit .. "..origin/main"
  bone.system(cmd, { cwd = bone.build.source, timeout = 30000 }, function(r)
    cb(r and r.code == 0 and tonumber(r.stdout) or nil)
  end)
end

-- Install the updates: bone first, then plugins; then ask for a restart.
local function apply(latest, plugins)
  local function plugin(i)
    local e = plugins[i]
    if not e then
      return bone.notify(latest and ("bone " .. latest .. " is installed; restart bone to use it")
        or "plugins updated")
    end
    catalog().install(e, function(ok, err)
      if not ok or err then
        bone.notify(catalog().label(e) .. ": " .. tostring(err), "error")
      end
      plugin(i + 1)
    end)
  end
  if not latest then
    return plugin(1)
  end
  if package.config:sub(1, 1) == "\\" then
    bone.notify("Windows keeps the running bone locked: quit, then run `bone update`")
    return plugin(1)
  end
  bone.notify("updating bone to " .. latest .. "...")
  bone.system("npm install -g " .. PACKAGE .. "@" .. latest, { timeout = 300000 }, function(r)
    if not (r and r.code == 0) then
      local why = r and (r.stderr ~= "" and r.stderr or r.stdout) or "npm did not run"
      return bone.notify("bone update failed (try `bone update`): " .. why, "error")
    end
    plugin(1)
  end)
end

-- What is on offer, in full. "Skip this version" remembers this string.
local function describe(latest, plugins)
  local names = {}
  for _, e in ipairs(plugins) do
    names[#names + 1] = catalog().label(e) .. " " .. tostring(e.version)
  end
  local what = latest and ("bone " .. bone.version .. " → " .. latest) or ""
  if #names > 0 then
    what = what .. (latest and "; " or "") .. "plugins: " .. table.concat(names, ", ")
  end
  return what
end

local function choose(choice, latest, plugins, what)
  if choice == "Update now" then
    apply(latest, plugins)
  elseif choice == "Skip this version" then
    bone.settings.set("update.skip", what)
  end
end

local CHOICES = { "Update now", "Not now", "Skip this version" }

-- The desktop app's question.
local function ask(latest, plugins)
  local what = describe(latest, plugins)
  if bone.settings.get("update.skip") == what then
    return
  end
  bone.ui.select(CHOICES, {
    prompt = "Update available: " .. what,
    footer = "enter pick · esc not now",
    height = 8,
    on_choice = function(choice)
      choose(choice, latest, plugins, what)
    end,
  })
end

-- cb({ latest, plugins, note (a git build behind), err (no catalog) })
local function find(cb)
  catalog().index(function(entries, err)
    local plugins = {}
    for _, e in ipairs(entries or {}) do
      if e.state == "update" and e.kind ~= "tui" and catalog().at_least(bone.version, e.min_bone_version) then
        plugins[#plugins + 1] = e
      end
    end
    local found = { plugins = plugins, err = not entries and tostring(err or "no answer") or nil }
    if os.getenv("BONE_INSTALL_KIND") == "npm" then
      return npm_latest(function(latest)
        found.latest = latest
        cb(found)
      end)
    end
    behind(function(n)
      if n and n > 0 then
        local home = os.getenv("HOME") or ""
        local dir = bone.build.source
        if home ~= "" and (dir == home or dir:sub(1, #home + 1) == home .. "/") then
          dir = "~" .. dir:sub(#home + 1)
        end
        found.note = ("bone: %d new commit%s; git pull && scripts/install.sh in %s")
          :format(n, n == 1 and "" or "s", dir)
      end
      cb(found)
    end)
  end)
end

-- ---- the terminal -----------------------------------------------------------

-- What the last check found to install, for /update.
local offer

-- The offer in a few words: the notice is one line, and a long list of
-- plugins would push "/update" off its end.
local function brief(latest, plugins, what)
  if bone.text.width(what) <= 48 then return what end
  local parts = {}
  if latest then parts[1] = "bone " .. latest end
  if #plugins > 0 then
    parts[#parts + 1] = #plugins .. (#plugins == 1 and " plugin" or " plugins")
  end
  return table.concat(parts, ", ")
end

local function notice(o)
  return "Update available: " .. brief(o.latest, o.plugins, o.what) .. " · /update"
end

-- A plain choice list: no filter and no text cursor, unlike bone.ui.select.
local function pick(o)
  local sel, id = 1, nil
  local function lines(ctx)
    local w = math.max(math.min(72, ctx.width - 4), 20)
    local inner = w - 4
    local body = bone.text.wrap({ { "Update available: " .. o.what, "Accent" } }, inner)
    body[#body + 1] = {}
    for i, item in ipairs(CHOICES) do
      body[#body + 1] = { { item .. string.rep(" ", inner - bone.text.width(item)),
        i == sel and "Selection" or "Normal" } }
    end
    body[#body + 1] = {}
    body[#body + 1] = { { bone.text.truncate("↑↓ move · enter pick · esc close", inner), "Dim" } }
    return bone.ui.box(body, { width = w })
  end
  local function on_key(k)
    if k == "up" or k == "ctrl+p" or k == "wheelup" then
      sel = math.max(1, sel - 1)
    elseif k == "down" or k == "ctrl+n" or k == "wheeldown" then
      sel = math.min(#CHOICES, sel + 1)
    elseif k == "esc" or k == "ctrl+c" then
      bone.ui.close(id)
    elseif k == "enter" then
      bone.ui.close(id)
      local choice = CHOICES[sel]
      if choice == "Update now" then
        offer = nil
        bone.notify("updating…")
      elseif choice == "Skip this version" then
        bone.notify("Skipped: no more notices for it · /update to install it anyway")
      end
      choose(choice, o.latest, o.plugins, o.what)
    else
      return false
    end
    return true
  end
  id = bone.ui.popup({ lines = lines, on_key = on_key })
end

-- Keep what `found` offers for /update; returns it, or nil with nothing.
local function keep(found)
  if found.latest or #found.plugins > 0 then
    offer = { latest = found.latest, plugins = found.plugins,
      what = describe(found.latest, found.plugins) }
  else
    offer = nil
  end
  return offer
end

--- /update: the choices for what the check found, checking first if it has
--- found nothing (yet, or since a Lua reload). A skipped version is offered
--- too: this was asked for.
function M.open()
  if offer then return pick(offer) end
  bone.notify("checking for updates…")
  find(function(found)
    local o = keep(found)
    if o then
      -- The answer took a while: don't take the keys from someone typing.
      if bone.prompt.empty() then
        bone.notify("")
        pick(o)
      else
        bone.notify(notice(o))
      end
    elseif found.err then
      bone.notify("Could not check for updates: " .. found.err .. " · /update to try again", "error")
    else
      bone.notify(found.note or "No updates: bone and its plugins are up to date")
    end
  end)
end

-- ---- on start ----------------------------------------------------------------

function M.check()
  if bone.settings.get("update.check") == false then
    return
  end
  find(function(found)
    if keylabel.is_gui() then
      if found.note then
        bone.notify(found.note)
      end
      if found.latest or #found.plugins > 0 then
        ask(found.latest, found.plugins)
      end
      return
    end
    -- One message: a second notify would replace the first.
    local said = { found.note }
    local o = keep(found)
    if o and bone.settings.get("update.skip") ~= o.what then
      said[#said + 1] = notice(o)
    end
    if #said > 0 then
      bone.notify(table.concat(said, "\n"))
    end
  end)
end

if not keylabel.is_gui() then
  bone.cmd.create("update", function()
    M.open()
  end, { desc = "install bone and plugin updates" })
end

return M
