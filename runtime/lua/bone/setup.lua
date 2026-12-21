local M = {}
local errors = require("bone.errors")

M.none = nil

M.failing = nil

M.PRESETS = {
  {
    title = "A server on this machine (llama.cpp, vLLM, tabbyAPI, Ollama, LM Studio)",
    name = "local",
    base_url = "http://localhost:8080/v1",
    model = "",
    group = "on this machine",
  },
  { title = "OpenRouter", name = "openrouter", base_url = "https://openrouter.ai/api/v1", model = "",
    key_env = "OPENROUTER_API_KEY", group = "hosted" },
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
  { title = "Google Gemini", name = "gemini", base_url = "https://generativelanguage.googleapis.com/v1beta/openai",
    model = "", key_env = "GEMINI_API_KEY", group = "hosted" },
  { title = "DeepSeek", name = "deepseek", base_url = "https://api.deepseek.com/v1", model = "", key_env = "DEEPSEEK_API_KEY",
    group = "hosted" },
  { title = "xAI", name = "xai", base_url = "https://api.x.ai/v1", model = "", key_env = "XAI_API_KEY", group = "hosted" },
  { title = "Mistral", name = "mistral", base_url = "https://api.mistral.ai/v1", model = "", key_env = "MISTRAL_API_KEY",
    group = "hosted" },
  { title = "Groq", name = "groq", base_url = "https://api.groq.com/openai/v1", model = "", key_env = "GROQ_API_KEY",
    group = "hosted" },
  { title = "Together AI", name = "together", base_url = "https://api.together.xyz/v1", model = "",
    key_env = "TOGETHER_API_KEY", group = "hosted" },
  { title = "Fireworks AI", name = "fireworks", base_url = "https://api.fireworks.ai/inference/v1", model = "",
    key_env = "FIREWORKS_API_KEY", group = "hosted" },
  { title = "Cerebras", name = "cerebras", base_url = "https://api.cerebras.ai/v1", model = "", key_env = "CEREBRAS_API_KEY",
    group = "hosted" },
  { title = "Moonshot AI Kimi", name = "moonshot", base_url = "https://api.moonshot.ai/v1", model = "",
    key_env = "MOONSHOT_API_KEY", group = "hosted" },
  { title = "Z.ai GLM", name = "zai", base_url = "https://api.z.ai/api/paas/v4", model = "", key_env = "ZAI_API_KEY",
    group = "hosted" },
  { title = "MiniMax", name = "minimax", base_url = "https://api.minimax.io/v1", model = "", key_env = "MINIMAX_API_KEY",
    group = "hosted" },
  { title = "Alibaba Cloud Qwen", name = "qwen", base_url = "https://dashscope-intl.aliyuncs.com/compatible-mode/v1",
    model = "", key_env = "DASHSCOPE_API_KEY", group = "hosted" },
  { title = "Hugging Face", name = "huggingface", base_url = "https://router.huggingface.co/v1", model = "",
    key_env = "HF_TOKEN", group = "hosted" },
  { title = "Codex (your ChatGPT plan, through the Codex CLI's login)", name = "codex", plugin = "codex",
    native = "codex_native", login = "codex login", group = "a plan you already pay for" },
  { title = "Claude Code (your Claude plan, through the Claude Code CLI's login)", name = "claude_code",
    plugin = "claude-code", native = "claude_native", login = "claude auth login", group = "a plan you already pay for" },
  { title = "Grok (your SuperGrok or X plan, through the Grok Build CLI's login)", name = "grok", plugin = "grok",
    login = "grok login", group = "a plan you already pay for" },
  { title = "GLM Coding Plan (your Z.ai plan, with its API key)", name = "glm_plan",
    base_url = "https://api.z.ai/api/coding/paas/v4", model = "", key_env = "ZAI_API_KEY",
    group = "a plan you already pay for" },
  { title = "Kimi Code (your Kimi plan, with its API key)", name = "kimi_code", base_url = "https://api.kimi.com/coding/v1",
    model = "", key_env = "KIMI_API_KEY", group = "a plan you already pay for" },
  { title = "Ollama Cloud (your Ollama plan, with its API key)", name = "ollama_cloud", base_url = "https://ollama.com/v1",
    model = "", key_env = "OLLAMA_API_KEY", group = "a plan you already pay for" },
  { title = "Another OpenAI-compatible service", name = "", base_url = "", model = "", group = "other" },
}

function M.preset_parts(p)
  local name, aside = p.title:match("^(.-)%s*%((.*)%)$")
  if name then return name, aside end
  return p.title, p.base_url ~= "" and p.base_url:match("^%w+://([^/]+)") or "you enter the address yourself"
