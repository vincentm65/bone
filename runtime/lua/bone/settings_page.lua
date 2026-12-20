local M = {}

M.last_tab = bone.plugin and bone.plugin.carried and bone.plugin.carried("bone.settings_tab") or nil
if bone.plugin and bone.plugin.carry then
  bone.plugin.carry("bone.settings_tab", function() return M.last_tab end)
end

local RANGES = {
  tool_preview_lines = { 0, 100, 1 },
  diff_preview_lines = { 0, 200, 1 },
  prompt_max_height = { 1, 40, 1 },
  timeoutlen = { 0, 5000, 50 },
}
local NO_MAX = 1000000000

local function range_of(row)
  local min = row.min or ((tonumber(row.default) or 0) < 0 and -NO_MAX) or 0
  return min, row.max or NO_MAX
end

local function number_error(row, value)
  local min, max = range_of(row)
  local whole = value and (row.type ~= "integer" or value % 1 == 0)
  if not whole or value < min or value > max then
    local what = whole and "" or (row.type == "integer" and "a whole number " or "a number ")
    return ("%s must be %sbetween %s and %s"):format(row.label, what, min, max)
  end
end

local function step_of(row)
  if row.step then return row.step end
  local d = math.abs(tonumber(row.default) or 0)
  if row.type ~= "integer" and d % 1 ~= 0 then return 0.1 end
  local step = 1
  while d >= step * 100 do step = step * 10 end
  return step
end

