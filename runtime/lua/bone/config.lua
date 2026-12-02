-- /config for the TUI: General, Providers and Plugins, with settings detail
-- pages, as a pane resting on the prompt. The page's state and actions are
-- bone.settings_page (options saved as tui.<name>); this draws it.
--
-- require("bone.config").open(tab) opens a section or detail page by name or
-- title ("providers", "web_search").

local M = {}

local function text_width(s)
  return bone.text.width(s)
end

local function pad(s, w)
  s = tostring(s)
  local n = text_width(s)
  if n >= w then
    return bone.text.truncate(s, w)
  end
  return s .. string.rep(" ", w - n)
end

function M.open(want)
  local id, paste_event
  local page = require("bone.settings_page").new(want, {
    scope = "tui",
    changed = function()
      if id then
        bone.ui.update(id, {})
      end
    end,
    close = function()
      if paste_event then
        bone.off(paste_event)
        paste_event = nil
      end
      bone.ui.close(id)
    end,
  })
  local st, rows = page.st, page.rows

  -- Match the catalog's restrained palette: Accent is the theme's blue, while
  -- Dim carries secondary values and help text in a quiet grey.
  local MUTED, KEY, NOTE = "Dim", "Accent", "Dim"

  -- A line of { text, group } items, cut to the width as it grows.
  local function line(w, selected)
    local items, used = {}, 0
    local function add(text, hl)
      text = tostring(text)
      if used >= w or text == "" then
        return
      end
      if used + text_width(text) > w then
        text = bone.text.truncate(text, w - used)
      end
      hl = hl or "Normal"
      items[#items + 1] = { text, selected and ("ConfigSelected" .. hl) or hl }
      used = used + text_width(text)
    end
    return items, add
  end

  -- Keep the current choice identifiable even without color.
  local function choices_into(add, list, value)
    for i, c in ipairs(list) do
      if i > 1 then
        add(" · ", MUTED)
      end
      add(c == value and ("[" .. tostring(c) .. "]") or tostring(c), c == value and KEY or MUTED)
    end
  end

  local function switch_into(add, on)
    if on then
      add("● on", KEY)
    else
      add("○ off", MUTED)
    end
  end

  -- A column of `w` cells: cut with … short of the next one.
  local function column(add, s, w, hl)
    if w > 0 then
      add(pad(bone.text.truncate(tostring(s), math.max(w - 2, 1)), w), hl)
    end
  end

  -- The providers' model and URL widths in `room` columns: the tags after
  -- them are kept whole, and the URL goes first when there is little.
  local function provider_columns(list, room)
    local tags = 0
    for _, r in ipairs(list) do
      if r.kind == "provider" then
        tags = math.max(tags, (r.current and 10 or 0) + (r.added and 5 or 0) + (r.current and r.added and 2 or 0))
      end
    end
    local avail = room - tags
    local model = math.max(math.min(24, math.floor(avail * 0.5)), 1)
    local url = math.min(32, avail - model)
    if url < 14 then model, url = math.max(avail, 1), 0 end
    return model, url
  end

  -- A row's value, added to a line.
  local function value_into(add, row, cols)
    if row.kind == "provider" then
      column(add, row.model or "", cols.model)
      column(add, row.url or "", cols.url, MUTED)
      if row.current then
        add("● in use" .. (row.added and "  " or ""), KEY)
      end
      if row.added then
        add("added", MUTED)
      end
    elseif row.kind == "paction" or row.kind == "new" then
      return
    elseif row.kind == "pfield" then
      if row.type == "boolean" then
        switch_into(add, row.value)
      elseif row.type == "choice" then
        choices_into(add, row.choices, row.value)
      elseif row.type == "secret" and st.prov and st.prov.new then
        if row.value ~= "" then
          add(string.rep("•", math.min(#row.value, 24)))
        else
          add("none", MUTED)
        end
      elseif row.key == "type" and (row.value == nil or row.value == "") then
        add("OpenAI-compatible")
      elseif row.value == nil or row.value == "" then
        add("none", MUTED)
      else
        add(tostring(row.value))
      end
      if row.changed then
        add("   changed", NOTE)
      end
    elseif row.kind == "page" then
      add("›", KEY)
    elseif row.kind == "plugin" then
      switch_into(add, row.on)
      add(row.on and "    " or "   ")
      add((row.tui and "tui" or "") .. (row.tui and row.core and " + " or "") .. (row.core and "core" or ""), MUTED)
      if row.error then
        add("  " .. row.error, "ErrorMsg")
      end
      -- Enter opens its settings page.
      if row.page then
        add("  ›", KEY)
      end
    elseif row.type == "boolean" then
      switch_into(add, row.value)
    elseif row.choices and #row.choices > 0 then
      choices_into(add, row.choices, row.value)
    elseif row.value == nil then
      add("unset", MUTED)
    else
      add(tostring(row.value))
    end
  end

  -- Which hints go first when they do not all fit; the way out never does.
  local DROP = { "/", "↑↓", "tab", "-/+", "d", "a", "r", "e", "space", "enter", "y" }

  -- Key hints: the key bold, what it does dim, as many as the width takes.
  local function hints_into(add, pairs_, w)
    local kept = { unpack(pairs_) }
    local gap = 3
    local function width()
      local n = 3
      for i, h in ipairs(kept) do
        n = n + text_width(h[1] .. " " .. h[2]) + (i > 1 and gap or 0)
      end
      return n
    end
    if width() > w then gap = 2 end
    for _, key in ipairs(DROP) do
      if width() <= w then break end
      for i = #kept - 1, 1, -1 do
        if kept[i][1] == key then table.remove(kept, i) end
      end
    end
    add("   ")
    for i, h in ipairs(kept) do
      if i > 1 then
        add((" "):rep(gap))
      end
      add(h[1], KEY)
      add(" " .. h[2], MUTED)
    end
  end

  -- A full-width pane resting on the prompt.
  local function render(ctx)
    local w = math.max(ctx.width, 1)
    -- Preserve each span's foreground/emphasis on a full-row selection background.
    -- Refresh on render so changing the colorscheme also updates an open page.
    local selection = bone.hl.get("Selection") or {}
    for _, group in ipairs({ "Normal", "Dim", "Accent", "ErrorMsg" }) do
      local style = bone.hl.get(group) or {}
      style.bg = selection.bg
      local name = "ConfigSelected" .. group
      local current = bone.hl.get(name) or {}
      for _, key in ipairs({ "fg", "bg", "bold", "italic", "underline", "reverse", "dim" }) do
        if current[key] ~= style[key] then
          bone.hl.set(name, style)
          break
        end
      end
    end
    local t = st.tabs[st.tab]
    local list = rows()
    st.sel = math.max(1, math.min(st.sel, math.max(#list, 1)))

    local out = {}
    -- The title in the top rule.
    local section = t.section or st.tab
    local title = t.page and (st.tabs[section].title .. " › " .. t.title) or (st.prov and (st.prov.new and "new provider" or st.prov.name))
    local top = { { "── ", "WinSeparator" }, { "Settings", "Accent" } }
    if title then
      top[#top + 1] = { " › ", MUTED }
      top[#top + 1] = { title, "Accent" }
    end
    top[#top + 1] = { " ", MUTED }
    top[#top + 1] = { fill = "─", hl = "WinSeparator" }
    out[1] = top

    -- The tabs, the current one bold and underlined, wrapped to the width.
    if #st.tabs > 1 then
      local items, used = { { "  " } }, 2
      for i, tab in ipairs({ st.tabs[1], st.tabs[2], st.tabs[3] }) do
        local n = text_width(tab.title) + 3
        if used + n > w then
          out[#out + 1] = items
          items, used = { { "  " } }, 2
        end
        items[#items + 1] = { " " }
        items[#items + 1] = { tab.title, i == section and "Accent" or "Dim" }
        items[#items + 1] = { "  " }
        used = used + n
      end
      out[#out + 1] = items
    end
    -- The search, in the line under the tabs (blank without one).
    if st.search or st.query ~= "" then
      out[#out + 1] = { { "    / ", KEY }, { st.query, "Normal" }, { st.search and "▏" or "", KEY } }
    else
      out[#out + 1] = ""
    end

    local label_w = 0
    for _, r in ipairs(list) do
      label_w = math.max(label_w, text_width(r.label))
    end
    label_w = math.min(label_w + 4, math.floor(w / 2))

    -- Reserve ten slots on every page (fewer on short terminals), plus a
    -- permanent footer/counter slot so empty and overflowing pages stay level.
    local room = math.max(1, math.min(10, (ctx.height or 24) - #out - 5))
    local body_start = #out
    if t.name == "providers" and not st.providers then
      out[#out + 1] = { { "    loading…", MUTED } }
    elseif #list == 0 and st.query ~= "" then
      out[#out + 1] = { { "    no matches", MUTED } }
    elseif #list == 0 then
      out[#out + 1] = { { "    " .. (t.name == "plugins" and "no plugins in ~/.bone/plugins" or "nothing to set here"), MUTED } }
    end
    local model_w, url_w = provider_columns(list, w - 4 - label_w)
    local cols = { model = model_w, url = url_w }
    local first = math.max(1, st.sel - room + 1)
    for i = first, math.min(#list, first + room - 1) do
      local r = list[i]
      if r.kind == "header" then
        -- A section label among a page's fields; never selected.
        local items, add = line(w)
        add("    " .. r.label:upper(), MUTED)
        out[#out + 1] = items
      else
        local items, add = line(w, i == st.sel)
        if i == st.sel then
          add("  › ", KEY)
          add(pad(r.label, label_w))
        else
          add("    " .. pad(r.label, label_w))
        end
        if i == st.sel and st.edit then
          add(r.type == "secret" and string.rep("•", #st.edit) or st.edit)
          add("▏")
        else
          value_into(add, r, cols)
          -- tui.lua runs last; say so when it overrides the saved value (or
          -- the saved one is outside what the option takes).
          if r.kind == "option" then
            local saved = bone.settings.get(r.path)
            if saved ~= nil and saved ~= r.value then
              if r.min and type(saved) == "number" and (saved < r.min or saved > r.max) then
                add("   saved " .. saved .. " is out of range", NOTE)
              else
                add("   set in tui.lua (saved: " .. tostring(saved) .. ")", NOTE)
              end
            end
          end
        end
        if i == st.sel then
          items[#items + 1] = { fill = " ", hl = "ConfigSelectedNormal" }
        end
        out[#out + 1] = items
      end
    end
    while #out < body_start + room do
      out[#out + 1] = ""
    end
    if #list > room then
      out[#out + 1] = { { ("    %d–%d of %d"):format(first, math.min(#list, first + room - 1), #list), MUTED } }
    else
      out[#out + 1] = ""
    end

    out[#out + 1] = ""
    local current = list[st.sel]
    local items, add = line(w)
    if st.ask and st.ask.enter then
      -- The question and its keys read as one line; narrow, the keys go
      -- to the hint line below.
      local full = st.ask.text .. " · enter " .. st.ask.enter .. " · esc cancel"
      st.ask.one_line = text_width(full) + 4 <= w
      add("    " .. (st.ask.one_line and full or st.ask.text), "WarningMsg")
    elseif st.ask then
      add("    " .. st.ask.text, KEY)
    elseif st.note and st.note[2] == "ErrorMsg" then
      add("    error: " .. st.note[1], "ErrorMsg")
    elseif st.note then
      add("    " .. st.note[1])
    else
      add("    " .. (current and current.desc or ""), NOTE)
    end
    out[#out + 1] = items
    out[#out + 1] = ""
    local hint
    if st.ask and st.ask.enter then
      hint = st.ask.one_line and {} or { { "enter", st.ask.enter }, { "esc", "cancel" } }
    elseif st.ask then
      hint = { { "y", "yes" }, { "n/esc", "no" } }
    elseif st.search then
      hint = { { "↑↓", "move" }, { "enter", "choose" }, { "esc", "clear" } }
    elseif st.edit then
      hint = { { "enter", "save" }, { "esc", "cancel" } }
    elseif t.page then
      hint = { { "↑↓", "move" }, { "/", "search" }, { "enter", "change" }, { "r", "reset" }, { "esc", "back" } }
    elseif t.name == "providers" and st.prov then
      hint = { { "↑↓", "move" }, { "/", "search" }, { "enter", "change" }, { "r", "reset to core.lua" }, { "esc", "back" } }
    elseif t.name == "providers" then
      hint = { { "↑↓", "move" }, { "/", "search" }, { "enter", "use" }, { "e", "edit" }, { "a", "add" }, { "d", "delete" }, { "tab", "section" }, { "esc", "close" } }
    elseif t.name == "plugins" then
      hint = { { "↑↓", "move" }, { "/", "search" }, { "enter", "settings" }, { "space", "on/off" }, { "tab", "section" }, { "esc", "close" } }
    else
      hint = { { "↑↓", "move" }, { "/", "search" }, { "enter", "change" }, { "r", "reset" }, { "tab", "section" }, { "esc", "close" } }
    end
    -- A number can be stepped where it is.
    local row = list[st.sel]
    if not st.ask and not st.search and not st.edit and row and row.kind ~= "pfield"
      and (row.type == "integer" or row.type == "number") then
      table.insert(hint, math.min(4, #hint), { "-/+", "step" })
    end
    items, add = line(w)
    hints_into(add, hint, w)
    out[#out + 1] = items
    return out
  end

  id = bone.ui.popup({ lines = render, on_key = page.on_key, anchor = "prompt", width = false })
  paste_event = bone.on("paste", function(ev)
    if ev.context == "popup" then
      page.paste(ev.text)
    end
  end)
  return id
end

return M