end

local function preset_index(name)
  for i, p in ipairs(M.PRESETS) do
    if p.name == name then return i end
  end
end

local function found_parts(f)
  if f.kind == "server" then
    local host = f.base_url:match("^%w+://([^/]+)") or f.base_url
    local n = #(f.models or {})
    return f.title, host .. (n == 1 and (" · " .. f.models[1]) or n > 1 and (" · " .. n .. " models") or "")
  end
  local name = M.preset_parts(M.PRESETS[preset_index(f.preset)])
  if f.kind == "key" then
    return name, "$" .. f.key_env
  end
  return name, "v" .. f.version
end

function M.found_status(f)
  if f.kind == "server" then return "running", "Success" end
  if f.kind == "key" then return "key found", "Success" end
  if f.logged_in == true then return "signed in", "Success" end
  if f.logged_in == false then return "not signed in", "WarningMsg" end
  return "installed", "Dim"
end

function M.summary(st)
  local f, names = st.form or {}, st.installed or {}
  return {
    { "Provider", (f.name or "") .. ((f.model or "") ~= "" and (" · " .. f.model) or "") },
    { "Plugins", #names == 0 and "none added" or #names <= 3 and table.concat(names, ", ")
      or (#names .. " added · " .. table.concat(names, ", ")) },
  }
end

function M.took(ms)
  return ms < 1000 and (math.max(math.floor(ms + 0.5), 1) .. " ms") or ("%.1f s"):format(ms / 1000)
end

local GREETING = "Greet the person who just set you up in bone in one short, friendly sentence, "
  .. "and say you're ready to help with their code."

function M.row_parts(r)
  if r.found then
    return found_parts(r.found)
  elseif r.preset then
    return M.preset_parts(M.PRESETS[r.preset])
  end
  return "Edit " .. r.label, r.aside or ""
end

function M.loop_parts(st, r)
  if not r.loop then return nil end
  local name = M.preset_parts(M.PRESETS[preset_index(r.loop)])
  if st.loop[r.loop] == "own" then
    return name .. "'s own loop", "own"
  end
  return "bone's agent loop", "bone"
end

function M.loop_hint(st, r)
  local label, which = M.loop_parts(st, r)
  if not label then return nil end
  local name = M.preset_parts(M.PRESETS[preset_index(r.loop)])
  if which == "own" then
    return name .. " works with its own tools and permissions, and bone shows the chat (the native-agents plugin)."
  end
  return "Bone runs the tools, approvals and history, and " .. name .. " only answers (the "
    .. M.PRESETS[preset_index(r.loop)].plugin .. " plugin). ←→ to let " .. name .. " run its own loop instead."
end

function M.server_said(failed, form)
  if not errors.explain(failed, form and form.name) then return nil end
  return ((form and form.name) or "the server") .. " said: “" .. errors.detail(failed, 240) .. "”"
end

function M.next_step(failed, form)
  local step = errors.next_step(failed)
  if step or not (form and form.login) then return step end
  return "Is " .. (form.subscription or "the CLI") .. " signed in? Run `" .. form.login .. "` in a terminal."
end

local function said(tui_text, gui_text)
  if require("bone.keylabel").is_gui() then return gui_text end
  return tui_text
end

local function is_local(url)
  url = url or ""
  return url:find("://localhost") or url:find("://127%.") or url:find("://%[::1%]") or url:find("://0%.0%.0%.0")
end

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

function M.first_run()
  require("bone.settings_page")
  bone.on("ready", function()
    bone.request("plugin/list", {}, function(list)
      for _, p in ipairs(list or {}) do
        if p.error then
          bone.notify(("plugin %s was not loaded: %s"):format(p.name, M.plain_error(p.error)), "error")
        end
      end
    end)
    local skipped = bone.settings.get("setup.skipped")
    bone.model.list(function(list)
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

function M.plain_error(err)
  local s = tostring(err or "unknown error")
  s = s:gsub("rpc error %-?%d+: ", ""):gsub("runtime error: ", "")
  return s
end

function M.page(opts, hooks)
  local catalog = require("bone.catalog")
  local st = {
    step = "provider",
    sel = 1,
    loop = {},
    found = {},
    detecting = true,
    edit = nil,
    note = nil,
    form = nil,
    packages = nil,
    packages_err = nil,
    picked = {},
    installed = {},
    log = {},
    models = nil,
    models_err = nil,
    busy = false,
    keyless_ok = false,
    probe = nil,
    forced = nil,
    checking = nil,
    failed = nil,
    first_prompts = {
      "Explain this project",
      "Find the main entry point",
      "Review my git changes",
      "Run the tests and summarize failures",
    },
  }
  local redraw, close = hooks.changed, hooks.close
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

  local function rows()
    if st.step == "provider" then
      local out, ready = {}, {}
      for _, f in ipairs(st.found) do
        local i = f.preset and preset_index(f.preset)
        ready[f.preset or f.name] = true
        out[#out + 1] = { found = f, preset = i, group = "ready on this machine",
          loop = i and M.PRESETS[i].native and f.preset or nil }
      end
      for _, s in ipairs(saved_providers()) do
        local host = s.base_url:match("^%w+://([^/]+)") or s.base_url
        out[#out + 1] = { label = s.name, saved = s, group = "already set up",
          aside = (s.model ~= "" and (s.model .. " · ") or "") .. host }
      end
      for i, p in ipairs(M.PRESETS) do
        if not ready[p.name] then
          out[#out + 1] = { label = p.title, preset = i, group = p.group, loop = p.native and p.name or nil }
        end
      end
      return out
    elseif st.step == "details" then
      local f = st.form
      return {
        { label = "Name", key = "name", value = f.name, hint = "how settings and /config call it" },
        { label = "URL", key = "base_url", value = f.base_url, hint = "the OpenAI-compatible endpoint, ending in /v1" },
        { label = "Model", key = "model", value = f.model, hint = st.models and #st.models > 0
          and ("enter, then ↑↓ to pick from the server's models (%d), or type a name"):format(#st.models)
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
        if e.state == "available" then
          picked = picked + (st.picked[e.name] and 1 or 0)
          out[#out + 1] = {
            label = catalog.label(e),
            value = (st.picked[e.name] and "[x] " or "[ ] ") .. (e.description or ""),
            package = e,
            group = st.recommended and (e.recommended and "recommended" or "more") or nil,
          }
        end
      end
      table.insert(out, 1,
        { label = picked > 0 and ("Install %d and finish"):format(picked) or "Finish (no plugins)", action = "apply" })
      return out
    end
    return {}
  end

  local probe_problem

  local function apply()
    st.step = "applying"
    local f = st.form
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
      if st.picked[e.name] and e.state == "available" then
        queue[#queue + 1] = e
      end
    end
    local function finished()
      st.step, st.sel, st.done_at = "done", 1, bone.now()
      redraw()
      bone.defer(1700, redraw)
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
            e.state = "installed"
            st.installed[#st.installed + 1] = catalog.label(e)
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
      st.skip_check = function()
        st.reply = nil
        settle("skipped the check", "done")
      end
      local unreachable = not f.subscription and st.probe and st.probe.err and probe_problem()
      if unreachable then
        return settle(f.name .. " did not answer: " .. unreachable, "error", unreachable)
      end
      local started = bone.now()
      st.reply = { who = f.name, model = f.model, text = "" }
      local h = bone.model.complete({ provider = f.name, prompt = GREETING }, function(d)
        if not over and type(d) == "table" and type(d.text) == "string" then
          st.reply.text = st.reply.text .. d.text
          redraw()
        end
      end, function(res, err)
        if over then return end
        if err or not res then
          st.reply = nil
          local msg = M.plain_error(err or "no answer")
          settle(f.name .. " did not answer: " .. (errors.explain(msg, f.name) or msg), "error", msg)
        else
          if st.reply.text == "" and type(res.content) == "string" then st.reply.text = res.content end
          st.reply.ms = bone.now() - started
          settle(f.name .. " answered in " .. M.took(st.reply.ms), "done")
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

  local function load_packages()
    if st.packages then
      return
    end
    catalog.index(function(entries, err)
      st.packages, st.packages_err = {}, err
      local more = {}
      for _, e in ipairs(entries or {}) do
        if e.kind ~= "tui" then
          local list = e.recommended and st.packages or more
          list[#list + 1] = e
          if e.recommended and e.state == "available" then
            st.picked[e.name], st.recommended = true, true
          end
        end
      end
      for _, e in ipairs(more) do
        st.packages[#st.packages + 1] = e
      end
      redraw()
    end)
  end

  local function key_of(f)
    if f.key ~= "" then
      return f.key
    end
    local v = f.key_env ~= "" and os.getenv(f.key_env) or nil
    return v ~= "" and v or nil
  end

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
      if #names == 1 and f.model == "" then
        f.model = names[1]
      end
      redraw()
      if cb then cb() end
    end)
  end

  function probe_problem()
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
      return nil
    elseif p.status == 401 or p.status == 403 then
      if f.existing and f.key == "" then
        return nil
      end
      return p.key and "the server refused this API key" or "the server wants an API key"
    elseif st.models and f.model ~= "" then
      for _, m in ipairs(st.models) do
        if m == f.model then
          return nil
        end
      end
      return f.model .. " is not among the server's models (enter on Model, then ↑↓ to pick)"
    end
    return nil
  end

  local function subscribe(p)
    local label = p.title:match("^(.-)%s*%(") or p.title
    local function use()
      st.packages = nil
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
        st.installed[#st.installed + 1] = catalog.label(e)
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
      return probe_problem() or (st.models
        and "the model is needed: enter on Model, then ↑↓ to pick from the server's models"
        or "the model is needed: the name the server gives it")
    elseif not key_of(f) and not f.existing and not is_local(f.base_url) and not st.keyless_ok then
      st.keyless_ok = true
      return f.key_env ~= ""
        and ("no API key: type one above, or set " .. f.key_env .. " (Continue again to go on without one)")
        or "no API key: type one above (Continue again to go on without one)"
    end
  end

  local function step_sel(k, n)
    if k == "up" then return st.sel > 1 and st.sel - 1 or n end
    if k == "down" then return st.sel < n and st.sel + 1 or 1 end
    if k == "wheelup" then return math.max(1, st.sel - 1) end
    return math.min(n, st.sel + 1)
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
        local why, f = st.failed, st.form
        local status = errors.status(why)
        st.log, st.failed, st.forced = {}, nil, nil
        if f.subscription then
          st.step, st.sel = "provider", 1
        else
          st.step = "details"
          st.sel = (status == 401 or status == 403) and 4 or status == 404 and 3 or 2
        end
        local step = M.next_step(why, f)
        st.note = { (errors.explain(why, f.name) or errors.detail(why, 160)) .. (step and (". " .. step) or ""), true }
      elseif k == "esc" or k == "q" then
        close(false)
      end
      return true
    end
    if st.step == "done" then
      if k == "up" or k == "down" or k == "wheelup" or k == "wheeldown" then
        st.sel = step_sel(k, #st.first_prompts)
      elseif k == "enter" then
        local prompt = st.first_prompts[st.sel]
        close(false)
        bone.prompt.set(prompt)
      elseif k == "esc" or k == "q" then
        close(false)
      end
      return true
    end
    local list = rows()
    local row = list[st.sel]
    if st.edit then
      if row.key == "model" and st.models and (k == "up" or k == "down") then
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
      elseif k == require("bone.keylabel").binding("select_all") then
        st.edit_all = true
      else
        st.edit = bone.text.edit(st.edit_all and "" or st.edit, k) or st.edit
        st.edit_all = nil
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
    elseif k == "up" or k == "down" or k == "wheelup" or k == "wheeldown" then
      st.sel, st.moved = step_sel(k, math.max(#list, 1)), true
    elseif st.step == "provider" and row and row.loop and (k == "left" or k == "right" or k == "space") then
      st.loop[row.loop] = st.loop[row.loop] ~= "own" and "own" or nil
    elseif st.step == "provider" and k == "enter" and row then
      local found = row.found
      if found and found.kind == "server" then
        local models = found.models or {}
        st.form = { name = found.name, base_url = found.base_url, model = #models == 1 and models[1] or "", key = "",
          key_env = "", existing = saved_named(found.name) ~= nil }
        st.probe, st.models, st.models_err, st.keyless_ok, st.forced = nil, nil, nil, false, nil
        if st.form.model ~= "" then
          st.step, st.sel = "packages", 1
          load_packages()
        else
          st.step, st.sel = "details", 3
          fetch_models()
        end
        return true
      end
      local p = row.saved or M.PRESETS[row.preset]
      if found and found.kind == "cli" and found.logged_in == false then
        local name = M.preset_parts(p)
        st.note = { ("%s is installed but not signed in. Run `%s` in a terminal, then choose it again.")
          :format(name, p.login), true }
        return true
      end
      if p.plugin then
        if row.loop and st.loop[row.loop] == "own" then
          subscribe({ title = p.title, name = p.native, plugin = "native-agents", login = p.login })
        else
          subscribe(p)
        end
        return true
      end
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
        st.edit, st.edit_all = row.key == "key" and st.form.key or (st.form[row.key] or ""), nil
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

  local function row_key(r)
    if r.found then return "found:" .. (r.found.preset or r.found.name) .. ":" .. r.found.kind end
    if r.saved then return "saved:" .. r.saved.name end
    return "preset:" .. tostring(r.preset)
  end

  require("bone.detect").run(M.PRESETS, function(list)
    local cur = st.step == "provider" and st.moved and rows()[st.sel]
    local key = cur and row_key(cur)
    st.found = list
    if key then
      for i, r in ipairs(rows()) do
        if row_key(r) == key then st.sel = i end
      end
    end
    redraw()
  end, function(list)
    st.found, st.detecting = list, false
    redraw()
  end)

  local function hint()
    if st.step == "applying" then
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
      local cur = rows()[st.sel]
      return "↑↓ move" .. (cur and cur.loop and " · ←→ who runs the loop" or "") .. " · enter connect · esc "
        .. (opts.first_run and "not now (/setup later)" or "close")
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
      st.edit, st.edit_all = (st.edit_all and "" or st.edit) .. text:gsub("[\r\n]", ""), nil
      redraw()
    end
  end

  return { st = st, opts = opts, rows = rows, hint = hint, on_key = on_key, paste = paste }
end

local STEPS = { provider = 1, details = 2, packages = 3 }
local STEP_NAMES = { "Provider", "Details", "Plugins" }
local SPIN = { "⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏" }

M.BRAND = { cream = "#efe5d2", sand = "#c9bfae", slate = "#5f7590", sky = "#9db0c8", ink = "#17110c" }

function M.brand_colors()
  local r, g, b = tostring((bone.hl.get("Normal") or {}).bg or ""):match("^#(%x%x)(%x%x)(%x%x)$")
  local light = r and 0.299 * tonumber(r, 16) + 0.587 * tonumber(g, 16) + 0.114 * tonumber(b, 16) >= 128
  local B = M.BRAND
  local groups = {
    SetupBrand = { fg = light and B.ink or B.cream, bold = true, default = true },
    SetupSoft = { fg = light and B.slate or B.sand, default = true },
    SetupSky = { fg = light and B.slate or B.sky, default = true },
    SetupWindow = { fg = B.sand, bg = B.slate, default = true },
  }
  for name, spec in pairs(groups) do bone.hl.set(name, spec) end
end

local MARK = {
  { { "██     ", "SetupBrand" } },
  { { "██████▄", "SetupBrand" } },
  { { "██", "SetupBrand" }, { "╲╲╲", "SetupWindow" }, { "██", "SetupBrand" } },
  { { "██████▀", "SetupBrand" } },
}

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
      line[#line + 1] = { key, "SetupSky" }
      line[#line + 1] = { " " .. what, "Dim" }
    else
      line[#line + 1] = { part, "Dim" }
    end
  end
  return line
end

local function width_of(line)
  local n = 0
  for _, s in ipairs(line) do
    if type(s) == "table" and s[1] then n = n + bone.text.width(s[1]) end
  end
  return n
end

local function pad_to(line, width, hl)
  local n = width_of(line)
  if n < width then line[#line + 1] = { string.rep(" ", width - n), hl } end
  return line
end

local function append(line, spans)
  for _, s in ipairs(spans) do line[#line + 1] = s end
  return line
end

local function header(page, tw, now)
  local st, opts = page.st, page.opts
  local f = st.form or {}
  local name = (f.name or "") ~= "" and f.name or "your provider"
  local title, sub, tone = nil, nil, "SetupBrand"
  if st.step == "applying" then
    title, sub = "Setting things up", "Saving " .. name .. " and checking that it answers."
  elseif st.step == "done" and st.failed then
    title, sub, tone = "Not working yet", "bone could not talk to " .. name .. " yet; here is what happened.", "ErrorMsg"
  elseif st.step == "done" then
    title, sub = "You're all set", "bone is connected to " .. name .. ". Ask it anything."
  elseif st.step == "provider" then
    title = opts.first_run and "Welcome to bone" or "Choose a provider"
    sub = "Pick the model bone talks to. /setup brings this back to add or switch one any time."
  elseif st.step == "details" then
    title, sub = "Connect " .. ((f.name or "") ~= "" and f.name or "a provider"), "Check the details, then Continue."
  else
    title = "Add plugins"
    sub = st.packages_err and ("The catalog is not reachable (" .. st.packages_err .. "); /catalog later.")
      or not st.packages and "Loading the catalog…"
      or "Optional: the recommended plugins are checked; space changes one, /catalog has them all later."
  end
  local lines = {}
  for k = 1, 4 do lines[k] = append({ { "   " } }, MARK[k]) end
  append(lines[2], { { "   " }, { title, tone } })
  local subs = bone.text.wrap({ { sub, "Dim" } }, math.max(tw - 10, 10))
  for k = 1, math.min(#subs, 2) do append(append(lines[k + 2], { { "   " } }), subs[k]) end
  local animate = false
  local at = STEPS[st.step]
  if at then
    local right = {}
    for i, n in ipairs(STEP_NAMES) do
      if i > 1 then right[#right + 1] = { " ── ", "WinSeparator" } end
      right[#right + 1] = i < at and { "✓ " .. n, "Success" } or i == at and { "● " .. n, "SetupBrand" }
        or { "○ " .. n, "Dim" }
    end
    local room = tw - 7 - width_of(right)
    if room >= 2 then append(append(lines[1], { { string.rep(" ", room) } }), right) end
  elseif st.step == "done" and not st.failed and now - (st.done_at or 0) < 1600 then
    animate = true
    local age = now - st.done_at
    local frame, width = math.floor(age / 80), math.max(tw - 10, 10)
    local cells = {}
    for k = 1, 9 do
      local x = (k * 53 + frame * (k % 3 + 1)) % width + 1
      cells[x] = { ({ "✦", "✧", "·" })[(k + frame) % 3 + 1],
        age < 800 and (k % 2 == 0 and "SetupBrand" or "SetupSky") or "SetupSoft" }
    end
    local gap = 3
    for x = 1, width do
      if cells[x] then
        append(lines[1], { { string.rep(" ", gap) }, cells[x] })
        gap = 0
      else
        gap = gap + 1
      end
    end
  end
  lines[5] = { { "   " }, { string.rep("─", tw), "WinSeparator" } }
  lines[6] = ""
  table.insert(lines, 1, "")
  return lines, animate
end

local function ready_card(st, r, on, cw)
  local name, detail = M.row_parts(r)
  local status, tone = M.found_status(r.found)
  local loop = M.loop_parts(st, r)
  local edge = on and "SetupBrand" or "WinSeparator"
  local inner = cw - 4
  local rw = bone.text.width(status) + 2
  local loop_text = loop and (on and ("‹ " .. loop .. " ›") or loop) or nil
  local lw = loop_text and math.min(bone.text.width(loop_text) + 1, inner - 6) or 0
  local second = { { "│ ", edge }, { pad(detail, inner - lw), "Dim" } }
  if loop_text then second[#second + 1] = { pad(" " .. loop_text, lw), on and "SetupSky" or "Dim" } end
  second[#second + 1] = { " │", edge }
  return {
    { { "╭" .. string.rep("─", cw - 2) .. "╮", edge } },
    { { "│ ", edge }, { pad(name, math.max(inner - rw - 1, 1)), on and "SetupBrand" or "Normal" }, { " " },
      { "●", tone }, { " " .. status, on and "Normal" or "Dim" }, { " │", edge } },
    second,
    { { "╰" .. string.rep("─", cw - 2) .. "╯", edge } },
  }
end

local function reply_box(r, cw, streaming)
  local label = bone.text.truncate(" " .. r.who .. ((r.model or "") ~= "" and (" · " .. r.model) or "") .. " ", cw - 6)
  local out = { { { "╭─", "WinSeparator" }, { label, "SetupSoft" },
    { string.rep("─", math.max(cw - 3 - bone.text.width(label), 0)) .. "╮", "WinSeparator" } } }
  local spans = { { (r.text:gsub("%s+", " "):gsub("^ ", "")), "Normal" } }
  if streaming then spans[2] = { "▍", "SetupSky" } end
  local wrapped = bone.text.wrap(spans, cw - 4)
  if #wrapped == 0 then wrapped = { {} } end
  for k = 1, math.min(#wrapped, 4) do
    out[#out + 1] = append(pad_to(append({ { "│ ", "WinSeparator" } }, wrapped[k]), cw - 2), { { " │", "WinSeparator" } })
  end
  local foot = r.ms and (" replied in " .. M.took(r.ms) .. " ") or ""
  out[#out + 1] = { { "╰" .. string.rep("─", math.max(cw - 3 - bone.text.width(foot), 0)), "WinSeparator" },
    { foot, "Dim" }, { "─╯", "WinSeparator" } }
  return out
end

local function list_row(st, r, on, w, label_w)
  local body, quiet = on and "Selection" or "Normal", on and "Selection" or "Dim"
  local line = { { on and " › " or "   ", on and "SetupBrand" or nil } }
  local rest = w - 3 - label_w
  if r.preset or r.saved then
    local name, aside = M.row_parts(r)
    local loop = M.loop_parts(st, r)
    line[#line + 1] = { pad(name, label_w), body }
    if loop then
      line[#line + 1] = { pad(aside, math.max(rest - bone.text.width(loop) - 4, 1)), quiet }
      line[#line + 1] = { on and ("‹ " .. loop .. " ›") or ("  " .. loop), on and "Selection" or "SetupSky" }
    else
      line[#line + 1] = { bone.text.truncate(aside, math.max(rest, 1)), quiet }
    end
  elseif r.package then
    local picked = st.picked[r.package.name]
    line[#line + 1] = { "[", quiet }
    line[#line + 1] = { picked and "✓" or " ", on and body or "Success" }
    line[#line + 1] = { "] ", quiet }
    line[#line + 1] = { pad(r.label, label_w), body }
    line[#line + 1] = { bone.text.truncate(r.package.description or "", math.max(rest - 4, 1)), quiet }
  elseif r.action then
    line[#line + 1] = { r.label, on and body or "SetupBrand" }
  else
    local editing = on and st.edit
    local shown = editing and ((r.key == "key" and string.rep("•", #st.edit) or st.edit) .. (st.edit_all and "" or "▏"))
      or (r.value ~= "" and r.value or "(empty)")
    line[#line + 1] = { pad(r.label, label_w), quiet }
    line[#line + 1] = { bone.text.truncate(shown, math.max(rest, 1)),
      editing and st.edit_all and "TextSelection" or (r.value == "" and not editing) and quiet or body }
  end
  return on and pad_to(line, w, "Selection") or line
end

local function render(page, ctx)
  local st, rows = page.st, page.rows
  local full_w, full_h = math.max(ctx.width, 30), math.max(ctx.height or 24, 12)
  local w = math.min(full_w - 2, 100)
  local tw = w - 3
  local left = math.max(0, math.floor((full_w - w) / 2))
  local now = bone.now()
  local spin = SPIN[math.floor(now / 100) % #SPIN + 1]
  local out, animate = header(page, tw, now)
  local body, span, foot = {}, {}, {}
  local function emit(line, a, b)
    body[#body + 1] = line
    for _, item in ipairs({ a, b }) do
      local s = span[item]
      if s then s[2] = #body else span[item] = { #body, #body } end
    end
  end
  local function para(text, hl, max)
    local wrapped = bone.text.wrap({ { text, hl } }, tw)
    for i = 1, math.min(#wrapped, max) do emit(append({ { "   " } }, wrapped[i])) end
  end
  local function note(text, hl, max)
    local wrapped = bone.text.wrap({ { text, hl } }, tw)
    for i = 1, math.min(#wrapped, max) do foot[#foot + 1] = append({ { "   " } }, wrapped[i]) end
  end
  if st.step == "applying" or st.step == "done" then
    local ok = st.step == "done" and not st.failed
    for _, e in ipairs(st.log) do
      if not ok or e.state == "error" then
        local mark = e.state == "active" and { spin .. " ", "SetupSky" }
          or e.state == "error" and { "✗ ", "ErrorMsg" } or { "✓ ", "Success" }
        local hl = e.state == "active" and "Normal" or e.state == "error" and "ErrorMsg" or "Dim"
        local wrapped = bone.text.wrap({ { e.text, hl } }, tw, { first = { mark }, rest = { { "  " } } })
        for i = 1, math.min(#wrapped, e.state == "error" and 3 or 1) do emit(append({ { "   " } }, wrapped[i])) end
      end
    end
    if st.step == "applying" then
      animate = true
      if st.checking and st.reply then
        emit("")
        if st.reply.text == "" then
          local pos = math.floor(now / 60) % 28 - 4
          local line = { { "     " } }
          for x = 1, 20 do
            local hot = math.abs(x - pos) <= 1
            line[#line + 1] = { hot and "━" or "─", hot and "SetupSky" or "WinSeparator" }
          end
          line[#line + 1] = { "  waiting for " .. ((st.reply.model or "") ~= "" and st.reply.model or st.reply.who), "Dim" }
          emit(line)
        else
          for _, l in ipairs(reply_box(st.reply, math.min(tw, 72), true)) do emit(append({ { "   " } }, l)) end
        end
      end
    elseif st.failed then
      emit("")
      local said = M.server_said(st.failed, st.form)
      if said then para(said, "Dim", 3) end
      local next_step = M.next_step(st.failed, st.form)
      if next_step then para(next_step, "Normal", 3) end
    else
      if st.reply and st.reply.text ~= "" then
        for _, l in ipairs(reply_box(st.reply, math.min(tw, 72))) do emit(append({ { "   " } }, l)) end
        emit("")
      end
      for _, kv in ipairs(M.summary(st)) do
        emit({ { "   " }, { pad(kv[1], 11), "Dim" }, { bone.text.truncate(kv[2], math.max(tw - 11, 1)), "Normal" } })
      end
      emit("")
      emit({ { "   Try asking", "Dim" } })
      for i, prompt in ipairs(st.first_prompts) do
        local on = i == st.sel
        emit(pad_to({ { on and " › " or "   ", on and "SetupBrand" or nil },
          { bone.text.truncate(prompt, tw), on and "Selection" or "Normal" } }, on and w or 0, "Selection"), i)
      end
    end
  else
    local list = rows()
    st.sel = math.max(1, math.min(st.sel, math.max(#list, 1)))
    if st.step == "provider" and st.detecting then
      emit({ { "   " }, { spin .. " ", "SetupSky" }, { "looking for CLIs, API keys and servers on this machine…", "Dim" } })
      emit("")
      animate = true
    end
    local label_w = 0
    for _, r in ipairs(list) do
      local label = (r.preset or r.saved) and not r.found and M.row_parts(r) or r.package and r.label
        or r.value ~= nil and r.label
      if label then label_w = math.max(label_w, bone.text.width(label)) end
    end
    label_w = math.min(label_w + 3, math.floor(w * 0.45))
    local i = 1
    while i <= #list do
      local r = list[i]
      if r.group and (i == 1 or list[i - 1].group ~= r.group) then
        if i > 1 then emit("") end
        local label = r.group:sub(1, 1):upper() .. r.group:sub(2)
        emit({ { "   " }, { label, "Dim" },
          { " " .. string.rep("─", math.max(tw - bone.text.width(label) - 1, 0)), "WinSeparator" } }, i)
      end
      if r.found then
        local two = tw >= 64 and list[i + 1] and list[i + 1].found and true or false
        local cw = tw >= 64 and math.floor((tw - 2) / 2) or math.min(tw, 48)
        local a = ready_card(st, r, i == st.sel, cw)
        local b = two and ready_card(st, list[i + 1], i + 1 == st.sel, cw)
        for k = 1, #a do
          local line = append({ { "   " } }, a[k])
          if b then append(append(line, { { "  " } }), b[k]) end
          emit(line, i, b and i + 1 or nil)
        end
        i = i + (b and 2 or 1)
      else
        if r.action and i > 1 then emit("") end
        emit(list_row(st, r, i == st.sel, w, label_w), i)
        if r.action and i == 1 and #list > 1 then emit("") end
        i = i + 1
      end
    end
    local cur = list[st.sel]
    local text = st.note and st.note[1] or cur and cur.package and cur.package.description or cur and cur.hint
      or cur and M.loop_hint(st, cur)
    if text then note(text, st.note and st.note[2] and "ErrorMsg" or "Dim", 3) end
    if st.step == "provider" then
      for _, p in ipairs(st.broken or {}) do
        note("plugin " .. p.name .. " was not loaded: " .. M.plain_error(p.error), "ErrorMsg", 2)
      end
    end
  end
  foot[#foot + 1] = ""
  if st.step == "applying" or st.busy then
    foot[#foot + 1] = { { "   " }, { spin, "SetupSky" }, { " working…", "Dim" },
      st.checking and { " · esc skips the check", "Dim" } or nil }
    animate = true
  else
    foot[#foot + 1] = hint_line(page.hint())
  end
  local avail = math.max(full_h - #out - #foot - 1, 3)
  if st.scroll_step ~= st.step then st.scroll, st.scroll_step = 0, st.step end
  local top, s = st.scroll or 0, span[st.sel]
  if s then
    if s[1] - 1 < top then top = s[1] - 1 end
    if s[2] > top + avail then top = s[2] - avail end
  end
  top = math.max(0, math.min(top, math.max(#body - avail, 0)))
  st.scroll = top
  for k = top + 1, math.min(#body, top + avail) do out[#out + 1] = body[k] end
  while #out < full_h - #foot do out[#out + 1] = "" end
  append(out, foot)
  while #out > full_h do table.remove(out, #out - #foot) end
  if animate then bone.ui.refresh_in(80) end
  local margin = string.rep(" ", left)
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

function M.open(opts)
  opts = opts or {}
  M.brand_colors()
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
  local spec = view and view(page) or { lines = function(ctx) return render(page, ctx) end }
  if not spec.anchor then
    spec.anchor, spec.row, spec.col, spec.width, spec.height = "screen", 0, 0, FULL, FULL
  end
  spec.on_key = page.on_key
  id = bone.ui.popup(spec)
  paste_event = bone.on("paste", function(ev)
    if ev.context == "popup" then page.paste(ev.text or "") end
  end)
  return id
end

M.MARK, M.hint_line, M.pad_to, M.append = MARK, hint_line, pad_to, append

return M
