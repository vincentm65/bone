local keylabel = require("bone.keylabel")

local function catalog()
  return require("bone.catalog")
end

local M = {}

local PACKAGE = "bone-agent"

local function npm_latest(cb)
  local url = "https://registry.npmjs.org/" .. PACKAGE .. "/latest"
  bone.http({ url = url, timeout = 10000 }, function(res)
    local ok, v = pcall(bone.json.decode, res and res.status == 200 and res.body or "")
    local latest = ok and type(v) == "table" and type(v.version) == "string"
      and v.version:match("^%d+%.%d+%.%d+[%w%.%-+]*$") or nil
    cb(latest and not catalog().at_least(bone.version, latest) and latest or nil)
  end)
end

local function behind(cb)
  local commit = (bone.build.commit or ""):gsub("%-dirty$", "")
  if not commit:match("^%x+$") or bone.build.source == "" then
    return cb(nil)
  end
  local cmd = "git fetch --quiet origin; git rev-list --count " .. commit .. "..origin/main"
  bone.system(cmd, { cwd = bone.build.source, timeout = 30000 }, function(r)
    cb(r and r.code == 0 and tonumber(r.stdout) or nil)
  end)
end

local function apply(latest, plugins)
  local failed
  local function plugin(i)
    local e = plugins[i]
    if not e then
      local said = latest and ("bone " .. latest .. " is installed; restart bone to use it") or not failed and "plugins updated"
      if not said then return end
      if keylabel.is_gui() and not bone.gui.window_info().focused then bone.gui.notify("bone", said) end
      return bone.notify(said)
    end
    catalog().install(e, function(ok, err)
      if not ok or err then
        failed = true
        bone.notify(catalog().label(e) .. ": " .. tostring(err), "error")
      end
      plugin(i + 1)
    end)
  end
  if not latest then
    return plugin(1)
  end
  bone.notify("updating bone to " .. latest .. "...")
  local npm = package.config:sub(1, 1) == "\\" and "npm.cmd" or "npm"
  bone.system(npm .. " install -g " .. PACKAGE .. "@" .. latest, { timeout = 300000 }, function(r)
    if not (r and r.code == 0) then
      local why = r and (r.stderr ~= "" and r.stderr or r.stdout) or "npm did not run"
      return bone.notify("bone update failed (try `bone update`): " .. why, "error")
    end
    plugin(1)
  end)
end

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
        found.note = ("bone: %d new commit%s; git pull; %s in %s"):format(n, n == 1 and "" or "s",
          package.config:sub(1, 1) == "\\" and "cargo build --release" or "scripts/install.sh", dir)
      end
      cb(found)
    end)
  end)
end

local offer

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

local function keep(found)
  if found.latest or #found.plugins > 0 then
    offer = { latest = found.latest, plugins = found.plugins,
      what = describe(found.latest, found.plugins) }
  else
    offer = nil
  end
  return offer
end

function M.open()
  if offer then return pick(offer) end
  bone.notify("checking for updates…")
  find(function(found)
    local o = keep(found)
    if o then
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
