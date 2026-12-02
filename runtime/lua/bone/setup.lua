-- /setup: add a model provider (and, optionally, catalog packages). It
-- opens by itself when bone starts with no provider at all, unless that
-- was dismissed before (setup.skipped). It writes settings.json (the
-- provider, chosen for use) and secrets.json (a key typed here), never
-- core.lua.

local M = {}
local errors = require("bone.errors")

--- Whether bone has no model provider at all: true once the first-run
--- check finds none, false once one is set up. The new chat's hint says to
--- run /setup while it is true.
M.none = nil

--- The provider setup saved but whose test request failed, until another
--- is chosen: the new chat's hint says so.
M.failing = nil

-- `group` heads the presets that share it, in this order.
M.PRESETS = {
  {
    title = "A server on this machine (llama.cpp, vLLM, tabbyAPI, Ollama, LM Studio)",
    name = "local",
    base_url = "http://localhost:8080/v1",
    model = "",
    group = "on this machine",
  },
  { title = "OpenAI", name = "openai", base_url = "https://api.openai.com/v1", model = "", key_env = "OPENAI_API_KEY",
    group = "hosted" },
  {
    title = "Anthropic",
    name = "anthropic",
    base_url = "https://api.anthropic.com/v1",
    model = "",
    key_env = "ANTHROPIC_API_KEY",
    group = "hosted",
  },
  { title = "DeepSeek", name = "deepseek", base_url = "https://api.deepseek.com/v1", model = "", key_env = "DEEPSEEK_API_KEY",
    group = "hosted" },
  { title = "OpenRouter", name = "openrouter", base_url = "https://openrouter.ai/api/v1", model = "",
    key_env = "OPENROUTER_API_KEY", group = "hosted" },
  -- A plan you already pay for: a catalog plugin talks to it through the
  -- vendor's CLI login. `plugin` is the package, `name` the provider it adds.
  { title = "Codex (your ChatGPT plan, through the Codex CLI's login)", name = "codex", plugin = "codex",
    login = "codex login", group = "a plan you already pay for" },
  { title = "Claude Code (your Claude plan, through the Claude Code CLI's login)", name = "claude_code",
    plugin = "claude-code", login = "claude auth login", group = "a plan you already pay for" },
  { title = "Grok (your SuperGrok or X plan, through the Grok Build CLI's login)", name = "grok", plugin = "grok",
    login = "grok login", group = "a plan you already pay for" },
  { title = "Another OpenAI-compatible service", name = "", base_url = "", model = "", group = "other" },
}

--- A preset's name, and what goes beside it: the parenthesis of its title,
--- or the host of its address.
function M.preset_parts(p)
  local name, aside = p.title:match("^(.-)%s*%((.*)%)$")
  if name then return name, aside end
  return p.title, p.base_url ~= "" and p.base_url:match("^%w+://([^/]+)") or "you enter the address yourself"
end

--- A provider row's name and what goes beside it: a preset's, or for one
--- set up before, "Edit NAME" and its model and host.
function M.row_parts(r)
  if r.preset then
    return M.preset_parts(M.PRESETS[r.preset])
  end
  return "Edit " .. r.label, r.aside or ""
end

-- What was saved, said as settings say it; the desktop keeps its own words.
local function said(tui_text, gui_text)
  if require("bone.keylabel").is_gui() then return gui_text end
  return tui_text
end

-- Whether `url` is a server on this machine.
local function is_local(url)
  url = url or ""
  return url:find("://localhost") or url:find("://127%.") or url:find("://%[::1%]") or url:find("://0%.0%.0%.0")
end

-- The providers set up before in settings (by /setup or /config), with an
-- address: { name, base_url, model, key_env, api }, by name.
local function saved_providers()
  local all = bone.settings.get("providers")
  local out = {}
  if type(all) == "table" then
    for name, spec in pairs(all) do
      if type(spec) == "table" and type(spec.base_url) == "string" and spec.base_url ~= "" then
        out[#out + 1] = { name = name, base_url = spec.base_url, model = spec.model or "",
          key_env = spec.api_key_env or "", api = spec.api }
      end
    end
  end
  table.sort(out, function(a, b) return a.name < b.name end)
  return out
end

local function saved_named(name)
  for _, s in ipairs(saved_providers()) do
    if s.name == name then
      return s
    end
  end
end

local function pad(s, w)
  s = tostring(s or "")
  local n = bone.text.width(s)
  if n >= w then
    return bone.text.truncate(s, w)
  end
  return s .. string.rep(" ", w - n)
end

