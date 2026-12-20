local M = {}

local last
local gen = 0
local pending

local function index(list, value)
  for i, v in ipairs(list or {}) do
    if v == value then return i end
  end
end

local function current(providers)
  for _, p in ipairs(providers or {}) do
    if p.current then return p end
  end
end

local function default_list(cb)
  bone.request("model/list", {}, function(all, err)
    if err then return bone.notify("cannot list models: " .. tostring(err), "error") end
    cb(all or {})
  end)
end

function M.label(provider, model)
  return (not provider or provider == model) and model or (provider .. " · " .. model)
end

local function is_gui()
  return require("bone.keylabel").is_gui()
end

function M.missing_key(p)
  if not p or p.has_key or (p.type and p.type ~= "") then return false end
  local url = p.base_url or ""
  return not (url:find("://localhost") or url:find("://127%.") or url:find("://%[::1%]") or url:find("://0%.0%.0%.0"))
end

local function list(cb)
  bone.model.list(function(providers, err)
    if err then return bone.notify("cannot list models: " .. tostring(err), "error") end
    table.sort(providers, function(a, b)
      if a.current ~= b.current then return a.current end
      return a.name < b.name
    end)
    gen = gen + 1; last = providers
    cb(providers)
  end)
end

for _, event in ipairs({ "chat/shown", "settings/changed", "session/changed", "core/reloaded" }) do
  bone.on(event, function(ev)
    local p = ev and ev.path
    if not p or p == "" or p == "provider" or tostring(p):match("^providers%.") then
      gen = gen + 1; local g = gen; last = nil
      bone.model.list(function(r) if g == gen then last = r end end)
    end
  end)
end

function M.use(provider, model)
  local mine = { session_id = (bone.chat.session() or {}).session_id, model = model }
  pending = mine
  bone.request("model/use", { session_id = mine.session_id, provider = provider, model = model }, function(all, err)
    if pending == mine then pending = nil end
    last = nil
    local name = M.label((all or {}).provider or provider, model)
    bone.notify(err and ("cannot switch the model: " .. tostring(err))
      or (all or {}).session_only and ("model: " .. name .. " (this agent only)")
      or ((is_gui() and "model: " or "Saved · Model = ") .. name), err and "error" or nil)
  end)
end

