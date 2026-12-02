-- /help: searchable commands, keyboard shortcuts and embedded documentation.
-- Commands come from the live registry, including user and plugin commands.
-- Enter prepares a command in the prompt, or opens documentation above this
-- browser; closing the document returns to the same search and selection.
-- The content (M.list, M.find) is every frontend's; M.open and M.topic
-- draw it for the TUI.

local M = {}

local keylabel = require("bone.keylabel")

-- Help browser and topic lookup. A library of yours can have its own
-- lua/bone/help.lua (starting from bone.builtin), or replace bone.ui.help.
local function file(d) return d.plugin and d.name .. "/README.md" or d.name .. ".md" end

local function doc_sections()
  local out = {}
  for _, d in ipairs(bone._docs) do
    local code = false
    for line in (d.text .. "\n"):gmatch("(.-)\n") do
      if line:match("^```") then
        code = not code
      end
      local hashes, title = line:match("^(#+)%s+(.*)$")
      if hashes and not code then
        out[#out + 1] = { doc = d, level = #hashes, title = title, lines = {} }
      end
      if #out > 0 and out[#out].doc == d then
        table.insert(out[#out].lines, line)
      end
    end
  end
  return out
end

-- The first paragraph in a document's lines, as plain text: what the Docs
-- tab says an entry is about. nil when there is none.
local function summary(lines)
  local out, code = {}, false
  for _, l in ipairs(lines) do
    local fence = l:match("^%s*```")
    if fence then code = not code end
    local prose = not (fence or code or l:match("^%s*$") or l:match("^#") or l:match("^%s*[|<!]"))
    if prose then
      out[#out + 1] = l:match("^%s*(.-)%s*$")
    elseif #out > 0 then
      break
    end
  end
  if #out == 0 then return nil end
  local text = table.concat(out, " "):gsub("%[(.-)%]%(.-%)", "%1"):gsub("[`*]", ""):gsub("^[-+>] ", "")
  return text
end

-- A whole guide: its title and first paragraph.
local function about(d)
  local lines, title = {}, nil
  for line in (d.text .. "\n"):gmatch("(.-)\n") do
    lines[#lines + 1] = line
    title = title or line:match("^#+%s+(.*)$")
  end
  local text = summary(lines)
  title = title and title:gsub("`", "")
  if title and text then return title .. ": " .. text end
  return title or text
end

--- Section `best` of `secs` with its subsections: text, title.
function M.section(secs, best)
  local s, lines = secs[best], {}
  for i = best, #secs do
    if i > best and (secs[i].doc ~= s.doc or secs[i].level <= s.level) then break end
    for _, l in ipairs(secs[i].lines) do lines[#lines + 1] = l end
  end
  return table.concat(lines, "\n"), file(s.doc) .. ": " .. s.title
end

--- The documentation about `topic` (a guide's name, or the section that
--- best matches): text, title; nil when there is none.
function M.find(topic)
  local t = topic:lower():match("^%s*(.-)%s*$")
  for _, d in ipairs(bone._docs) do
    if d.name:lower() == t then
      return d.text, file(d)
    end
  end
  local secs = doc_sections()
  local best, score = nil, 0
  for i, s in ipairs(secs) do
    local title = s.title:lower():gsub("`", "")
    local sc = 0
    if title == t then
      sc = 4
    elseif (" " .. title .. " "):find("[^%w_]" .. t:gsub("%p", "%%%0") .. "[^%w_]") then
      sc = 3
    elseif title:find(t, 1, true) then
      sc = 2
    elseif table.concat(s.lines, "\n"):lower():find(t, 1, true) then
      sc = 1
    end
    if sc > score then
      best, score = i, sc
    end
  end
  if not best then
    return nil
  end
  -- The section with its subsections.
  return M.section(secs, best)
end

function M.topic(topic)
  local text, title = M.find(topic)
  if not text then
    return bone.notify("no help for " .. topic .. " (try /help lua or /help usage)", "error")
  end
  return bone.ui.pager(text, { title = title })
end

-- The default shortcuts, grouped by what you are doing. Keep these in sync
-- with tui/defaults.lua and keys.lua; user mappings can replace the defaults.
M.KEYS = {
  { "enter", "send a message; during a turn, queue it", "Messaging" },
  { "ctrl+v / super+v / alt+v", "paste clipboard screenshot or text (Command+V on macOS if forwarded; alt+v on Windows; /paste if intercepted)", "Messaging", tui_only = true },
  { "ctrl+v", "paste clipboard image or text", "Messaging", action = "paste", gui_only = true },
  { "alt+enter / shift+enter / ctrl+j", "insert a new line", "Messaging", tui_only = true },
  { "shift+enter / alt+enter", "insert a new line", "Messaging", gui_only = true },
  { "ctrl+c", "stop the running turn; else clear the draft (ctrl+z restores it); on an empty prompt press twice to quit", "Messaging", tui_only = true },
  { "ctrl+c", "cancel the running turn (when no text is selected)", "Messaging", action = "interrupt", gui_only = true },
  { "up / down", "move in the prompt or recall message history", "Messaging" },
  { "tab", "complete the selected slash command", "Messaging" },
  { "esc", "close the / menu or dismiss a suggestion or message, else stop the running turn (never clears the draft)", "Messaging", tui_only = true },
  { "esc", "dismiss suggestions or clear the prompt", "Messaging", gui_only = true },
  { "ctrl+d", "quit on an empty prompt", "Messaging", tui_only = true },
  { "ctrl+o", "open an earlier session", "Sessions", action = "sessions", gui_only = true },
  { "enter", "reopen the last chat", "Sessions", context = "on an empty new chat", tui_only = true },
  { "ctrl+n", "start a new session", "Sessions", action = "new_chat" },
  { "f1", "open this help browser", "Sessions", action = "help" },
  { "f6 / shift+f6", "move the keys to the next / previous area: the prompt, each panel (the lit bar shows where they are)", "Sessions", tui_only = true },
  { "f6 / shift+f6", "move the keys to the next / previous area: the prompt, the sidebar, each panel (a ring marks the focused control)", "Sessions", gui_only = true },
  { "alt+f4", "quit the application", "Sessions", action = "quit", gui_only = true },
  { "pageup / pagedown", "scroll the conversation or command suggestions", "Reading" },
  { "shift+up / shift+down / wheel", "scroll the conversation or command suggestions", "Reading" },
  { "ctrl+home / ctrl+end", "jump to the top or bottom; bottom follows new output", "Reading" },
  { "alt+m", "switch to the provider's next model (/model lists them)", "Messaging", action = "next_model" },
  { "ctrl+r", "show or hide model reasoning", "Reading", action = "reasoning" },
  { "ctrl+t", "cycle tool detail: summary, rows, full", "Reading", action = "tool_detail" },
  { "ctrl+= / ctrl+- / ctrl+0", "zoom in, zoom out, or reset zoom", "Reading", gui_only = true,
    gui_key = function()
      return keylabel.binding("zoom_in") .. " / " .. keylabel.binding("zoom_out") .. " / " .. keylabel.binding("zoom_reset")
    end },
  { "mouse drag", "select text; release to copy to the clipboard", "Reading", tui_only = true },
  { "ctrl+c", "copy selected text", "Reading", action = "copy", gui_only = true },
  { "down", "focus queued messages, sub-agents and shell jobs", "Tray", context = "on an empty prompt" },
  { "up", "edit the last queued message", "Tray", context = "on an empty prompt" },
  { "ctrl+b", "open or close the tray", "Tray", tui_only = true },
  { "tab", "switch between Queue, Agents and Jobs", "Tray", context = "in the tray" },
  { "enter", "edit a queued message, open an agent or a shell terminal", "Tray", context = "in the tray" },
  { "c", "cancel the selected agent or shell job", "Tray", context = "in the tray" },
  { "s", "switch steer/next; when idle, send now", "Tray", context = "in Queue" },
  { "shift+up / shift+down", "reorder queued messages", "Tray", context = "in Queue", tui_only = true },
  { "d / r", "drop the selected message / resume a paused queue", "Tray", context = "in Queue", tui_only = true },
  { "d", "drop the selected queued message", "Tray", context = "in Queue", gui_only = true },
  { "esc", "return to the main session when the prompt is empty", "Tray", context = "in a sub-agent" },
  { "ctrl+z / ctrl+_", "undo the last edit in the prompt, or bring back a draft ctrl+c cleared", "Editing", tui_only = true },
  { "ctrl+y", "redo the last undone edit in the prompt", "Editing", tui_only = true },
  { "ctrl+z", "undo the last edit in the prompt", "Editing", action = "undo", gui_only = true },
  { "ctrl+shift+z", "redo the last undone edit in the prompt", "Editing", gui_only = true,
    gui_key = function()
      return keylabel.os() == "macos" and keylabel.binding("redo") or (keylabel.binding("redo") .. " / ctrl+y")
    end },
  { "ctrl+a", "select all text in the prompt", "Editing", action = "select_all", gui_only = true },
  { "ctrl+left / ctrl+right", "move by word (also alt+left / alt+right and alt+b / alt+f)", "Editing", tui_only = true },
  { "alt+left / alt+right", "move by word", "Editing", gui_only = true,
    gui_key = function()
      return keylabel.os() == "macos" and "alt+left / alt+right" or "ctrl+left / ctrl+right"
    end },
  { "home / end", "start or end of line (also ctrl+a / ctrl+e); end at the end of the draft jumps to the bottom of the chat", "Editing", tui_only = true },
  { "home / end", "start or end of line", "Editing", gui_only = true,
    gui_key = function()
      return keylabel.os() == "macos" and "super+left / super+right" or "home / end"
    end },
  { "ctrl+w / alt+backspace", "delete the word before the cursor", "Editing", tui_only = true },
  { "alt+backspace", "delete the word before the cursor", "Editing", action = "delete_word", gui_only = true },
  { "ctrl+u / ctrl+k", "delete to the start or end of the line; ctrl+u at the start of a line joins it to the one above", "Editing", tui_only = true },
  { "ctrl+u / ctrl+k", "delete to the start or end of the line", "Editing", gui_only = true },
  { "ctrl+p", "move focus to the next panel", "Panels", tui_only = true },
  { "tab / shift+tab", "move to the next or previous panel", "Panels", context = "in a panel" },
  { "ctrl+o", "show or hide the chats sidebar (earlier sessions)", "Panels", tui_only = true },
  { "esc", "clear the panel's search, then go back to the prompt (a floating panel closes)", "Panels", context = "in a panel", tui_only = true },
  { "esc", "return focus to the prompt", "Panels", context = "in a panel", gui_only = true },
}

--- The tabs of the browser.
M.TABS = { "Commands", "Keys", "Docs" }

--- The entries of tab `tab` (1 commands, 2 keys, 3 docs) that match every
--- word of `query`: { label, desc, meta, command | section | doc | topic }.
function M.list(tab, query)
  local gui = keylabel.is_gui()
  local keys, guide = {}, {}
  for _, k in ipairs(M.KEYS) do
    local skip = (gui and k.tui_only) or (not gui and k.gui_only)
    if not skip then
      local spec = k[1]
      if gui then
        if type(k.gui_key) == "function" then
          spec = k.gui_key()
        elseif type(k.gui_key) == "string" then
          spec = k.gui_key
        elseif k.action then
          spec = keylabel.binding(k.action)
        end
      end
      local label = gui and keylabel.format(spec) or (k.context and (spec .. " " .. k.context) or spec)
      keys[#keys + 1] = {
        label = label,
        keys = spec,
        context = k.context,
        search = spec,
        desc = k[2],
        meta = k[3] .. " · default shortcut",
        topic = "keys",
        tui_only = k.tui_only or nil,
      }
    end
  end
  -- Mappings given a desc (plugins' and your own).
  for _, d in ipairs(bone._docs) do if d.plugin then guide[d.plugin] = d end end
  local mine = bone.keymap.list()
  table.sort(mine, function(a, b) return (a.plugin or "") .. "\0" .. a.keys < (b.plugin or "") .. "\0" .. b.keys end)
  for _, k in ipairs(mine) do
    local tui_only = k.keys == "ctrl+]" or k.keys == "ctrl+5" or k.keys == "alt+w" or k.keys:match("^alt%+w%s") ~= nil
    if not (gui and tui_only) then
      local ctx = k.context ~= "main" and " · in " .. k.context or ""
      keys[#keys + 1] = {
        label = gui and keylabel.format(k.keys) or k.keys,
        keys = k.keys,
        search = k.keys,
        desc = k.desc,
        meta = (k.plugin or "your config") .. ctx,
        doc = guide[k.plugin or ""],
        topic = "keys",
        tui_only = tui_only or nil,
      }
    end
  end

  local all = {}
  do
    if tab == 1 then
      -- The terminal's list is the / menu's: twins share a row, and aliases
      -- show beside the name.
      local cmds = {}
      for _, c in ipairs(gui and bone.cmd.list() or require("bone.menu").commands()) do cmds[#cmds + 1] = c end
      table.sort(cmds, bone.util.command_less)
      for _, c in ipairs(cmds) do
        local aliases = #c.aliases > 0 and ("aliases: " .. table.concat(c.aliases, ", ")) or "Slash command"
        all[#all + 1] = { label = "/" .. c.name, desc = c.desc or "", meta = aliases, command = c.name,
          aliases = not gui and #c.aliases > 0 and table.concat(c.aliases, " ") or nil }
      end
    elseif tab == 2 then
      all = keys
    else
      -- Only this tab parses the docs (the others ask on every keystroke).
      for _, d in ipairs(bone._docs) do
        local text = not gui and about(d)
        all[#all + 1] = d.plugin
          and { label = d.name, desc = text or "Read the " .. d.name .. " plugin's guide", doc = d, meta = "Plugin" }
          or { label = d.name .. ".md", desc = text or "Read the complete " .. d.name .. " guide", topic = d.name, meta = "Full guide" }
      end
      for i, s in ipairs(doc_sections()) do
        local title = s.title:gsub("`", "")
        local text = not gui and summary(s.lines)
        all[#all + 1] = { label = title, desc = text or "Read this section of " .. file(s.doc), meta = file(s.doc), section = i }
      end
    end
  end
  local out = {}
  for _, it in ipairs(all) do
    local text = (it.label .. " " .. (it.context or "") .. " " .. (it.search or "") .. " " .. it.desc .. " " .. it.meta):lower()
    local match = true
    for word in (query or ""):lower():gmatch("%S+") do
      if not text:find(word, 1, true) then
        match = false
        break
      end
    end
    if match then out[#out + 1] = it end
  end
  return out
end

--- Open entry `it` of M.list: a command goes in the prompt; documentation
--- goes to read(text, title). Returns whether the browser should close.
function M.choose(it, read)
  if it and it.command then
    local line = "/" .. it.command .. " "
    if keylabel.is_gui() then
      bone.prompt.set(line)
      return true
    end
    -- An edit, not prompt.set, so ctrl+z brings back a draft this replaces.
    local draft = bone.prompt.get()
    bone.prompt.set_range(0, #draft, line)
    if draft:find("%S") and not draft:match("^%s*/") then
      bone.prompt.history_add(draft)
      bone.notify("draft replaced · ctrl+z undo")
    end
    return true
  elseif it and it.section then
    -- Use this exact section, rather than searching a duplicate heading.
    read(M.section(doc_sections(), it.section))
  elseif it and it.doc then
    read(it.doc.text, file(it.doc))
  elseif it then
    local text, title = M.find(it.topic)
    if text then read(text, title) end
  end
  return false
end

function M.open()
  local st = { tab = 1, query = "", sel = 1, rows = 1 }
  local tabs = M.TABS
  local function matches()
    return M.list(st.tab, st.query)
  end

  -- Clip spans before boxing so long descriptions and narrow terminals
  -- never wrap the chrome and displace the footer or selected row.
  local function clip(spans, width)
    local out, left = {}, width
    for _, span in ipairs(spans) do
      if left <= 0 then break end
      local text = bone.text.truncate(span[1], left)
      out[#out + 1] = { text, span[2] }
      left = left - bone.text.width(text)
    end
    return out
  end

  -- The footer: the least useful hints go first when it is narrow, and
  -- "esc close" always stays.
  local function hints(width)
    local parts = { "tab/←→ tabs", "↑↓ move", "enter choose", "ctrl+u clear", "esc close" }
    for _, drop in ipairs({ "ctrl+u clear", "↑↓ move", "tab/←→ tabs", "enter choose" }) do
      if bone.text.width(table.concat(parts, " · ")) <= width then break end
      for i, part in ipairs(parts) do
        if part == drop then
          table.remove(parts, i)
          break
        end
      end
    end
    return table.concat(parts, " · ")
  end

  local function render(ctx)
    -- A small terminal gets the whole screen: a margin would show pieces of
    -- the chat and the prompt around the box.
    local small = ctx.width < 90 or ctx.height < 26
    local w = math.max(4, small and ctx.width or math.min(100, ctx.width - 4))
    local h = math.max(1, small and ctx.height or math.min(28, ctx.height - 2))
    local inner = w - 4
    if h < 8 or inner < 12 then
      return { clip({ { "Help · esc close", "Accent" } }, ctx.width) }
    end
    local list = matches()
    st.sel = math.max(1, math.min(st.sel, math.max(1, #list)))
    local tabline = {}
    for i, tab in ipairs(tabs) do
      if inner < 28 then tab = ({ "Cmds", "Keys", "Docs" })[i] end
      tabline[#tabline + 1] = { " " .. tab .. " ", st.tab == i and "Accent" or "Dim" }
      if i < #tabs then tabline[#tabline + 1] = { "│", "PopupBorder" } end
    end
    local body = {
      clip(tabline, inner),
      clip({ { "Search  ", "Accent" }, { st.query == "" and "type to filter…" or st.query, st.query == "" and "Dim" or "Normal" }, { "▏", "Accent" } }, inner),
      { { string.rep("─", inner), "PopupBorder" } },
    }
    -- Under the list, the selected entry in full: its description wraps as
    -- far as the height allows.
    local it = list[st.sel]
    local wrapped, shown = {}, 0
    if h >= 12 then
      local description = it and it.desc or "Try a command name, alias, shortcut or documentation topic."
      wrapped = bone.text.wrap({ { description, "Normal" } }, inner)
      shown = math.max(2, math.min(#wrapped, h - 12))
    end
    st.rows = h - 6 - (shown > 0 and shown + 2 or 0)
    local first = math.max(1, st.sel - st.rows + 1)
    -- As wide as the longest name here, leaving most of the row to the text.
    local label_w = 8
    for _, entry in ipairs(list) do
      label_w = math.max(label_w, bone.text.width(entry.label) + (entry.aliases and bone.text.width(entry.aliases) + 2 or 0))
    end
    label_w = math.min(label_w, math.floor(inner * 0.45))
    if #list == 0 then
      body[#body + 1] = clip({ { "No matches. ctrl+u clears the search.", "Dim" } }, inner)
    else
      for i = first, math.min(#list, first + st.rows - 1) do
        local entry, selected = list[i], i == st.sel
        local label = bone.text.truncate(entry.label, label_w)
        local left = label_w - bone.text.width(label)
        local aliases = entry.aliases and left > 3 and "  " .. bone.text.truncate(entry.aliases, left - 2) or ""
        local row = clip({
          { selected and "› " or "  ", selected and "Accent" or "Dim" },
          { label, selected and "Accent" or "Normal" },
          { aliases, "Dim" },
          { string.rep(" ", left - bone.text.width(aliases)) .. "  " .. entry.desc, "Dim" },
        }, inner)
        if selected then
          local text = ""
          for _, span in ipairs(row) do text = text .. span[1] end
          row = { { text .. string.rep(" ", inner - bone.text.width(text)), "Selection" } }
        end
        body[#body + 1] = row
      end
    end
    while #body < 3 + st.rows do body[#body + 1] = {} end
    local pos = #list > 0 and (st.sel .. "/" .. #list) or "0 matches"
    if shown > 0 then
      local name = bone.text.truncate(it and (it.label .. " ") or "", inner)
      body[#body + 1] = { { name, "Accent" }, { string.rep("─", inner - bone.text.width(name)), "PopupBorder" } }
      for i = 1, shown do
        local line = wrapped[i] or {}
        if i == shown and #wrapped > shown then
          line = clip({ { (line[1] and line[1][1] or ""):gsub("%s+$", ""), "Normal" } }, inner - 1)
          line[#line + 1] = { "…", "Normal" }
        end
        body[#body + 1] = line
      end
      local meta = it and it.meta or ""
      if it and it.command then meta = meta .. " · enter puts it in the prompt" end
      if st.tab == 2 then meta = meta .. (it and it.doc and " · enter opens its guide" or " · enter opens the keys guide") end
      body[#body + 1] = clip({ { pos .. "  ·  " .. meta, "Dim" } }, inner)
    end
    body[#body + 1] = clip({ { hints(inner), "Dim" } }, inner)
    return bone.ui.box(body, { title = "bone / help", width = w })
  end

  local id
  local function on_key(k)
    local list = matches()
    if k == "esc" then
      bone.ui.close(id)
    elseif k == "tab" or k == "right" or k == "shift+tab" or k == "backtab" or k == "left" then
      local by = (k == "tab" or k == "right") and 1 or -1
      st.tab = (st.tab - 1 + by) % #tabs + 1
      st.query, st.sel = "", 1
    elseif k == "up" or k == "ctrl+p" or k == "wheelup" then
      st.sel = math.max(1, st.sel - 1)
    elseif k == "down" or k == "ctrl+n" or k == "wheeldown" then
      st.sel = math.min(math.max(1, #list), st.sel + 1)
    elseif k == "pageup" or k == "pagedown" then
      st.sel = math.max(1, math.min(math.max(1, #list), st.sel + (k == "pageup" and -st.rows or st.rows)))
    elseif k == "home" then
      st.sel = 1
    elseif k == "end" then
      st.sel = math.max(1, #list)
    elseif k == "enter" then
      local close = M.choose(list[st.sel], function(text, title)
        bone.ui.pager(text, { title = title })
      end)
      if close then bone.ui.close(id) end
    elseif bone.text.edit(st.query, k) then
      st.query, st.sel = bone.text.edit(st.query, k), 1
    else
      return false
    end
    return true
  end
  id = bone.ui.popup({ lines = render, on_key = on_key })
  return id
end

return M
