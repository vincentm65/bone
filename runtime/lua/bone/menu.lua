-- The / command menu: which commands (or arguments) match what you type,
-- the selection, and what tab, up/down, the wheel, esc and enter do while
-- it shows. The composer shows as many matches as fit and scrolls through
-- the rest (wheel, shift+up/down, pageup/pagedown).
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

--- All of the matches for `text`: { { name, desc } }, and whether they are
--- a command's arguments (completion) rather than command names. No cap:
--- the composer shows what fits and scrolls through the rest.
function M.all(text)
  if blocked() or text:sub(1, 1) ~= "/" then
    return {}, false
  end
  local rest = text:sub(2)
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
  if not bone.cmd.find(word) then
    local item = M.all(text)[M.selected]
    if not item then
      bone.notify("Unknown command /" .. word .. " (start with // to send it as a message)", "error")
      return true
    end
    line = item.name .. rest:sub(#word + 1)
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

update_region = function()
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
    return
  end
  reset(bone.prompt.get())
  local rows = math.min(#items, MAX_ROWS)
  region.size = rows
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
update_region()

return M