--- With no model provider at all, open by itself on `ready`, unless it was
--- dismissed before. An empty provider list can still mean one from
--- BONE_BASE_URL, so the core's health check decides.
function M.first_run()
  -- Loaded now so that it gets what a Lua reload hands over (its last tab).
  require("bone.settings_page")
  bone.on("ready", function()
    -- A plugin whose core.lua failed was left out of the core: say which.
    bone.request("plugin/list", {}, function(list)
      for _, p in ipairs(list or {}) do
        if p.error then
          bone.notify(("plugin %s was not loaded: %s"):format(p.name, M.plain_error(p.error)), "error")
        end
      end
    end)
    local skipped = bone.settings.get("setup.skipped")
    bone.model.list(function(list)
      -- A provider since setup was dismissed: the new chat no longer says there is none.
      if list and #list > 0 and skipped then bone.settings.reset("setup.skipped") end
      if not list or #list > 0 then
        M.none = false
        return
      end
      bone.request("health/check", {}, function(items)
        for _, it in ipairs(items or {}) do
          if it.name == "provider" and it.status == "error" then
            M.none = true
            if not skipped then
              M.open({ first_run = true })
            end
            return
          end
        end
      end)
    end)
  end)
  -- A provider chosen elsewhere (/config): the new chat stops saying there is none.
  bone.on("settings/changed", function(ev)
    local path = tostring(ev and ev.path or "")
    if M.none and path:match("^provider") then
      M.none = false
    end
    if path == "provider" then
      M.failing = nil
    end
  end)
end

--- The window's state and what its keys do, drawn by whoever opens it.
--- An error as a person reads it: without the RPC and Lua wrapping
--- ("rpc error -32602: runtime error: …").
function M.plain_error(err)
  local s = tostring(err or "unknown error")
  s = s:gsub("rpc error %-?%d+: ", ""):gsub("runtime error: ", "")
  return s
end

