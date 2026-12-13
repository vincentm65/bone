local M = {}
local cache = {}
local interval = 2000
local zone
local command = [[
case $OSTYPE in darwin*) if [ "$(command -v git)" = /usr/bin/git ] && ! xcode-select -p >/dev/null 2>&1; then exit 3; fi ;; esac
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
  if package.config:sub(1, 1) == "\\" then return {} end
  local cwd = ctx.session and ctx.session.cwd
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
      state.next_poll = bone.now() + math.max(interval, 10 * (bone.now() - started))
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
          if added then
            state.added = state.added + tonumber(added)
            state.removed = state.removed + tonumber(removed)
          end
        end
      end
    end)
  end
  if not state.pending and state.next_poll < math.huge then
    bone.ui.refresh_in(state.next_poll - bone.now())
  end
  zone = nil
  if state.added == nil then return {} end
  local added, removed = "+" .. state.added, "−" .. state.removed
  local label = "· " .. state.files .. (state.files == 1 and " file" or " files")
  local width = bone.text.width(added .. " " .. removed .. " ")
  if width > ctx.width then return {} end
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