function M.cycle(step)
  local sid = (bone.chat.session() or {}).session_id
  list(function(providers)
    local p = (bone.chat.session() or {}).session_id == sid and current(providers)
    if not p then return end
    if #p.models < 2 then return bone.notify(p.name .. " has one model; /model adds another") end
    local going = pending and pending.session_id == sid and pending.model
    local at = index(p.models, going) or index(p.models, p.model)
    M.use(p.name, p.models[(at - 1 + step) % #p.models + 1])
  end)
end

function M.remove(model, provider, done)
  list(function(providers)
    local here = current(providers)
    if not here then return end
    local name = provider or here.name
    if name == here.name and model == here.model then
      return bone.notify(model .. " is in use; switch to another first", "error")
    end
    default_list(function(all)
      local p
      for _, q in ipairs(all) do if q.name == name then p = q end end
      if not p then return end
      if model == p.model then
        return bone.notify(model .. " is " .. p.name .. "'s default model; make another the default first"
          .. " (/model in a main chat, or /config)", "error")
      end
      if not index(p.models, model) then return bone.notify(p.name .. " has no model " .. model, "error") end
      local rest = {}
      for _, m in ipairs(p.models) do
        if m ~= model then rest[#rest + 1] = m end
      end
      bone.settings.set("providers." .. p.name .. ".models", rest, function(_, err)
        last = nil
        bone.notify(err and ("cannot save: " .. tostring(err)) or ("removed " .. model), err and "error" or nil)
        if done and not err then done() end
      end)
    end)
  end)
end

local function footer_for(width)
  for _, hint in ipairs({
    "type to filter or name a model to add · enter switch · del remove · esc close",
    "type to filter or add · enter switch · del remove · esc close",
    "enter switch · del remove · esc close",
  }) do
    if bone.text.width(hint) <= width then return hint end
  end
  return "esc close"
end

local function select_in_chat(opts, question)
  if is_gui() then return bone.ui.select({}, opts) end
  local page, asking
  local view, popup = bone.ui.windows.select, bone.ui.popup
  bone.ui.windows.select = function(p)
    page = p
    return view and view(p)
  end
  bone.ui.popup = function(spec)
    local lines, on_key = spec.lines, spec.on_key
    spec.anchor = "chat"
    spec.lines = lines and function(ctx)
      local w = math.max(math.min(opts.width or 100, ctx.width - 4), 10)
      if asking then
        local body = bone.text.wrap({ { asking.text, "WarningMsg" } }, w - 4)
        return bone.ui.box(body, { title = opts.prompt, width = w })
      end
      opts.footer = footer_for(w - 4)
      return lines(ctx)
    end
    spec.on_key = function(k)
      if asking then
        if k == "enter" then
          local match = asking.match
          asking = nil
          page.finish(match)
        elseif k == "esc" or k == "ctrl+c" then
          asking = nil
        end
        return true
      end
      local matches = page.matches()
      if k == "home" then
        page.st.sel = 1
      elseif k == "end" then
        page.st.sel = math.max(#matches, 1)
      else
        local match = k == "enter" and matches[page.st.sel]
        local text = match and question(match)
        if not text then return on_key(k) end
        asking = { text = text, match = match }
      end
      return true
    end
    return popup(spec)
  end
  local ok, picker = pcall(bone.ui.select, {}, opts)
  bone.ui.windows.select, bone.ui.popup = view, popup
  if not ok then error(picker, 0) end
  return picker
end

function M.pick()
  local here, base, picker
  local by_name, defaults = {}, {}
  local function trim(s) return (s:gsub("^%s+", ""):gsub("%s+$", "")) end
  local function fill()
    default_list(function(all)
      defaults = {}
      for _, p in ipairs(all) do defaults[p.name] = p end
      list(function(providers)
        here = current(providers)
        base = here and defaults[here.name]
        local items = {}
        for _, p in ipairs(providers) do
          by_name[p.name] = p
          for _, m in ipairs(p.models) do
            local on = p.current and m == p.model
            items[#items + 1] = { provider = p.name, model = m, current = on,
              text = (on and "● " or "  ") .. (p.current and m or M.label(p.name, m)),
              section = p.current and p.name or "Other providers" }
          end
        end
        items[#items + 1] = { edit = true, text = "  Edit providers…", section = #providers > 1 and "Other providers" or nil }
        picker:set_items(items)
      end)
    end)
  end
  picker = select_in_chat({
    prompt = "Model",
    loading = true,
    format = function(it) return it.text end,
    section = function(it) return it.section end,
    create = function(query)
      query = trim(query)
      if here and base and query ~= "" and not index(base.models, query) then
        return "+ add " .. query, here.name
      end
    end,
    on_create = function(query)
      local name, model = here.name, trim(query)
      local models = { unpack(base.models) }
      if not index(models, model) then models[#models + 1] = model end
      bone.settings.set("providers." .. name .. ".models", models, function(_, err)
        if err then return bone.notify("cannot save: " .. tostring(err), "error") end
        M.use(name, model)
      end)
    end,
    on_choice = function(it)
      if it and it.edit then return require("bone.config").open("providers") end
      if it and not it.current then M.use(it.provider, it.model) end
    end,
    on_delete = function(it)
      if it.provider then M.remove(it.model, it.provider, fill) end
    end,
    footer = "type to filter or name a model to add · enter switch · del remove · esc close",
  }, function(match)
    if match.create then
      return trim(match.create) .. " is not in the provider's list · enter add anyway · esc back"
    end
    local it = match.item
    if it.provider and not it.current and M.missing_key(by_name[it.provider]) and it.provider ~= (here or {}).name then
      return it.provider .. " has no API key · enter switch anyway · esc cancel"
    end
  end)
  fill()
end

function M.complete(token)
  if not last then list(function() end) end
  local p, out = current(last), {}
  for _, m in ipairs(p and p.models or {}) do
    if m:sub(1, #token) == token then
      out[#out + 1] = { value = m, desc = m == p.model and "in use" or nil }
    end
  end
  return out
end

return M