--- opts: { first_run = true } when it opened by itself. `hooks.changed()`
--- asks for a redraw, `hooks.close(skipped)` closes the window.
--- Returns { st, opts, rows(), hint(), on_key, paste(text) }.
function M.page(opts, hooks)
  local catalog = require("bone.catalog")
  local st = {
    step = "welcome",
    sel = 1,
    edit = nil,
    note = nil,
    form = nil, -- name, base_url, model, key, key_env
    packages = nil, -- catalog entries, nil while loading
    packages_err = nil,
    picked = {},
    log = {},
    models = nil, -- the server's model ids, for the Model field (↑↓ while editing)
    models_err = nil,
    busy = false, -- installing a subscription's plugin, or checking the server
    keyless_ok = false, -- Continue was pressed once with no key anywhere
    probe = nil, -- the last GET /models: { err, status, key }
    forced = nil, -- the details Continue was pressed on despite a problem found
    checking = nil, -- the handle of the test request after saving
    failed = nil, -- why the test request failed: the done step offers going back
    first_prompts = {
      "Explain this project",
      "Find the main entry point",
      "Review my git changes",
      "Run the tests and summarize failures",
    },
  }
  local redraw, close = hooks.changed, hooks.close
  -- Plugins the core left out because their core.lua failed: the welcome
  -- names them, as they may be why setup opened.
  st.broken = {}
  bone.request("plugin/list", {}, function(list)
    for _, p in ipairs(list or {}) do
      if p.error then
        st.broken[#st.broken + 1] = p
      end
    end
    if #st.broken > 0 then
      redraw()
    end
  end)

  -- The rows of the step on screen: { label, value, key | action }.
  local function rows()
    if st.step == "provider" then
      local out = {}
      for _, s in ipairs(saved_providers()) do
        local host = s.base_url:match("^%w+://([^/]+)") or s.base_url
        out[#out + 1] = { label = s.name, saved = s, group = "already set up",
          aside = (s.model ~= "" and (s.model .. " · ") or "") .. host }
      end
      for i, p in ipairs(M.PRESETS) do
        out[#out + 1] = { label = p.title, preset = i, group = p.group }
      end
      return out
    elseif st.step == "details" then
      local f = st.form
      return {
        { label = "Name", key = "name", value = f.name, hint = "how settings and /config call it" },
        { label = "URL", key = "base_url", value = f.base_url, hint = "the OpenAI-compatible endpoint, ending in /v1" },
        { label = "Model", key = "model", value = f.model, hint = st.models and #st.models > 0
          and ("enter, then ↑↓ to pick one of the server's %d models, or type a name"):format(#st.models)
          or st.models_err and ("the model name the server knows (cannot list them: " .. st.models_err .. ")")
          or "the model name the server knows" },
        {
          label = "API key",
          key = "key",
          value = f.key ~= "" and (string.rep("•", math.min(#f.key, 12)) .. " (" .. #f.key .. " characters)")
            or f.existing and "(unchanged)" or "(none)",
          hint = ((f.name == "local" and is_local(f.base_url)) and "most servers on this machine need none; " or "")
            .. (f.existing and "leave it to keep the saved key; " or "")
            .. "saved in ~/.bone/secrets.json, readable only by you; or leave it and use the variable below",
        },
        { label = "Key variable", key = "key_env", value = f.key_env, hint = "an environment variable that holds the key" },
        { label = "Continue", action = "details_done" },
      }
    elseif st.step == "packages" then
      local out, picked = {}, 0
      for _, e in ipairs(st.packages or {}) do
        if st.picked[e.name] then
          picked = picked + 1
        end
        if e.state == "available" then
          out[#out + 1] = {
            label = catalog.label(e),
            value = (st.picked[e.name] and "[x] " or "[ ] ") .. (e.description or ""),
            package = e,
          }
        end
      end
      -- The button first, where it is seen without scrolling: the list is optional.
      table.insert(out, 1,
        { label = picked > 0 and ("Install %d and finish"):format(picked) or "Finish (no plugins)", action = "apply" })
      return out
    end
    return {}
  end

  local function apply()
    st.step = "applying"
    local f = st.form
    -- The log: { text, state = "active", "done" or "error" }. One entry per
    -- thing done, changed in place when it finishes.
    local function say(text, state)
      local e = { text = text, state = state or "done" }
      st.log[#st.log + 1] = e
      redraw()
      return e
    end
    local function finish(e, text, state)
      e.text, e.state = text, state or "done"
      redraw()
    end
    local spec = { base_url = f.base_url, model = f.model, api = f.api }
    if f.key_env ~= "" then
      spec.api_key_env = f.key_env
    end
    local queue = {}
    for _, e in ipairs(st.packages or {}) do
      if st.picked[e.name] then
        queue[#queue + 1] = e
      end
    end
    local function finished()
      st.step, st.sel = "done", 1
      redraw()
    end
    local function install()
      if #queue == 0 then
        return finished()
      end
      local remaining = #queue
      for _, e in ipairs(queue) do
        local line = say("installing " .. catalog.label(e) .. "…", "active")
        catalog.install(e, function(ok, err)
          if ok then
            finish(line, "installed " .. catalog.label(e))
          else
            finish(line, "error: " .. catalog.label(e) .. ": " .. M.plain_error(err), "error")
          end
          remaining = remaining - 1
          if remaining == 0 then
            finished()
          end
        end)
      end
    end
    -- One tiny request through the provider, so "ready" means it answered.
    local function verify()
      local line = say("checking that " .. f.name .. " answers…", "active")
      local over = false
      local function settle(text, state, failed)
        if over then
          return
        end
        over, st.checking, st.failed = true, nil, failed
        M.failing = failed and f.name or nil
        finish(line, text, state)
        install()
      end
      st.skip_check = function() settle("skipped the check", "done") end
      local h = bone.model.complete({ provider = f.name, prompt = "Reply with the single word: ok" }, nil,
        function(res, err)
          if err or not res then
            local msg = M.plain_error(err or "no answer")
            settle(f.name .. " did not answer: " .. (errors.explain(msg, f.name) or msg), "error", msg)
          else
            settle(f.name .. " answered", "done")
          end
        end)
      if not over then
        st.checking = h or true
      end
    end
    local function after_key()
      bone.settings.set("provider", f.name, function(_, err)
        if err then
          say("error: " .. M.plain_error(err), "error")
          st.failed = M.plain_error(err)
          return install()
        end
        M.none = false
        local chosen = f.name .. (f.model ~= "" and (" (" .. f.model .. ")") or "")
        say(said("Saved · Provider = " .. chosen, "saved " .. chosen .. " as the provider"))
        verify()
      end)
    end
    if f.subscription then
      return after_key()
    end
    local saving = say("saving " .. f.name .. "…", "active")
    bone.settings.set("providers." .. f.name, spec, function(_, err)
      if err then
        st.step = "details"
        st.note = { tostring(err), true }
        st.log = {}
        return redraw()
      end
      finish(saving, said("Added provider " .. f.name, "saved " .. f.name))
      if f.key == "" then
        return after_key()
      end
      bone.request("secrets/set", { provider = f.name, key = f.key }, function(_, kerr)
        if kerr then
          say("error: the key was not saved: " .. M.plain_error(kerr), "error")
        else
          say(said("Saved · API key = saved", "saved the key"))
        end
        after_key()
      end)
    end)
  end

  -- The catalog's plugins, for the packages step (fetched once).
  local function load_packages()
    if st.packages then
      return
    end
    catalog.index(function(entries, err)
      st.packages, st.packages_err = {}, err
      for _, e in ipairs(entries or {}) do
        if e.kind ~= "tui" then
          st.packages[#st.packages + 1] = e
        end
      end
      redraw()
    end)
  end

  -- The key the details give: typed here, else the key variable's value.
  local function key_of(f)
    if f.key ~= "" then
      return f.key
    end
    local v = f.key_env ~= "" and os.getenv(f.key_env) or nil
    return v ~= "" and v or nil
  end

  -- Ask the server which models it has (OpenAI-style GET /models), so the
  -- Model field can offer them. Quietly nothing when it cannot say.
  local function fetch_models(cb)
    local f = st.form
    if not f or f.subscription or f.base_url == "" then
      if cb then cb() end
      return
    end
    local key = key_of(f)
    local headers = {}
    if key and f.base_url:find("anthropic%.com") then
      headers["x-api-key"], headers["anthropic-version"] = key, "2023-06-01"
    elseif key then
      headers["Authorization"] = "Bearer " .. key
    end
    local url = f.base_url:gsub("/+$", "") .. "/models"
    local asked = url .. "\0" .. (key or "")
    st.models_for, st.models, st.models_err, st.probe = asked, nil, nil, nil
    bone.http({ url = url, headers = headers, timeout = 8000 }, function(res, err)
      if st.models_for ~= asked then
        return
      end
      local names = {}
      if res and res.status == 200 then
        local ok, doc = pcall(bone.json.decode, res.body or "")
        for _, m in ipairs(ok and type(doc) == "table" and type(doc.data) == "table" and doc.data or {}) do
          if type(m) == "table" and type(m.id) == "string" then
            names[#names + 1] = m.id
          end
        end
      end
      table.sort(names)
      st.probe = { err = err, status = res and res.status, key = key ~= nil }
      st.models = #names > 0 and names or nil
      st.models_err = #names == 0 and (err and "not reachable"
        or res and (res.status == 401 or res.status == 403)
          and (key and "the key was refused" or f.existing and "the saved key is not checked here" or "it needs an API key")
        or res and res.status == 200 and "no models listed"
        or res and ("HTTP " .. res.status) or "no answer") or nil
      -- One model only: that is the one.
      if #names == 1 and f.model == "" then
        f.model = names[1]
      end
      redraw()
      if cb then cb() end
    end)
  end

  -- What the last GET /models says is wrong with the details, or nil.
  local function probe_problem()
    local f, p = st.form, st.probe
    if not p then
      return nil
    end
    local base = f.base_url:gsub("/+$", "")
    local host = base:match("^%w+://([^/]+)") or base
    if p.err then
      return "nothing answered at " .. host .. (is_local(base) and ": is the server running?" or ": check the URL")
    elseif p.status == 404 and not base:match("/v%d+$") then
      return "no OpenAI-compatible API at this URL; it usually ends in /v1 (" .. base .. "/v1)"
    elseif p.status == 404 then
      return nil -- some servers list no models; the check after saving tries the model itself
    elseif p.status == 401 or p.status == 403 then
      if f.existing and f.key == "" then
        return nil -- the saved key is not sent here; the check after saving tries it
      end
      return p.key and "the server refused this API key" or "the server wants an API key"
    elseif st.models and f.model ~= "" then
      for _, m in ipairs(st.models) do
        if m == f.model then
          return nil
        end
      end
      return f.model .. " is not one of the server's " .. #st.models .. " models (enter on Model, then ↑↓ to pick)"
    end
    return nil
  end

  -- A subscription preset: install its plugin (unless it is), then use the
  -- provider it adds, which it does only when the vendor's CLI is logged in.
  local function subscribe(p)
    local label = p.title:match("^(.-)%s*%(") or p.title
    local function use()
      bone.model.list(function(list)
        st.busy = false
        for _, m in ipairs(list or {}) do
          if m.name == p.name then
            st.form = { name = p.name, base_url = "", model = m.model or "", key = "", key_env = "", subscription = label,
              login = p.login }
            st.step, st.sel, st.note = "packages", 1, nil
            load_packages()
            return redraw()
          end
        end
        st.note = { ("%s is installed, but found no %s login. Run `%s` in a terminal, then choose %s again.")
          :format(label, label, p.login, label), true }
        redraw()
      end)
    end
    st.busy, st.note = true, { "getting the " .. label .. " plugin…" }
    redraw()
    catalog.index(function(entries, err)
      local e
      for _, x in ipairs(entries or {}) do
        if x.name == p.plugin and x.kind ~= "tui" then
          e = x
        end
      end
      if not e then
        st.busy, st.note = false, { "the catalog has no " .. label .. " plugin" .. (err and (": " .. err) or ""), true }
        return redraw()
      elseif e.state == "unavailable" then
        st.busy, st.note = false, { label .. " " .. e.blocked, true }
        return redraw()
      elseif e.state ~= "available" then
        return use()
      end
      catalog.install(e, function(ok, ierr)
        if not ok then
          st.busy, st.note = false, { label .. ": " .. M.plain_error(ierr), true }
          return redraw()
        end
        use()
      end)
    end)
  end

  local function check_details()
    local f = st.form
    if not f.name:match("^[%w_%-]+$") then
      return "the name is letters, digits, _ and -"
    elseif f.base_url == "" then
      return "the URL is needed"
    elseif f.model == "" then
      -- A wrong URL first: no model can be picked until the server answers.
      return probe_problem() or (st.models
        and ("the model is needed: enter on Model, then ↑↓ to pick one of the server's %d"):format(#st.models)
        or "the model is needed: the name the server gives it")
    elseif not key_of(f) and not f.existing and not is_local(f.base_url) and not st.keyless_ok then
      st.keyless_ok = true
      return f.key_env ~= ""
        and ("no API key: type one above, or set " .. f.key_env .. " (Continue again to go on without one)")
        or "no API key: type one above (Continue again to go on without one)"
    end
  end

  local function on_key(k)
    if st.step == "applying" and st.checking and k == "esc" then
      local h = st.checking
      st.skip_check()
      if type(h) == "table" or type(h) == "userdata" then
        pcall(function() h:cancel() end)
      end
      return true
    end
    if st.step == "applying" or st.busy then
      return true
    end
    if st.step == "done" and st.failed then
      if k == "enter" then
        -- Back to what to fix, with why above it.
        local why, f = st.failed, st.form
        local status = errors.status(why)
        st.log, st.failed, st.forced = {}, nil, nil
        if f.subscription then
          st.step, st.sel = "provider", 1
        else
          st.step = "details"
          st.sel = (status == 401 or status == 403) and 4 or status == 404 and 3 or 2
        end
        st.note = { (errors.explain(why, f.name) or errors.detail(why, 160))
          .. (f.login and (". Is the CLI installed and logged in? Run `" .. f.login .. "` in a terminal.") or ""), true }
      elseif k == "esc" or k == "q" then
        close(false)
      end
      return true
    end
    if st.step == "done" then
      if k == "up" or k == "wheelup" then
        st.sel = math.max(1, st.sel - 1)
      elseif k == "down" or k == "wheeldown" then
        st.sel = math.min(#st.first_prompts, st.sel + 1)
      elseif k == "enter" then
        local prompt = st.first_prompts[st.sel]
        close(false)
        bone.prompt.set(prompt)
      elseif k == "esc" or k == "q" then
        close(false)
      end
      return true
    end
    if st.step == "welcome" then
      if k == "enter" then
        st.step, st.sel = "provider", 1
      elseif k == "esc" or k == "ctrl+c" then
        close(true)
      end
      return true
    end
    local list = rows()
    local row = list[st.sel]
    if st.edit then
      if row.key == "model" and st.models and (k == "up" or k == "down") then
        -- ↑↓ step through the server's models that contain what was typed.
        local query, matches, at = (st.model_query or ""):lower(), {}, 0
        for _, m in ipairs(st.models) do
          if m:lower():find(query, 1, true) then
            matches[#matches + 1] = m
            if m == st.edit then
              at = #matches
            end
          end
        end
        if #matches > 0 then
          at = at + (k == "down" and 1 or -1)
          if at < 1 then at = #matches elseif at > #matches then at = 1 end
          st.edit = matches[at]
          st.note = { ("%d of %d models%s"):format(at, #matches, query ~= "" and (" matching " .. query) or "") }
        else
          st.note = { "no model contains " .. query, true }
        end
      elseif k == "enter" then
        -- No stray spaces (a pasted key has them); a name's spaces become -.
        local v = st.edit:gsub("^%s+", ""):gsub("%s+$", "")
        if row.key == "name" then
          v = v:gsub("%s+", "-")
        end
        st.form[row.key] = v
        st.edit, st.note = nil, nil
        if row.key == "base_url" or row.key == "key" or row.key == "key_env" then
          st.keyless_ok = false
          fetch_models()
        end
      elseif k == "esc" then
        st.edit, st.note = nil, nil
      else
        st.edit = bone.text.edit(st.edit, k) or st.edit
        if row.key == "model" then
          st.model_query, st.note = st.edit, nil
        end
      end
      return true
    end
    st.note = nil
    if k == "esc" or k == "ctrl+c" then
      if st.step == "provider" then
        close(true)
      elseif st.step == "details" then
        st.step, st.sel = "provider", 1
      elseif st.step == "packages" then
        st.step, st.sel = st.form.subscription and "provider" or "details", 1
      end
    elseif k == "up" or k == "wheelup" then
      st.sel = math.max(1, st.sel - 1)
    elseif k == "down" or k == "wheeldown" then
      st.sel = math.min(math.max(#list, 1), st.sel + 1)
    elseif st.step == "provider" and k == "enter" and row then
      local p = row.saved or M.PRESETS[row.preset]
      if p.plugin then
        subscribe(p)
        return true
      end
      -- One set up before by this name: its values, to change what is wrong.
      local s = row.saved or saved_named(p.name)
      st.form = {
        name = p.name,
        base_url = s and s.base_url or p.base_url,
        model = s and s.model or p.model,
        key = "",
        key_env = s and s.key_env ~= "" and s.key_env or p.key_env or "",
        api = s and s.api or p.api,
        existing = s ~= nil,
      }
      st.step, st.sel, st.keyless_ok, st.forced = "details", st.form.base_url == "" and 1 or 3, false, nil
      fetch_models()
    elseif st.step == "details" and k == "enter" and row then
      if row.action == "details_done" then
        local bad = check_details()
        if bad then
          st.note = { bad, true }
        else
          -- Ask the server now, so a wrong URL, key or model shows here
          -- rather than on the first message.
          local f = st.form
          st.busy, st.note = true, { "checking " .. (f.base_url:match("^%w+://([^/]+)") or f.base_url) .. "…" }
          fetch_models(function()
            st.busy, st.note = false, nil
            local problem = probe_problem()
            local sig = table.concat({ f.base_url, f.model, f.key, f.key_env }, "\0")
            if problem and st.forced ~= sig then
              st.forced = sig
              st.note = { problem .. " (Continue again to save it anyway)", true }
            else
              st.step, st.sel = "packages", 1
              load_packages()
            end
            redraw()
          end)
        end
      else
        st.edit = row.key == "key" and st.form.key or (st.form[row.key] or "")
        st.model_query = row.key == "model" and st.edit or nil
      end
    elseif st.step == "packages" and row then
      if row.action == "apply" and k == "enter" then
        apply()
      elseif row.package and (k == "space" or k == "enter") then
        st.picked[row.package.name] = not st.picked[row.package.name] or nil
      end
    end
    return true
  end

  --- The keys that do something now.
  local function hint()
    if st.step == "welcome" then
      return "enter start · esc " .. (opts.first_run and "not now (/setup later)" or "close")
    elseif st.step == "applying" then
      return st.checking and "esc skip the check" or "working…"
    elseif st.step == "done" and st.failed then
      return "enter go back and fix it · esc close anyway"
    elseif st.step == "done" then
      return "↑↓ choose · enter use prompt · esc close"
    elseif st.edit and st.models and rows()[st.sel] and rows()[st.sel].key == "model" then
      return "↑↓ the server's models · enter save · esc cancel"
    elseif st.edit then
      return "enter save · esc cancel"
    elseif st.busy then
      return "working…"
    elseif st.step == "provider" then
      return "↑↓ move · enter choose · esc close"
    elseif st.step == "details" then
      return "↑↓ move · enter edit · esc back"
    end
    local cur = rows()[st.sel]
    if cur and cur.action then
      return "enter finish · ↓ plugins · esc back"
    end
    return "↑↓ move · space pick · ↑ to the top to finish · esc back"
  end

  local function paste(text)
    if st.edit then
      st.edit = st.edit .. text:gsub("[\r\n]", "")
      redraw()
    end
  end

  return { st = st, opts = opts, rows = rows, hint = hint, on_key = on_key, paste = paste }
end

-- The steps a step bar counts.
local STEPS = { provider = 1, details = 2, packages = 3 }
local STEP_NAMES = { "Provider", "Details", "Packages" }
local SPIN = { "⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏" }

-- A line of `hl` text in which `code` spans take the code color.
local function code_line(text, hl)
  local line, on = { { "   " } }, false
  for part in (text .. "`"):gmatch("(.-)`") do
    if part ~= "" then
      line[#line + 1] = { part, on and "MdCode" or hl }
    end
    on = not on
  end
  return line
end

-- "↑↓ move · enter choose": each key in the accent, what it does dimmed.
local function hint_line(text)
  local line = { { "   " } }
  local first = true
  for part in (text .. " · "):gmatch("(.-) · ") do
    if not first then
      line[#line + 1] = { " · ", "Dim" }
    end
    first = false
    local key, what = part:match("^(%S+)%s+(.*)$")
    if key and not key:find("…") then
      line[#line + 1] = { key, "Accent" }
      line[#line + 1] = { " " .. what, "Dim" }
    else
      line[#line + 1] = { part, "Dim" }
    end
  end
  return line
end

local function render(page, ctx)
  local st, opts, rows = page.st, page.opts, page.rows
  local w = math.max(ctx.width, 30)
  local spin = SPIN[math.floor(bone.now() / 100) % #SPIN + 1]
  local out = { { { fill = "─", hl = "WinSeparator" } } }
  local title = { { " Setup", "Accent" } }
  local at = STEPS[st.step]
  if at then
    title[#title + 1] = { "   " }
    for i, name in ipairs(STEP_NAMES) do
      if i > 1 then
        title[#title + 1] = { " ─ ", "Dim" }
      end
      if i < at then
        title[#title + 1] = { "✓ " .. name, "Success" }
      else
        title[#title + 1] = { i .. " " .. name, i == at and "Accent" or "Dim" }
      end
    end
  end
  out[#out + 1] = title
  out[#out + 1] = ""
  if st.step == "welcome" then
    out[#out + 1] = { { "   Welcome to bone", "MdHeading" } }
    out[#out + 1] = { { "   Connect a model and start talking.", "Dim" } }
    out[#out + 1] = ""
    local function para(text, hl, lead)
      for _, l in ipairs(bone.text.wrap({ { text, hl } }, w - 1, { first = { { lead or "   " } },
        rest = { { lead and "     " or "   " } } })) do
        out[#out + 1] = l
      end
    end
    para("Bone needs a model to talk to. Any of these works:", "Normal")
    para("a server on this machine: Ollama, llama.cpp, LM Studio (free, runs locally)", "Normal", "   • ")
    para("a hosted service with an API key: OpenAI, Anthropic, OpenRouter, DeepSeek", "Normal", "   • ")
    para("a Claude or ChatGPT plan you already pay for, through its CLI", "Normal", "   • ")
    out[#out + 1] = ""
    para("It takes a minute, and /setup brings this back any time.", "Dim")
    for _, p in ipairs(st.broken or {}) do
      out[#out + 1] = ""
      local wrapped = bone.text.wrap({ { "plugin " .. p.name .. " was not loaded: " .. M.plain_error(p.error), "ErrorMsg" } }, w,
        { first = { { "   " } } })
      for i = 1, math.min(#wrapped, 3) do
        out[#out + 1] = wrapped[i]
      end
    end
  elseif st.step == "applying" or st.step == "done" then
    for _, e in ipairs(st.log) do
      local mark = e.state == "active" and { spin .. " ", "Accent" }
        or e.state == "error" and { "✗ ", "ErrorMsg" } or { "✓ ", "Success" }
      local hl = e.state == "active" and "Normal" or e.state == "error" and "ErrorMsg" or "Dim"
      if e.state == "error" then
        local wrapped = bone.text.wrap({ { e.text, hl } }, w - 1, { first = { { "   " }, mark }, rest = { { "     " } } })
        for i = 1, math.min(#wrapped, 3) do
          out[#out + 1] = wrapped[i]
        end
      else
        out[#out + 1] = { { "   " }, mark, { bone.text.truncate(e.text, w - 5), hl } }
      end
    end
    if st.step == "done" and st.failed then
      out[#out + 1] = ""
      out[#out + 1] = { { "   " }, { "Not working yet.", "MdHeading" } }
      local said = errors.detail(st.failed, 240)
      local next_step = errors.next_step(st.failed)
      if st.form and st.form.login then
        next_step = "Is the CLI installed and logged in? Run `" .. st.form.login .. "` in a terminal."
      end
      for _, text in ipairs({ said, next_step }) do
        for i, l in ipairs(bone.text.wrap({ { text, "Dim" } }, w - 1, { first = { { "   " } } })) do
          if i <= 3 then out[#out + 1] = l end
        end
      end
      out[#out + 1] = ""
    elseif st.step == "done" then
      out[#out + 1] = ""
      out[#out + 1] = { { "   " }, { "✓ ", "Success" }, { "Bone is ready.", "MdHeading" } }
      out[#out + 1] = { { "   Try asking", "Dim" } }
      for i, prompt in ipairs(st.first_prompts) do
        local on = i == st.sel
        out[#out + 1] = {
          { on and " › " or "   ", on and "Accent" or nil },
          { bone.text.truncate(prompt, w - 3), on and "Selection" or "Normal" },
          on and { fill = " ", hl = "Selection" } or nil,
        }
      end
      out[#out + 1] = ""
    else
      bone.ui.refresh_in(100)
    end
  else
    local list = rows()
    st.sel = math.max(1, math.min(st.sel, math.max(#list, 1)))
    if st.step == "packages" then
      if st.packages_err then
        out[#out + 1] = { { "   the catalog is not reachable (" .. st.packages_err .. "); /catalog later", "Dim" } }
      elseif not st.packages then
        out[#out + 1] = { { "   loading the catalog…", "Dim" } }
      else
        out[#out + 1] = { { "   Optional: plugins to add now. Finish skips them; /catalog has them later.", "Dim" } }
      end
    end
    local label_w = 0
    for _, r in ipairs(list) do
      local label = (r.preset or r.saved) and M.row_parts(r) or r.package and r.label
        or r.value ~= nil and r.label
      if label then
        label_w = math.max(label_w, bone.text.width(label))
      end
    end
    label_w = label_w + 3
    local room = math.max(math.min(14, (ctx.height or 24) - 9 - (st.step == "packages" and 2 or 0)), 3)
    local first = math.max(1, st.sel - room + 1)
    for i = first, math.min(#list, first + room - 1) do
      local r = list[i]
      local on = i == st.sel
      local body, quiet = on and "Selection" or "Normal", on and "Selection" or "Dim"
      if r.group and (i == first or list[i - 1].group ~= r.group) then
        out[#out + 1] = { { "   " .. r.group, "Dim" } }
      end
      if r.action and i > 1 then
        out[#out + 1] = ""
      end
      local line = { { on and " › " or "   ", on and "Accent" or nil } }
      local rest = w - 3 - label_w
      if r.preset or r.saved then
        local name, aside = M.row_parts(r)
        line[#line + 1] = { pad(name, label_w), body }
        line[#line + 1] = { bone.text.truncate(aside, math.max(rest, 1)), quiet }
      elseif r.package then
        local picked = st.picked[r.package.name]
        -- Every span of the selected row is on the selection, so its bar
        -- runs unbroken from the marker to the edge.
        line[#line + 1] = { "[", quiet }
        line[#line + 1] = { picked and "✓" or " ", on and body or "Success" }
        line[#line + 1] = { "] ", quiet }
        line[#line + 1] = { pad(r.label, label_w), body }
        line[#line + 1] = { bone.text.truncate(r.package.description or "", math.max(rest - 4, 1)), quiet }
      elseif r.action then
        line[#line + 1] = { r.label, on and body or "Accent" }
      else
        local editing = on and st.edit
        local shown = editing and ((r.key == "key" and string.rep("•", #st.edit) or st.edit) .. "▏")
          or (r.value ~= "" and r.value or "(empty)")
        line[#line + 1] = { pad(r.label, label_w), quiet }
        line[#line + 1] = { bone.text.truncate(shown, math.max(rest, 1)), (r.value == "" and not editing) and quiet or body }
      end
      if on then
        line[#line + 1] = { fill = " ", hl = "Selection" }
      end
      out[#out + 1] = line
      if r.action and i == 1 and #list > 1 then
        out[#out + 1] = ""
      end
    end
    out[#out + 1] = ""
    local cur = list[st.sel]
    -- The selected package's whole description; the row shows its start.
    local about = cur and cur.package and cur.package.description
    local note = st.note and ((st.note[2] and "error: " or "") .. st.note[1]) or about or (cur and cur.hint) or ""
    local wrapped = bone.text.wrap({ { note, st.note and st.note[2] and "ErrorMsg" or "Dim" } }, w,
      { first = { { "   " } } })
    for i = 1, math.min(#wrapped, 3) do
      out[#out + 1] = wrapped[i]
    end
  end
  if st.step == "applying" or st.busy then
    out[#out + 1] = { { "   " }, { spin, "Accent" }, { " working…", "Dim" },
      st.checking and { " · esc skips the check", "Dim" } or nil }
    bone.ui.refresh_in(100)
  else
    out[#out + 1] = hint_line(page.hint())
  end
  return out
end

--- /setup: the page in a window. A library draws it differently by setting
--- `bone.ui.windows.setup(page)`, which returns the window's spec.
function M.open(opts)
  opts = opts or {}
  local id, paste_event
  local page = M.page(opts, {
    changed = function() if id then bone.ui.update(id, {}) end end,
    close = function(skipped)
      if paste_event then
        bone.off(paste_event)
        paste_event = nil
      end
      bone.ui.close(id)
      if skipped and opts.first_run then
        bone.settings.set("setup.skipped", true)
        bone.notify("Setup paused: /setup when you’re ready.")
      elseif not skipped and bone.settings.get("setup.skipped") then
        bone.settings.reset("setup.skipped")
      end
    end,
  })
  local view = bone.ui.windows.setup
  local spec = view and view(page) or { lines = function(ctx) return render(page, ctx) end, anchor = "prompt" }
  spec.on_key = page.on_key
  id = bone.ui.popup(spec)
  paste_event = bone.on("paste", function(ev)
    if ev.context == "popup" then page.paste(ev.text or "") end
  end)
  return id
end

return M
