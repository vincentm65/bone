-- The terminal's prompt keys that need more than a builtin action: nothing
-- typed is destroyed without a way back, and esc backs out one layer at a
-- time. Required (after the shared maps) by bone.keys; the desktop app keeps
-- its own bindings.

local QUIT_HINT = "Press ctrl+c again to quit"
local QUIT_MS = 2000 -- the builtin's own window for the second press

-- ---- the status message -----------------------------------------------

-- Every key clears the message before its mapping runs, and Lua cannot ask
-- what was showing: one logged since the last key still was.
local function log_size()
  return #bone.api.log(1000000)
end

local logged, was_showing = log_size(), false
bone.on("key", function(ev)
  if ev.context == "popup" then return end -- popups leave the message up
  local n = log_size()
  was_showing, logged = n > logged, n
end)

local function last_message()
  return bone.api.log(1)[1]
end

-- "cancelling…" would otherwise stay after the transcript says it stopped.
bone.on("turn/finished", function()
  if last_message() == "cancelling…" then bone.api.show("") end
end)

-- ---- the draft --------------------------------------------------------

local stash -- the draft ctrl+c cleared: { chat, text, full, images }

-- Long pastes show as a "[Pasted text #1 +900 chars]" token and Lua cannot
-- read what is behind it: keep them, so history gets the real text.
local pasted = {} -- character count -> text
bone.on("paste", function(ev)
  local text = ev.text:gsub("\r\n", "\n"):gsub("\r", "\n"):gsub("\27%[[%d;?]*[%a~]", "")
    :gsub("[%z\1-\8\11-\31\127]", "")
  local _, n = text:gsub("[^\128-\191]", "")
  if n > 500 then pasted[n] = text end
end)

-- `text` with its paste tokens filled in, or nil if one is unknown.
local function expand(text)
  local missing = false
  local out = text:gsub("%[Pasted text #%d+ %+(%d+) chars%]", function(n)
    local full = pasted[tonumber(n)]
    missing = missing or not full
    return full
  end)
  if not missing then return out end
end

local function chat_number()
  local s = bone.chat.session()
  return s and s.chat or 0
end

local function clear_draft(text, images)
  stash = { chat = chat_number(), text = text, full = expand(text), images = images }
  -- An edit, not prompt.set: that would drop the undo history and the pastes.
  bone.prompt.set_range(0, #text, "")
  if #images > 0 then bone.prompt.set_images({}) end
  if stash.full and stash.full:find("%S") then bone.prompt.history_add(stash.full) end
  bone.notify("draft cleared · ctrl+z undo")
end

-- Builds before the undo action reject it: the draft comes back anyway.
local function edit_undo()
  pcall(bone.action, "undo")
end

local function undo()
  local s = stash
  if not s or s.chat ~= chat_number() then return edit_undo() end
  local before = bone.prompt.get()
  -- A draft of images only left no text edit to take back.
  if before ~= "" or s.text ~= "" then edit_undo() end
  local now = bone.prompt.get()
  if before == "" and now == "" and s.text ~= "" then
    -- The edit history went with a chat switch or a /command.
    bone.prompt.insert(s.full or s.text)
    now = s.text
  end
  if now == s.text then
    if #s.images > 0 and #bone.prompt.images() == 0 then bone.prompt.set_images(s.images) end
    stash = nil
  end
end

-- A message was sent: the cleared draft is only in history now.
bone.on("submit", function()
  stash = nil
end)

-- ---- the ladders ------------------------------------------------------

-- The chat on screen, when it has a turn that can be stopped.
local function running()
  local s = bone.chat.session()
  return s ~= nil and type(s.turn) == "table"
end

-- Never the builtin dismiss: it clears the draft.
local function escape()
  if bone.prompt.selection() then return bone.prompt.clear_selection() end
  -- The / menu, a queued message being edited, a sub-agent's chat, the
  -- ghost suggestion.
  local layer = bone.ui.actions.dismiss
  if layer and layer() then return end
  if was_showing then return end -- the message: this key already cleared it
  if running() then bone.action("interrupt") end
end

-- Stop the turn, else clear the draft (recoverably), else quit on a second
-- press.
local function interrupt()
  if running() then return bone.action("interrupt") end
  local text, images = bone.prompt.get(), bone.prompt.images()
  if text ~= "" or #images > 0 then return clear_draft(text, images) end
  bone.action("interrupt")
  if last_message() == QUIT_HINT then
    local at = log_size()
    bone.defer(QUIT_MS, function()
      if log_size() == at then bone.api.show("") end
    end)
  end
end

-- ---- editing ------------------------------------------------------------

-- Line end; from the end of the draft (or an empty one), the chat's end.
local function line_or_chat_end()
  local lines, cur = bone.prompt.lines(), bone.prompt.cursor()
  local _, length = (lines[#lines] or ""):gsub("[^\128-\191]", "")
  local at_end = cur.row >= #lines - 1 and cur.col >= length
  bone.action(at_end and "scroll_bottom" or "line_end")
end

-- At the start of a later line there is nothing left to delete on it: join
-- it to the line above, so repeating the key clears the whole draft.
local function delete_to_start()
  local cur = bone.prompt.cursor()
  local join = cur.col == 0 and cur.row > 0 and not bone.prompt.selection()
  bone.action(join and "backspace" or "delete_to_start")
end

-- Enter on nothing, in a new chat, goes back to the last one.
local function submit()
  if bone.prompt.empty() then
    local ok, resume = pcall(require, "bone.resume")
    if ok and type(resume) == "table" and resume.available and resume.available() then
      resume.open()
      return
    end
  end
  bone.action("submit")
end

local function map(key, action, context)
  bone.keymap.set(key, action, { context = context })
end

map("enter", submit)
map("esc", escape)
for _, context in ipairs({ "main", "popup", "panel" }) do
  map("ctrl+c", interrupt, context)
end
map("ctrl+z", undo)
-- ctrl+_ arrives as ctrl+7 (byte 0x1f), or as ctrl+- from terminals that
-- report keys in full. ctrl+shift+z is ctrl+z to the TUI, so redo is ctrl+y.
map("ctrl+_", undo)
map("ctrl+7", undo)
map("ctrl+-", undo)
-- A bone built before redo existed has no such action: skip it, so the
-- reload doesn't fail.
pcall(map, "ctrl+y", "redo")
map("ctrl+d", "quit_if_empty")
map("end", line_or_chat_end)
map("alt+b", "word_left")
map("alt+f", "word_right")
map("ctrl+u", delete_to_start)
