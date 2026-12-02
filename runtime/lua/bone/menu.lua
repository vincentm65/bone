-- The / command menu: which commands (or arguments) match what you type,
-- the selection, and what tab, up/down, the wheel, esc, enter and a click do
-- while it shows. The composer shows as many matches as fit and scrolls
-- through the rest (wheel, shift+up/down, pageup/pagedown). The terminal
-- lists the best match first with one row per command; the desktop app draws
-- its own list.
-- It handles those builtin actions through bone.ui.actions, so keymaps that
-- name "submit", "complete", "dismiss", "up" or "down" keep working; how it
-- looks is bone.ui.suggestions(ctx). A library of yours can have its own
-- lua/bone/menu.lua (starting from bone.builtin) to change how matching works.

local M = {
  offset = 0, -- first match row shown (the list scrolls when it overflows)
  selected = 1, -- of the current matches (it may point past them)
  hidden_for = nil, -- esc hid the menu for exactly this prompt text
  last_text = nil, -- the prompt text the current scroll is for
  last_selected = 1, -- to tell a moved selection from a scrolled list
}

local TUI = not require("bone.keylabel").is_gui()

local region
local update_region

-- A popup or panel with the keyboard has no menu.
local function blocked()
  return bone.keymap.current() == "popup" or bone.ui.panel.focused() ~= nil
end

