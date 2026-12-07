-- Net Git changes against HEAD: staged and unstaged edits, plus the lines of
-- new untracked files. A click on the count opens the diff view (/diff).
-- Cache per working directory; never run Git synchronously while drawing.
local M = {}
local cache = {}
local interval = 2000
-- Where the count was last drawn in the prompt's top row: { first, last col }.
local zone
-- (From the repository's top: ls-files only looks below where it runs.
-- grep -Ic counts a text file's lines and gives binaries 0.)
local command = [[
top=$(git rev-parse --show-toplevel 2>/dev/null) || exit 3
cd "$top" || exit $?
base=HEAD
if ! git rev-parse --verify HEAD >/dev/null 2>&1; then
  base=$(git hash-object -t tree /dev/null) || exit $?
fi
git --no-pager diff --numstat --no-ext-diff --no-textconv "$base" -- || exit $?
echo untracked
git ls-files -z --others --exclude-standard | xargs -0 -r grep -IHc -D skip -d skip -e '' -- 2>/dev/null
exit 0
]]

-- The colorscheme's InputAdded and InputRemoved; one without them gets the
-- diff colors on the input's background.
function M.setup()
  local bg = (bone.hl.get("InputBackground") or {}).bg
  if not bone.hl.get("InputAdded").fg then
    bone.hl.set("InputAdded", { fg = (bone.hl.get("DiffAdd") or {}).fg, bg = bg })
  end
  if not bone.hl.get("InputRemoved").fg then
    bone.hl.set("InputRemoved", { fg = (bone.hl.get("DiffDelete") or {}).fg, bg = bg })
  end
  bone.on("mouse", function(ev)
    if ev.region ~= "prompt" or ev.row ~= 1 or ev.button ~= "left" or ev.action ~= "down"
        or bone.keymap.current() == "popup" or not zone
        or (ev.col or 0) < zone[1] or ev.col > zone[2] then
      return
    end
    if bone.cmd.find("diff") then
      bone.cmd("diff")
    else
      bone.notify("no diff view · /catalog has the git-diff plugin")
    end
    return true
  end)
end

bone.on("turn/finished", function()
  for _, state in pairs(cache) do state.dirty = true end
end)

function M.top(ctx)
  -- The command is bash's; Windows runs PowerShell.
  if package.config:sub(1, 1) == "\\" then return {} end
  local cwd = ctx.session and ctx.session.cwd
  -- A new chat has no session cwd yet; use the TUI's launch directory.
  local key = cwd or ""
  local state = cache[key]
  if not state then
    state = { next_poll = 0 }
    cache[key] = state
  end
  if not state.pending and (state.dirty or bone.now() >= state.next_poll) then
    state.pending, state.dirty = true, false
    local started = bone.now()
    bone.system(command, { cwd = cwd, timeout = 5000 }, function(result)
      state.pending = false
      -- A big untracked tree is slow to count: poll it less often.
      state.next_poll = bone.now() + math.max(interval, 10 * (bone.now() - started))
      -- Exit 3, not in a repository: only a finished turn looks again here.
      if result and result.code == 3 then state.next_poll = math.huge end
      state.added, state.removed = nil, nil
      if not result or result.code ~= 0 or result.timed_out then return end
      state.added, state.removed, state.files = 0, 0, 0
      local untracked = false
      for line in (result.stdout or ""):gmatch("[^\n]+") do
        if line == "untracked" then
          untracked = true
        elseif untracked then
          local lines = line:match(":(%d+)$")
          if lines then
            state.added = state.added + tonumber(lines)
            state.files = state.files + 1
          end
        else
          state.files = state.files + 1
          local added, removed = line:match("^(%d+)\t(%d+)\t")
          -- Binary files have '-' counts, not lines; skip them.
          if added then
            state.added = state.added + tonumber(added)
            state.removed = state.removed + tonumber(removed)
          end
        end
      end
    end)
  end
  -- Draw again when the next poll is due; a running one draws when it ends.
  if not state.pending and state.next_poll < math.huge then
    bone.ui.refresh_in(state.next_poll - bone.now())
  end
  zone = nil
  if state.added == nil then return {} end
  local added, removed = "+" .. state.added, "−" .. state.removed
  local label = "· " .. state.files .. (state.files == 1 and " file" or " files")
  local width = bone.text.width(added .. " " .. removed .. " ")
  if width > ctx.width then return {} end
  -- Narrow: the file count goes first.
  local labelled = width + bone.text.width(label .. " ") <= ctx.width
  if labelled then width = width + bone.text.width(label .. " ") end
  zone = { ctx.width - width + 1, ctx.width }
  local out = {
    { fill = " ", hl = "InputBackground" },
    { added, "InputAdded" }, { " ", "InputBackground" },
    { removed, "InputRemoved" }, { " ", "InputBackground" },
  }
  if labelled then out[#out + 1] = { label .. " ", "InputBackground" } end
  return out
end

return M