local function option_rows(scope, group, hide)
  local rows = {}
  local names = bone.o.names()
  table.sort(names)
  for _, name in ipairs(names) do
    local ok, info = pcall(bone.o.info, name)
    if ok and info and not (hide and hide(name)) then
      rows[#rows + 1] = {
        kind = "option",
        name = name,
        label = name:gsub("_", " "),
        type = info.type,
        choices = info.choices,
        value = info.value,
        default = info.default,
        desc = info.desc or "",
        path = scope .. "." .. name,
        group = group and group(name) or nil,
      }
      local range = scope == "tui" and RANGES[name]
      if range then
        local r = rows[#rows]
        r.type, r.min, r.max, r.step = "integer", range[1], range[2], range[3]
        r.desc = ("%s (%d–%d)"):format(r.desc, r.min, r.max)
      end
    end
  end
  if group then
    table.sort(rows, function(a, b)
      if a.group ~= b.group then return a.group < b.group end
      return a.name < b.name
    end)
  end
  return rows
end

local function field_rows(page)
  local rows = {}
  for _, f in ipairs(page.fields or {}) do
    if type(f.header) == "string" then
      rows[#rows + 1] = { kind = "header", label = f.header, desc = f.desc or "" }
    elseif type(f.key) == "string" then
      local path = page.name .. "." .. f.key
      local saved = bone.settings.get(path)
      local ftype = f.type or (f.choices and "string") or type(f.default)
      rows[#rows + 1] = {
        kind = "field",
        name = f.key,
        label = f.label or f.key:gsub("_", " "),
        type = ftype == "boolean" and "boolean" or ftype,
        choices = f.choices,
        value = saved == nil and f.default or saved,
        default = f.default,
        min = f.min,
        max = f.max,
        step = f.step,
        desc = f.desc or "",
        path = path,
        saved = saved ~= nil,
      }
    end
  end
  return rows
end

local function manifest_pages(titles, descs)
  local pages = {}
  local dir = bone.config_dir and (bone.config_dir .. "/plugins")
  for _, e in ipairs(dir and bone.fs.list(dir) or {}) do
    if e.type == "dir" and e.name:sub(1, 1) ~= "." then
      local f = io.open(dir .. "/" .. e.name .. "/manifest.json")
      if f then
        local text = f:read("*a")
        f:close()
        local ok, m = pcall(bone.json.decode, text)
        if ok and type(m) == "table" then
          titles[e.name] = require("bone.catalog").label({ name = e.name, title = m.title })
          local d = type(m.description) == "string" and m.description or (type(m.desc) == "string" and m.desc or nil)
          if d and d ~= "" then descs[e.name] = d end
          if type(m.settings) == "table" and #m.settings > 0 then
            pages[#pages + 1] = { name = e.name, title = titles[e.name], fields = m.settings }
          end
        end
      end
    end
  end
  return pages
end

local function tabs(titles, descs)
  local out = {
    { name = "general", title = "General" },
    { name = "providers", title = "Providers" },
    { name = "plugins", title = "Plugins" },
    { name = "tools", title = "Tools" },
    { name = "hooks", title = "Hooks" },
  }
  local fixed = #out
  local seen = {}
  local declared = {}
  for _, p in ipairs(bone._settings_pages or {}) do
    declared[#declared + 1] = p
  end
  for _, p in ipairs(manifest_pages(titles, descs)) do
    declared[#declared + 1] = p
  end
  table.sort(declared, function(a, b)
    return tostring(a.title):lower() < tostring(b.title):lower()
  end)
  for _, p in ipairs(declared) do
    if not seen[p.name] then
      seen[p.name] = true
      out[#out + 1] = { name = p.name, title = p.title, page = p, section = p.name == "compact" and 1 or 3 }
    end
  end
  return out, fixed
end

function M.new(want, opts)
  local gui = opts.scope == "gui"
  local function said(tui_text, gui_text)
    if gui then return gui_text end
    return tui_text
  end
  local function saved_text(label, value)
    if type(value) == "boolean" then
      value = value and "on" or "off"
    elseif type(value) == "table" then
      value = table.concat(value, ", ")
    elseif value == nil or value == "" then
      value = "none"
    end
    label = tostring(label)
    return "Saved · " .. label:sub(1, 1):upper() .. label:sub(2) .. " = " .. tostring(value)
  end
  local titles, descs = {}, {}
  local tab_list, fixed = tabs(titles, descs)
  local st = {
    tabs = tab_list,
    fixed = fixed,
    tab = 1,
    sel = 1,
    edit = nil,
    query = "",
    search = false,
    note = nil,
    providers = nil,
    prov = nil,
    keys = {},
    ask = nil,
    core_plugins = nil,
    tools = nil,
    hooks = nil,
  }
  local open_at = want
  if not gui and (not want or want == "") then open_at = M.last_tab end
  if open_at and open_at ~= "" then
    for i, t in ipairs(st.tabs) do
      if t.name == open_at or t.title:lower() == open_at:lower() then
        st.tab = i
      end
    end
  end
  local function redraw()
    opts.changed()
  end

  local save_provider_field
  local function load_providers()
    bone.model.list(function(list, err)
      st.providers = list or {}; if want == "providers" and not st.prov then for i, p in ipairs(st.providers) do if p.current then st.sel = i; break end end end
      if err then
        st.note = { "cannot list providers: " .. tostring(err), "ErrorMsg" }
      end
      redraw()
    end)
    bone.request("secrets/list", {}, function(names)
      st.keys = {}
      for _, n in ipairs(names or {}) do
        st.keys[n] = true
      end
      redraw()
    end)
  end

  local function provider_info(name)
    for _, p in ipairs(st.providers or {}) do
      if p.name == name then
        return p
      end
    end
  end

  local EFFORTS = { "default", "low", "medium", "high", "xhigh", "max", "none" }
  local APIS = { "auto", "completions", "responses", "anthropic" }

  local function provider_rows()
    local pv = st.prov
    if pv.new then
      local d = pv.draft
      return {
        { kind = "pfield", key = "name", label = "Name", type = "string", value = d.name, desc = "letters, digits, _ and -" },
        { kind = "pfield", key = "base_url", label = "URL", type = "string", value = d.base_url, desc = "the OpenAI-compatible endpoint, ending in /v1" },
        { kind = "pfield", key = "model", label = "Model", type = "string", value = d.model, desc = "the model name the server knows" },
        { kind = "pfield", key = "type", label = "Type", type = "string", value = d.type, desc = "a Lua provider type (from a plugin); empty: OpenAI-compatible" },
        { kind = "pfield", key = "key", label = "API key", type = "secret", value = d.key, desc = "saved in ~/.bone/secrets.json, readable only by you" },
        { kind = "pfield", key = "api_key_env", label = "Key variable", type = "string", value = d.api_key_env, desc = "or an environment variable that holds the key" },
        { kind = "paction", action = "save", label = "Save" },
      }
    end
    local p = provider_info(pv.name) or {}
    local base = "providers." .. pv.name
    local function changed(key)
      return not p.added and bone.settings.get(base .. "." .. key) ~= nil
    end
    local env = bone.settings.get(base .. ".api_key_env") or ""
    local key_text = st.keys[pv.name] and "saved" or (env ~= "" and ("from $" .. env)) or (p.has_key and "set in core.lua") or "none"
    local out = {
      { kind = "pfield", key = "model", label = "Model", type = "string", value = p.model, changed = changed("model") },
      { kind = "pfield", key = "models", label = "Models", type = "string", value = table.concat(p.models or {}, ", "),
        changed = changed("models"), desc = "the models /model and " .. require("bone.keylabel").for_action("next_model") .. " switch between, by commas; empty: core.lua's" },
      { kind = "pfield", key = "base_url", label = "URL", type = "string", value = p.base_url, changed = changed("base_url") },
      { kind = "pfield", key = "type", label = "Type", type = "string", value = p.type or "", changed = changed("type"),
        desc = "a Lua provider type (from a plugin); empty: OpenAI-compatible" },
      { kind = "pfield", key = "reasoning_effort", label = "Reasoning effort", type = "choice", choices = EFFORTS,
        value = p.reasoning_effort or "default", changed = changed("reasoning_effort"),
        desc = "default sends nothing (the provider chooses)" },
      { kind = "pfield", key = "supports_images", label = "Accept images", type = "boolean", value = p.supports_images ~= false,
        changed = changed("supports_images"), desc = "allow screenshots for a vision-enabled model; disable for text-only models" },
      { kind = "pfield", key = "stream_usage", label = "Stream usage", type = "boolean", value = p.stream_usage ~= false,
        changed = changed("stream_usage"), desc = "ask for token usage while streaming (some servers refuse it)" },
      { kind = "pfield", key = "key", label = "API key", type = "secret", value = key_text,
        desc = "enter types a new key (saved in ~/.bone/secrets.json, readable only by you); empty removes the saved one" },
      { kind = "pfield", key = "api_key_env", label = "Key variable", type = "string", value = env,
        desc = "an environment variable that holds the key" },
      { kind = "pfield", key = "replay_reasoning", label = "Replay reasoning", type = "choice", choices = { "auto", "on", "off" },
        value = p.replay_reasoning == nil and "auto" or (p.replay_reasoning and "on" or "off"), changed = changed("replay_reasoning"),
        desc = "send reasoning back with past messages; auto does once the server streams some" },
      { kind = "pfield", key = "api", label = "API", type = "choice", choices = APIS,
        value = p.api_auto and "auto" or p.api or "completions", changed = changed("api"),
        desc = (p.api_auto and ("auto picks " .. (p.api or "completions") .. " for this URL; ") or "")
          .. "set it for a gateway that forwards /responses or /messages" },
      { kind = "pfield", key = "compact_limit", label = "Compaction limit", type = "integer", value = p.compact_limit,
        changed = changed("compact_limit"), desc = "tokens before proactive compaction; unset: global compact.limit; 0: disabled (overflow retry unchanged)" },
    }
    if not p.current then
      out[#out + 1] = { kind = "paction", action = "use", label = "Use this provider" }
    end
    if p.added then
      out[#out + 1] = { kind = "paction", action = "delete", label = "Delete this provider" }
    elseif bone.settings.get(base) ~= nil then
      out[#out + 1] = { kind = "paction", action = "undo", label = "Undo changes (back to core.lua)" }
    end
    return out
  end

  local function load_plugins()
    bone.request("plugin/list", {}, function(list)
      st.core_plugins = list or {}
      redraw()
    end)
  end

  local function load_tools()
    bone.request("lua/call", { name = "tool/list" }, function(list)
      st.tools = type(list) == "table" and list or {}
      redraw()
    end)
  end

  local function load_hooks()
    bone.request("lua/call", { name = "hook/list" }, function(list)
      st.hooks = type(list) == "table" and list or {}
      redraw()
    end)
  end

  local function hook_rows()
    local rows, point = {}, nil
    for _, h in ipairs(st.hooks or {}) do
      if h.point ~= point then
        point = h.point
        rows[#rows + 1] = { kind = "header", label = point, desc = "" }
      end
      rows[#rows + 1] = { kind = "hook", name = h.point, label = h.where or "?", priority = h.priority or 0, desc = "" }
    end
    return rows
  end

  local function saved_list(path)
    local saved = bone.settings.get(path)
    return type(saved) == "table" and saved or {}
  end

  local function tool_rows()
    local rows, off = {}, {}
    for _, n in ipairs(saved_list("tools.disabled")) do
      off[n] = true
    end
    for _, t in ipairs(st.tools or {}) do
      rows[#rows + 1] = { kind = "tool", name = t.name, label = t.name, desc = t.description or "", on = not off[t.name] }
    end
    table.sort(rows, function(a, b)
      return a.name < b.name
    end)
    return rows
  end

  local function plugin_rows()
    local rows, by = {}, {}
    local off = {}
    for _, n in ipairs(saved_list("plugins.disabled")) do
      off[n] = true
    end
    local function add(name)
      if not by[name] then
        by[name] = { kind = "plugin", name = name, label = titles[name] or name, desc = descs[name] or "", tui = false, core = false }
        rows[#rows + 1] = by[name]
      end
      return by[name]
    end
    for _, p in ipairs(bone.plugin.list()) do
      local r = add(p.name)
      r.tui, r.tui_loaded, r.error = true, p.loaded, p.error
    end
    for _, p in ipairs(st.core_plugins or {}) do
      if p.core then
        local r = add(p.name)
        r.core, r.core_loaded = true, p.loaded
      end
    end
    for i, t in ipairs(st.tabs) do
      if t.section == 3 then
        local r = add(t.name)
        r.label, r.page = t.title, i
        if r.desc == "" and type(t.page.desc) == "string" then r.desc = t.page.desc end
        r.kind = (r.tui or r.core) and "plugin" or "page"
      end
    end
    for _, r in ipairs(rows) do
      r.on = not off[r.name]
    end
    table.sort(rows, function(a, b)
      return a.name < b.name
    end)
    return rows
  end

  local function seek(list, from, dir)
    local i = math.max(1, math.min(from, math.max(#list, 1)))
    while list[i] and list[i].kind == "header" do i = i + dir end
    if not list[i] then
      i = math.max(1, math.min(from, math.max(#list, 1)))
      while list[i] and list[i].kind == "header" do i = i - dir end
    end
    return list[i] and i or 1
  end

  local function normalized(list)
    if (list[st.sel] or {}).kind == "header" then
      st.sel = seek(list, st.sel, 1)
    end
    return list
  end

  local function all_rows()
    local t = st.tabs[st.tab]
    if t.name == "general" then
      local out = option_rows(opts.scope, opts.group, opts.hide)
      for i, page in ipairs(st.tabs) do
        if page.section == 1 then
          out[#out + 1] = { kind = "page", label = page.title, page = i }
        end
      end
      return out
    elseif t.name == "providers" then
      if st.prov then
        return provider_rows()
      end
      local out = {}
      for _, p in ipairs(st.providers or {}) do
        out[#out + 1] = {
          kind = "provider", name = p.name, label = p.name, model = p.model, url = p.base_url,
          current = p.current, added = p.added,
          desc = p.added and "added in /config (or /setup)" or "from core.lua or a plugin",
        }
      end
      if gui then
        out[#out + 1] = { kind = "new", label = "+ New provider" }
      end
      return out
    elseif t.name == "plugins" then
      return plugin_rows()
    elseif t.name == "tools" then
      return tool_rows()
    elseif t.name == "hooks" then
      return hook_rows()
    end
    return field_rows(t.page)
  end

  local function haystack(r)
    local parts = {}
    for _, k in ipairs({ "label", "name", "desc", "model", "url", "path" }) do
      if type(r[k]) == "string" then parts[#parts + 1] = r[k] end
    end
    if r.value ~= nil and type(r.value) ~= "table" and r.type ~= "secret" then parts[#parts + 1] = tostring(r.value) end
    return table.concat(parts, " "):lower()
  end

  local function rows()
    local at = st.tabs[st.tab]
    M.last_tab = st.tabs[at.section or st.tab].name
    local where = st.tab .. ":" .. (st.prov and (st.prov.name or "+") or "")
    if st.search_where ~= where then
      st.query, st.search, st.search_where = "", false, where
    end
    local list = all_rows()
    if st.query == "" then return normalized(list) end
    local out = {}
    for _, r in ipairs(list) do
      local text, match = haystack(r), r.kind ~= "new"
      for word in st.query:lower():gmatch("%S+") do
        if not text:find(word, 1, true) then match = false break end
      end
      if match then out[#out + 1] = r end
    end
    return normalized(out)
  end

  local function saved_note(err, ok_text, meta)
    if err then
      st.note = { tostring(err), "ErrorMsg" }
    else
      local note = { ok_text, "Dim" }
      if meta then
        for k, v in pairs(meta) do note[k] = v end
      end
      st.note = note
    end
    redraw()
  end

  local function save(row, value)
    if row.kind == "option" then
      local ok, e = pcall(function()
        bone.o[row.name] = value
      end)
      if not ok then
        st.note = { tostring(e):gsub("^.-: ", ""), "ErrorMsg" }
        return
      end
    end
    bone.settings.set(row.path, value, function(_, err)
      saved_note(err, said(saved_text(row.label, value), "saved " .. row.path), { action = "saved", row = row })
    end)
  end

  local function reset(row)
    if row.kind == "option" and row.default ~= nil then
      pcall(function()
        bone.o[row.name] = row.default
      end)
    end
    bone.settings.reset(row.path, function(_, err)
      saved_note(err, said(saved_text(row.label, row.default) .. " (default)", "reset " .. row.path),
        { action = "reset", row = row })
    end)
  end

  local function toggle_tool(row)
    local list = {}
    for _, n in ipairs(saved_list("tools.disabled")) do
      if n ~= row.name then
        list[#list + 1] = n
      end
    end
    if row.on then
      list[#list + 1] = row.name
    end
    table.sort(list)
    local action = row.on and "off" or "on"
    local function after(_, err)
      if err then
        return saved_note(err)
      end
      bone.request("core/reload", {}, function(_, e)
        load_tools()
        saved_note(e, row.name .. " " .. action, { action = action, row = row })
      end)
    end
    if #list > 0 then
      bone.settings.set("tools.disabled", list, after)
    else
      bone.settings.reset("tools.disabled", after)
    end
  end

  local function toggle_plugin(row)
    local list = {}
    for _, n in ipairs(saved_list("plugins.disabled")) do
      if n ~= row.name then
        list[#list + 1] = n
      end
    end
    local turning_on = not row.on
    if not turning_on then
      list[#list + 1] = row.name
    end
    table.sort(list)
    local function after(_, err)
      if err then
        return saved_note(err)
      end
      local tui_err, loaded = nil, false
      for _, p in ipairs(row.tui and bone.plugin.list() or {}) do
        loaded = loaded or (p.name == row.name and p.loaded)
      end
      if row.tui and turning_on ~= loaded then
        local ok, e = pcall(turning_on and bone.plugin.load or bone.plugin.unload, row.name)
        tui_err = not ok and e or nil
        for _, p in ipairs(bone.plugin.list()) do
          if turning_on and p.name == row.name then tui_err = tui_err or p.error end
        end
      end
      local meta = { action = turning_on and "on" or "off", row = row }
      local done_text = said(row.label, row.name) .. (turning_on and " on" or " off")
      if row.core then
        bone.request(turning_on and "plugin/load" or "plugin/unload", { name = row.name }, function(_, e)
          load_plugins()
          saved_note(e or tui_err, done_text, meta)
        end)
      else
        saved_note(tui_err, done_text, meta)
      end
    end
    if #list > 0 then
      bone.settings.set("plugins.disabled", list, after)
    else
      bone.settings.reset("plugins.disabled", after)
    end
  end

  function save_provider_field(row, value)
    if row.key == "compact_limit" and value ~= "" then
      local s = tostring(value)
      value = s:match("^%-?%d+$") and tonumber(s) or nil
      local bad = number_error(row, value)
      if bad then return saved_note(bad) end
    end
    local pv = st.prov
    if pv.new then
      pv.draft[row.key] = value
      return redraw()
    end
    local name = pv.name
    if row.key == "key" then
      local key = value ~= "" and value or nil
      return bone.request("secrets/set", { provider = name, key = key }, function(_, err)
        load_providers()
        saved_note(err, said(saved_text("API key", value ~= "" and "saved" or "none"),
          value ~= "" and ("saved the key for " .. name) or ("removed the saved key for " .. name)))
      end)
    end
    local path = "providers." .. name .. "." .. row.key
    local shown
    local function after(_, err)
      load_providers()
      saved_note(err, said(saved_text(row.label, shown), "saved " .. row.label:lower()), { action = "saved", row = row })
    end
    if row.key == "models" then
      local list = {}
      for m in tostring(value):gmatch("[^,%s]+") do list[#list + 1] = m end
      value = #list > 0 and list or ""
    end
    if row.choices and (value == "on" or value == "off") then
      value = value == "on"
    end
    shown = (value == "" and "default") or value
    if value == "" or row.choices and (value == "default" or value == "auto") then
      bone.settings.reset(path, after)
    else
      bone.settings.set(path, value, after)
    end
  end

  local function next_choice(row)
    local i = 1
    for k, c in ipairs(row.choices) do
      if c == row.value then i = k end
    end
    return row.choices[i % #row.choices + 1]
  end

  local function use_provider(name, stay, anyway)
    local p = provider_info(name)
    if not gui and not anyway and p and not p.current and require("bone.models").missing_key(p) then
      st.ask = { text = name .. " has no API key", enter = "switch anyway", action = function()
        use_provider(name, stay, true)
      end }
      return
    end
    bone.settings.set("provider", name, function(_, err)
      load_providers()
      saved_note(err, said(saved_text("Provider", name), "using " .. name))
      if not err and not stay and want == "providers" then
        opts.close()
      end
    end)
  end

  local function activate(row, space)
    if not row then
      return
    end
    if row.kind == "provider" or row.kind == "new" then
      if space then
        return
      end
      if row.kind == "provider" then
        return use_provider(row.name)
      end
      local blank = { name = "", base_url = "", model = "", type = "", key = "", api_key_env = "" }
      st.prov, st.sel = row.kind == "new" and { new = true, draft = blank } or { name = row.name }, 1
    elseif row.kind == "paction" then
      if space then
        return
      end
      local name = st.prov.name
      if row.action == "save" then
        local d = st.prov.draft
        if not d.name:match("^[%w_%-]+$") then
          return saved_note("the name is letters, digits, _ and -")
        elseif provider_info(d.name) then
          return saved_note("there is already a provider " .. d.name)
        elseif d.model == "" or (d.base_url == "" and d.type == "") then
          return saved_note("a provider needs a model and a URL (or a type)")
        end
        local spec = { model = d.model }
        for _, k in ipairs({ "base_url", "type", "api_key_env" }) do
          if d[k] ~= "" then
            spec[k] = d[k]
          end
        end
        bone.settings.set("providers." .. d.name, spec, function(_, err)
          if err then
            return saved_note(err)
          end
          local function done()
            st.prov = { name = d.name }
            st.sel = 1
            load_providers()
            saved_note(nil, "added " .. d.name)
          end
          if d.key ~= "" then
            bone.request("secrets/set", { provider = d.name, key = d.key }, function(_, kerr)
              if kerr then
                return saved_note("added, but the key was not saved: " .. tostring(kerr))
              end
              done()
            end)
          else
            done()
          end
        end)
      elseif row.action == "use" then
        use_provider(name, true)
      elseif row.action == "undo" then
        st.ask = { text = "undo your changes to " .. name .. "? (back to core.lua)", action = function()
          bone.settings.reset("providers." .. name, function(_, err)
            load_providers()
            saved_note(err, name .. " is as core.lua has it")
          end)
        end }
      elseif row.action == "delete" then
        st.ask = { text = "delete " .. name .. " and its saved key?", action = function()
          bone.settings.reset("providers." .. name, function(_, err)
            if err then
              return saved_note(err)
            end
            bone.request("secrets/set", { provider = name, key = nil }, function()
              st.prov, st.sel = nil, 1
              load_providers()
              saved_note(nil, "deleted " .. name)
            end)
          end)
        end }
      end
    elseif row.kind == "pfield" then
      if row.type == "boolean" then
        return save_provider_field(row, not row.value)
      elseif row.type == "choice" then
        return save_provider_field(row, next_choice(row))
      elseif not space then
        st.edit = (row.type == "secret" and "") or (row.value == nil and "" or tostring(row.value))
      end
    elseif row.kind == "tool" or row.kind == "hook" then
      if space and row.kind == "tool" then
        toggle_tool(row)
      end
    elseif row.kind == "plugin" or row.kind == "page" then
      if space and row.kind == "plugin" then
        toggle_plugin(row)
      elseif not space and row.page then
        st.tab, st.sel = row.page, 1
      end
    elseif row.type == "boolean" then
      save(row, not row.value)
    elseif row.choices and #row.choices > 0 then
      save(row, next_choice(row))
    elseif not space then
      st.edit = row.value == nil and "" or tostring(row.value)
    end
  end

  local function is_numeric(row)
    return row and (row.type == "integer" or row.type == "number")
  end

  local function allow_edit_key(row, cur, k)
    if not is_numeric(row) then return true end
    if k == "backspace" or k == "delete" or k == "left" or k == "right" or k == "home" or k == "end" or k == "ctrl+u" then return true end
    if k == "-" then return true end
    if row.type == "integer" then return k:match("^%d$") ~= nil end
    if k:match("^%d$") then return true end
    if k == "." then return not cur:find(".", 1, true) end
    return false
  end

  local function finish_edit(row)
    local text = st.edit
    st.edit = nil
    local value = text
    if row.kind == "pfield" then
      return save_provider_field(row, text)
    end
    if row.type == "integer" or row.type == "number" then
      value = text:match("^%-?%d*%.?%d*$") and tonumber(text) or nil
      local bad = number_error(row, value)
      if bad then
        st.note = { bad, "ErrorMsg" }
        return
      end
      local range = opts.range and opts.range(row)
      if range then
        if range.min ~= nil and value < range.min then value = range.min end
        if range.max ~= nil and value > range.max then value = range.max end
      end
    end
    save(row, value)
  end

  local function switch_tab(by)
    st.tab = (st.tab - 1 + by) % st.fixed + 1
    st.sel, st.note, st.edit = 1, nil, nil
    if st.tabs[st.tab].name == "hooks" then load_hooks() end
  end

  local function on_key(k)
    local list = rows()
    local row = list[st.sel]
    if st.edit then
      if k == "enter" then
        finish_edit(row)
      elseif k == "esc" then
        st.edit = nil
      elseif allow_edit_key(row, st.edit, k) then
        st.edit = bone.text.edit(st.edit, k) or st.edit
      end
      return true
    end
    if st.ask then
      if k == (st.ask.enter and "enter" or "y") then
        local action = st.ask.action
        st.ask = nil
        action()
      elseif (k == "n" and not st.ask.enter) or k == "esc" then
        st.ask = nil
      end
      return true
    end
    st.note = nil
    if st.search then
      if k == "esc" then
        st.query, st.search, st.sel = "", false, 1
        return true
      elseif k == "enter" then
        st.search = false
        activate(row, false)
        return true
      elseif k ~= "up" and k ~= "down" and k ~= "pageup" and k ~= "pagedown" and k ~= "wheelup" and k ~= "wheeldown"
        and k ~= "home" and k ~= "end" then
        local q = bone.text.edit(st.query, k)
        if q then st.query, st.sel = q, 1 end
        return true
      end
    elseif k == "/" then
      st.search, st.sel = true, 1
      return true
    elseif k == "esc" and st.query ~= "" then
      st.query, st.sel = "", 1
      return true
    end
    if st.tab > st.fixed and (k == "esc" or k == "q") then
      local page = st.tab
      st.tab = st.tabs[page].section
      for i, r in ipairs(rows()) do
        if r.page == page then
          st.sel = i
        end
      end
    elseif st.prov and (k == "esc" or k == "q") then
      st.prov, st.sel = nil, 1
    elseif k == "esc" or k == "ctrl+c" or k == "q" then
      opts.close()
    elseif k == "up" or k == "wheelup" or k == "k" then
      st.sel = seek(list, st.sel - 1, -1)
    elseif k == "down" or k == "wheeldown" or k == "j" then
      st.sel = seek(list, st.sel + 1, 1)
    elseif k == "pageup" then
      st.sel = seek(list, st.sel - 10, -1)
    elseif k == "pagedown" then
      st.sel = seek(list, st.sel + 10, 1)
    elseif k == "home" then
      st.sel = seek(list, 1, 1)
    elseif k == "end" then
      st.sel = seek(list, #list, -1)
    elseif not gui and (k == "-" or k == "+" or k == "=") and is_numeric(row) and row.kind ~= "pfield" then
      local min, max = range_of(row)
      local value = (tonumber(row.value) or 0) + (k == "-" and -1 or 1) * step_of(row)
      save(row, math.max(min, math.min(max, value)))
    elseif (k == "tab" or k == "right") and not st.prov and st.tab <= st.fixed then
      switch_tab(1)
    elseif (k == "shift+tab" or k == "backtab" or k == "left") and not st.prov and st.tab <= st.fixed then
      switch_tab(-1)
    elseif k == "enter" then
      activate(row, false)
    elseif k == "space" then
      activate(row, true)
    elseif k == "r" and row and row.kind == "pfield" and st.prov and not st.prov.new then
      save_provider_field(row, "")
    elseif k == "r" and row and row.path then
      reset(row)
    elseif k == "e" and row and row.kind == "provider" then
      st.prov, st.sel = { name = row.name }, 1
    elseif k == "a" and st.tabs[st.tab].name == "providers" and not st.prov then
      activate({ kind = "new" })
    elseif k == "d" and row and row.kind == "provider" then
      if not row.added then
        st.note = { row.name .. " is defined in core.lua or by a plugin; e edits it; remove it in core.lua or unload its plugin with /plugins", "ErrorMsg" }
      else
        local name = row.name
        st.ask = { text = "delete " .. name .. " and its saved key?", action = function()
          bone.settings.reset("providers." .. name, function(_, err)
            if err then
              return saved_note(err)
            end
            bone.request("secrets/set", { provider = name }, function()
              load_providers()
              saved_note(nil, "deleted " .. name)
            end)
          end)
        end }
      end
    else
      return true
    end
    return true
  end

  load_providers()
  load_plugins()
  load_tools()
  load_hooks()
  return {
    st = st,
    rows = rows,
    on_key = on_key,
    activate = activate,
    edit_provider = function(name)
      st.prov, st.sel = { name = name }, 1
    end,
    set = function(row, value)
      if row.kind == "pfield" then
        save_provider_field(row, value)
      else
        save(row, value)
      end
    end,
    switch_tab = switch_tab,
    paste = function(text)
      if st.edit then
        local row = rows()[st.sel]
        local clean = (text or ""):gsub("[\r\n]", "")
        if is_numeric(row) then
          local minus = st.edit == "" and clean:match("^%s*%-") and "-" or ""
          if row.type == "integer" then
            clean = clean:gsub("%D", "")
          else
            local has_dot = st.edit:find(".", 1, true) ~= nil
            local out = {}
            for ch in clean:gmatch(".") do
              if ch:match("%d") then
                out[#out + 1] = ch
              elseif ch == "." and not has_dot then
                out[#out + 1] = ch
                has_dot = true
              end
            end
            clean = table.concat(out)
          end
          clean = minus .. clean
        end
        st.edit = st.edit .. clean
        redraw()
        return true
      elseif st.search then
        st.query, st.sel = st.query .. (text or ""):gsub("[\r\n]", " "), 1
        redraw()
        return true
      end
      return false
    end,
  }
end

return M