-- Words, as the command line splits them.
local function words(s)
  local out = {}
  for w in s:gmatch("%S+") do
    out[#out + 1] = w
  end
  return out
end

-- Commands a plugin registers a second time: aliases in all but name. `desc`
-- is how to know it is that one (default: the same as its twin's).
local TWINS = {
  stats = { of = "usage" },
  history = { of = "sessions", desc = "resume a recent conversation" },
}

--- One entry per command: { name, desc, aliases }, twins among the aliases.
function M.commands()
  local list, by = bone.cmd.list(), {}
  for _, c in ipairs(list) do
    by[c.name] = c
  end
  local out, rows, folded = {}, {}, {}
  for _, c in ipairs(list) do
    local twin = TWINS[c.name]
    local of = twin and by[twin.of]
    if of and c.desc == (twin.desc or of.desc) then
      folded[#folded + 1] = { name = c.name, of = twin.of }
    else
      rows[c.name] = { name = c.name, desc = c.desc or "", aliases = { unpack(c.aliases or {}) } }
      out[#out + 1] = rows[c.name]
    end
  end
  for _, f in ipairs(folded) do
    table.insert(rows[f.of].aliases, f.name)
  end
  return out
end

-- The command `word` is folded into, if it is a twin listed as its alias.
local function twin_of(word)
  local twin = TWINS[word]
  if not twin then return end
  for _, c in ipairs(M.commands()) do
    if c.name == twin.of then
      for _, a in ipairs(c.aliases) do
        if a == word then return twin.of end
      end
    end
  end
end

-- `word`'s letters in order inside `name`, from the same first letter.
local function fuzzy(name, word)
  if #word < 2 or name:sub(1, 1) ~= word:sub(1, 1) then
    return false
  end
  local at = 1
  for ch in word:sub(2):gmatch(".") do
    at = name:find(ch, at + 1, true)
    if not at then
      return false
    end
  end
  return true
end

-- How well `word` names command `c`, lower is better: the name itself, an
-- alias itself, the start of the name, the start of an alias, then letters
-- in order (never for a destructive command).
local function rank(c, word)
  if c.name == word then return 1 end
  local best
  for _, a in ipairs(c.aliases) do
    if a == word then return 2 end
    if a:sub(1, #word) == word then best = 4 end
  end
  if c.name:sub(1, #word) == word then return 3 end
  if best or c.name == "archive" or c.name == "delete" or c.name == "reset" then return best end
  for _, name in ipairs({ c.name, unpack(c.aliases) }) do
    if fuzzy(name, word) then return 5 end
  end
end

local function ranked(word)
  local out = {}
  for _, c in ipairs(M.commands()) do
    local r = rank(c, word:lower())
    if r then
      out[#out + 1] = { name = c.name, desc = c.desc, base = c.name, aliases = c.aliases, rank = r }
    end
  end
  table.sort(out, function(a, b)
    if a.rank ~= b.rank then return a.rank < b.rank end
    return bone.util.command_less(a, b)
  end)
  return out
end

--- All of the matches for `text`: { { name, desc } }, and whether they are
--- a command's arguments (completion) rather than command names. No cap:
--- the composer shows what fits and scrolls through the rest.
function M.all(text)
  -- Spaces typed before the / do not hide the menu (submit trims them too).
  local line = TUI and (text:gsub("^%s+", "")) or text
  if blocked() or line:sub(1, 1) ~= "/" then
    return {}, false
  end
  local rest = line:sub(2)
  if rest:sub(1, 1) == "/" or M.hidden_for == text then
    return {}, false
  end
  local ws = rest:find("%s")
  if ws then
    -- "/name args": the command's own completion, for the last word.
    local word = rest:sub(1, ws - 1)
    local args = rest:sub(ws + 1):gsub("^%s+", "")
    local command = bone.cmd.find(word)
    if not command then
      return {}, false
    end
    local token = args:match("(%S*)$")
    local got = bone.cmd.complete(command, {
      command = command,
      text = text,
      args = args,
      token = token,
      argv = words(args),
    })
    if type(got) ~= "table" then
      return {}, false
    end
    local out = {}
    for _, item in ipairs(got) do
      local name, desc
      if type(item) == "string" then
        name, desc = item, ""
      elseif type(item) == "table" then
        name, desc = item.value or item.name, item.desc or ""
      end
      if name and name:sub(1, #token) == token then
        out[#out + 1] = { name = name, desc = desc }
      end
    end
    return out, true
  end
  -- "/partial": command names and aliases starting with it.
  if TUI then
    return ranked(rest), false
  end
  local out = {}
  for _, c in ipairs(bone.cmd.list()) do
    for _, name in ipairs({ c.name, unpack(c.aliases or {}) }) do
      if name:sub(1, #rest) == rest then
        out[#out + 1] = { name = name, desc = c.desc or "", base = c.name }
      end
    end
  end
  -- The name typed, when it is exactly a command, comes first; the rest keep
  -- the help's order (alphabetical, destructive commands last).
  table.sort(out, function(a, b)
    local ea, eb = a.name == rest, b.name == rest
    if ea ~= eb then return ea end
    return bone.util.command_less(a, b)
  end)
  local unique = {}
  for _, it in ipairs(out) do
    if #unique == 0 or unique[#unique].name ~= it.name then
      unique[#unique + 1] = it
    end
  end
  return unique, false
end

--- The ghost suggestion the prompt shows for `text` (the suffix tab accepts),
--- or nil.
function M.ghost(text, session, running)
  if type(bone.ui.prompt_highlight) ~= "function" then
    return nil
  end
  local ok_l, lines = pcall(bone.prompt.lines)
  local ok_c, cur = pcall(bone.prompt.cursor)
  local ok_s, sel = pcall(bone.prompt.selection)
  local ok, marks = pcall(bone.ui.prompt_highlight, {
    text = text,
    lines = ok_l and #lines or 1,
    empty = text == "",
    cursor = ok_c and cur or { row = 0, col = #text },
    selection = ok_s and sel or nil,
    focused = true,
    running = running or false,
    session = session,
  })
  if ok and type(marks) == "table" and type(marks.ghost) == "string" and marks.ghost ~= "" then
    return marks.ghost
  end
  return nil
end

--- tab: put the selected match in the prompt, or accept the ghost
--- suggestion when there is no match to complete.
function M.complete()
  local text = bone.prompt.get()
  local items, argument = M.all(text)
  local item = items[M.selected]
  if not item then
    -- The ghost shows after the end of the text: only accepted with the
    -- cursor there.
    local ok_c, cur = pcall(bone.prompt.cursor)
    local ok_l, lines = pcall(bone.prompt.lines)
    if ok_c and ok_l and type(cur) == "table" and type(lines) == "table" and #lines > 0 then
      local last = lines[#lines]
      if cur.row ~= #lines - 1 or cur.col < #(type(last) == "string" and last or "") then return false end
    end
    local s = bone.chat and bone.chat.session and bone.chat.session() or nil
    local ghost = M.ghost(text, s, s and s.running or false)
    if not ghost then return false end
    bone.prompt.set(text .. ghost)
    return true
  end
  if item then
    if argument then
      local split = 0
      for i = #text, 1, -1 do
        if text:sub(i, i):match("%s") then
          split = i
          break
        end
      end
      bone.prompt.set(text:sub(1, split) .. item.name .. " ")
    else
      bone.prompt.set("/" .. item.name .. " ")
    end
  end
  return true
end

--- esc: hide the menu until the text changes (or let esc do its usual).
function M.dismiss()
  local text = bone.prompt.get()
  if #M.all(text) > 0 then
    M.hidden_for = text
    if update_region then
      update_region()
    end
    return true
  end
  return false
end

--- up/down: move through the matches (or let them move in the prompt).
function M.move(by)
  if bone.prompt.info().history then
    return false
  end
  local n = #M.all(bone.prompt.get())
  if n == 0 then
    return false
  end
  M.selected = (M.selected - 1 + by) % n + 1
  return true
end

--- enter: run a /command (the selected match for a partial name), or let
--- the text be sent. "//text" sends "/text"; "/etc/hosts …" is a message.
function M.submit()
  local text = bone.prompt.get()
  -- Nothing but spaces: nothing to send, so do not leave them behind.
  if TUI and text ~= "" and not text:find("%S") and #bone.prompt.images() == 0 then
    bone.prompt.set("")
    return true
  end
  local rest = text:gsub("^%s+", ""):match("^/(.*)$")
  if not rest then
    return false
  end
  if rest:sub(1, 1) == "/" then
    bone.prompt.set((text:gsub("//", "/", 1)))
    return false
  end
  local word = rest:match("^%S*")
  if word:find("/", 1, true) then
    return false
  end
  local line = rest
  -- In the terminal a row the selection was moved to is what enter runs, even
  -- when what is typed is a command of its own ("/q", then down).
  local moved = TUI and word == rest and M.selected > 1 and M.all(text)[M.selected] ~= nil
  if moved or not bone.cmd.find(word) then
    local item = M.all(text)[M.selected]
    if not item then
      bone.notify("Unknown command /" .. word .. " (start with // to send it as a message)", "error")
      return true
    end
    line = item.name .. rest:sub(#word + 1)
  elseif TUI and twin_of(word) then
    -- It runs what its row shows (/history is the sessions picker).
    line = twin_of(word) .. rest:sub(#word + 1)
  end
  bone.prompt.history_add(text)
  bone.prompt.set("")
  M.selected = 1
  bone.cmd(line)
  return true
end

bone.ui.actions.submit = M.submit
bone.ui.actions.complete = M.complete
bone.ui.actions.dismiss = M.dismiss
bone.ui.actions.up = function()
  return M.move(-1)
end
bone.ui.actions.down = function()
  return M.move(1)
end

--- The wheel, shift+up/down and pageup/pagedown move the selection through
--- the whole list (the composer follows it), when the menu overflows
--- (returning false lets the chat scroll instead).
local function scroll_by(by)
  local n = #M.all(bone.prompt.get())
  if n == 0 then
    return false
  end
  M.selected = math.max(1, math.min(M.selected + by, n))
  return true
end
bone.ui.actions.scroll_up = function()
  return scroll_by(-3)
end
bone.ui.actions.scroll_down = function()
  return scroll_by(3)
end
bone.ui.actions.page_up = function()
  return scroll_by(-8)
end
bone.ui.actions.page_down = function()
  return scroll_by(8)
end

-- The menu is the above_prompt region directly above the prompt. Its fixed size changes with
-- the matches, so the prompt composer grows instead of being covered by a
-- floating popup.
local MAX_ROWS = 8
region = { size = 0, max = MAX_ROWS }

local function reset(text)
  if M.last_text == text then
    return
  end
  M.last_text = text
  M.offset = 0
  M.selected = 1
  M.last_selected = 1
end

-- The aliases' own group: dim on the menu's background.
local function alias_group()
  local fg = (bone.hl.get("Dim") or {}).fg
  local bg = (bone.hl.get("InputBackground") or {}).bg
  local now = bone.hl.get("MenuAlias") or {}
  if now.fg ~= fg or now.bg ~= bg then
    bone.hl.set("MenuAlias", { fg = fg, bg = bg })
  end
end

update_region = function()
  -- Esc hides the menu for the text on screen only: once that changed, typing
  -- the same text again (a lone "/" a turn later) must show the menu.
  if TUI and M.hidden_for and M.hidden_for ~= bone.prompt.get() then
    M.hidden_for = nil
  end
  -- `bone.ui.clear()` removes region registrations. Re-register this shared
  -- region whenever the prompt or focus changes so it remains live after a
  -- reset, while leaving an explicit user replacement alone.
  if bone.ui.regions.above_prompt ~= nil and bone.ui.regions.above_prompt ~= region then
    return
  end
  bone.ui.regions.above_prompt = region
  local items = M.all(bone.prompt.get())
  if #items == 0 or type(bone.ui.suggestions) ~= "function" then
    region.size = 0
    if TUI then M.last_text = nil end
    return
  end
  reset(bone.prompt.get())
  local rows = math.min(#items, MAX_ROWS)
  if TUI then
    alias_group()
    -- A list that scrolls says where it is on a row of its own.
    if #items > MAX_ROWS then rows = rows + 1 end
    region.max = MAX_ROWS + 1
  end
  region.size = rows
end

-- The terminal's rows: best match first, aliases dim after their command,
-- "›" on the selected one and the position when the list scrolls. Looks still
-- come from bone.ui.suggestions.
local function render_tui(ctx, items, argument)
  local n = #items
  local room = math.max(ctx.height, 1)
  local footer = n > math.min(MAX_ROWS, room) and room >= 2
  local height = math.min(MAX_ROWS, footer and room - 1 or room)
  M.offset = math.max(0, math.min(M.offset, math.max(n - height, 0)))
  if M.selected < M.offset + 1 then
    M.offset = M.selected - 1
  elseif M.selected > M.offset + height then
    M.offset = M.selected - height
  end
  local shown, extra = {}, {}
  for i = M.offset + 1, math.min(n, M.offset + height) do
    local it = items[i]
    local aliases = it.aliases and #it.aliases > 0 and ctx.width >= 60 and ("  " .. table.concat(it.aliases, " ")) or nil
    -- The space keeps a long alias list apart from the description.
    shown[#shown + 1] = { name = it.name .. (aliases and aliases .. " " or ""), desc = it.desc }
    extra[#shown] = aliases
  end
  M.shown = #shown
  -- Cut each description to the room left: padded to one long one, every row
  -- would end in "…".
  local name_w = 0
  for _, it in ipairs(shown) do
    name_w = math.max(name_w, bone.text.width(it.name) + 1)
  end
  for _, it in ipairs(shown) do
    it.desc = bone.text.truncate(it.desc, math.max(1, ctx.width - 3 - name_w))
  end
  local selected = M.selected - M.offset
  local lines = bone.ui.suggestions({
    items = shown,
    selected = selected,
    argument = argument,
    width = ctx.width,
    height = ctx.height,
  }) or {}
  for i, line in ipairs(lines) do
    local span = type(line) == "table" and line[1]
    if type(span) == "table" and type(span[1]) == "string" then
      local text, hl = span[1], span[2]
      if i == selected and text:sub(1, 2) == "  " then
        span[1] = "› " .. text:sub(3)
      elseif i ~= selected and extra[i] then
        local s, e = text:find(extra[i], 1, true)
        if s then
          line[1] = { text:sub(1, s - 1), hl }
          table.insert(line, 2, { extra[i], "MenuAlias" })
          table.insert(line, 3, { text:sub(e + 1), hl })
        end
      end
    end
  end
  if footer then
    local at = ("  %d/%d · tab complete · esc close"):format(M.selected, n)
    at = bone.text.truncate(at, ctx.width)
    lines[#lines + 1] = { { at .. string.rep(" ", math.max(0, ctx.width - bone.text.width(at))), "MenuAlias" } }
  end
  return lines
end

local function render(ctx)
  local text = bone.prompt.get()
  local items, argument = M.all(text)
  if #items == 0 or type(bone.ui.suggestions) ~= "function" then
    return {}
  end
  reset(text)
  local n = #items
  local height = math.min(MAX_ROWS, math.max(ctx.height, 1))
  M.selected = math.max(1, math.min(M.selected, n))
  if TUI then
    return render_tui(ctx, items, argument)
  end
  if M.selected ~= M.last_selected then
    M.last_selected = M.selected
    if M.selected < M.offset + 1 then
      M.offset = M.selected - 1
    elseif M.selected > M.offset + height then
      M.offset = M.selected - height
    end
  end
  M.offset = math.max(0, math.min(M.offset, math.max(n - height, 0)))
  local first = M.offset + 1
  local shown = {}
  local last = math.min(n, first + height - 1)
  -- M.all keeps the closest match first. Draw the rows in reverse so that
  -- that match is nearest to the text the user typed, at the bottom.
  for i = last, first, -1 do
    shown[#shown + 1] = items[i]
  end
  local selected = #shown - (M.selected - first + 1) + 1
  return bone.ui.suggestions({
    items = shown,
    selected = selected,
    argument = argument,
    width = ctx.width,
    height = ctx.height,
  }) or {}
end

region.render = render
bone.ui.regions.above_prompt = region
bone.on("prompt/changed", update_region)
bone.on("focus/changed", update_region)
-- A click on a row puts it in the prompt, where enter runs it.
if TUI then
  bone.on("mouse", function(ev)
    if ev.action ~= "down" or ev.button ~= "left" or ev.region ~= "above_prompt" or ev.popup or ev.panel
        or bone.ui.regions.above_prompt ~= region then
      return
    end
    local items = M.all(bone.prompt.get())
    local row = ev.row or 0
    if row < 1 or row > (M.shown or 0) or not items[M.offset + row] then
      return
    end
    M.selected = M.offset + row
    M.complete()
    return true
  end)
end
update_region()

return M
