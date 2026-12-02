-- Resume (TUI): a brand-new empty chat offers the last chat of this folder.
-- The empty canvas says so (ui/dot_matrix.lua); enter on an empty prompt
-- opens it (the key bindings call M.available and M.open).
local M = {}

-- Older chats are not offered: they are rarely what you came back for.
local MAX_AGE = 7 * 86400

-- folder -> { id, title, at }, its most recent chat. Fetched in the
-- background: the canvas asks on every frame, so M.available only reads.
local latest = {}
local pending, again = false, false

local function folder(path)
  path = (path or ""):gsub("\\", "/"):gsub("^//%?/", "")
  return (path:gsub("(.)/+$", "%1"))
end

function M.refresh()
  if pending then
    again = true
    return
  end
  pending = true
  local function done()
    pending = false
    if again then
      again = false
      M.refresh()
    end
  end
  local chats = require("bone.chats")
  chats.fetch_list(function(list)
    if not list then return done() end
    chats.fetch_stats(function(stats)
      if not stats then return done() end
      local found = {}
      for _, s in ipairs(list) do
        local meta = stats[s.session_id]
        -- A chat nothing was ever said in is not worth going back to.
        if not s.archived and not s.incognito and meta and (meta.turns or 0) > 0 then
          local dir, at = folder(s.cwd), chats.activity(s, stats)
          if not found[dir] or at > found[dir].at then
            found[dir] = { id = s.session_id, title = s.title, at = at }
          end
        end
      end
      latest = found
      done()
    end)
  end)
end

local function candidate()
  local c = latest[folder(bone.api.cwd())]
  if c and os.time() - c.at < MAX_AGE then return c end
end

--- Whether the chat on screen is a brand-new empty one and this folder has a
--- recent chat to go back to.
function M.available()
  if bone.api_info().side ~= "tui" then return false end
  local s = bone.chat.session()
  -- (`new` is false while a session is loading, so enter can't open it twice.)
  if s and (not s.new or s.incognito or s.running or (s.items or 0) > 0) then return false end
  return candidate() ~= nil
end

--- That chat as { title, ago }, or nil.
function M.info()
  local c = candidate()
  if not c then return nil end
  local title = (c.title or ""):gsub("%s+", " "):match("^ ?(.-) ?$")
  local ago = require("bone.chats").timestamp(c.at)
  return { title = title ~= "" and title or "untitled", ago = ago == "now" and "just now" or ago }
end

--- Open it; returns whether there was one to open.
function M.open()
  local c = candidate()
  if not c then return false end
  bone.api.open_session(c.id)
  return true
end

for _, event in ipairs({ "ready", "server/reconnected", "chat/shown", "turn/started", "turn/finished",
  "session/updated", "session/changed", "session/deleted" }) do
  bone.on(event, function() M.refresh() end)
end

return M
