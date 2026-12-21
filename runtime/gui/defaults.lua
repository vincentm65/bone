require("bone.nodes.library").setup()

local EFFORTS = { "default", "none", "low", "medium", "high", "xhigh", "max" }
local NAMES = { default = "auto" }
local TRACK_W, TRACK_MIN, H = 92, 47, 28
local KNOB, RING, HALO = 5.5, 1.5, 5
local INSET = KNOB + HALO + 1

local ui = {
  hover = false,
  drag = nil,
  pending = nil,
}

local function name(e) return NAMES[e] or e end

local function tone(group, aa, field, fallback)
  local h = bone.hl.get(group) or {}
  local c = h[field or "fg"]
  if type(c) == "string" and c:match("^#%x%x%x%x%x%x$") then return c .. (aa or "") end
  return fallback
end

bone.gui.slots.add("composer.tools", {
  id = "reasoning", order = 10,
  node = function(ctx)
    if ctx.width and ctx.width < 340 then return nil end
    local room = (ctx.width or math.huge) - (ctx.session and ctx.session.running and 200 or 0)
    local track_w = math.min(TRACK_W, room - 398)
    local usage = require("bone.usage")
    local style = require("bone.nodes.style")
    local keylabel = require("bone.keylabel")
    local draw = bone.gui.draw
    local session = ctx.session and ctx.session.session_id
    local u = usage.of(session) or {}
    if not u.provider then return nil end
    local path = "providers." .. u.provider .. ".reasoning_effort"
    local stored = bone.settings.get(path) or u.effort or "default"
    if ui.pending == stored then ui.pending = nil end
    local current = ui.pending or stored
    local last = #EFFORTS
    local at = 1
    for k, e in ipairs(EFFORTS) do if e == current then at = k end end
    local shown = ui.drag or at

    local function commit(k)
      k = math.max(1, math.min(last, k))
      local value = EFFORTS[k]
      if value == current then return end
      ui.pending = value
      local done = function() ui.pending = nil; bone.gui.invalidate() end
      if value == "default" then bone.settings.reset(path, done)
      else bone.settings.set(path, value, done) end
      bone.gui.invalidate()
    end

    local function stop_at(x, w)
      local span = math.max(1, (w or track_w) - 2 * INSET)
      local t = math.max(0, math.min(1, ((x or 0) - INSET) / span))
      return math.floor(t * (last - 1) + 0.5) + 1
    end

    local function drag_to(k)
      if k ~= ui.drag then ui.drag = k; bone.gui.invalidate() end
    end

    local track = {
      id = "reasoning-track", width = track_w, height = H, shrink = 0, cursor = "pointer",
      focusable = true, radius = style.radius.sm,
      label = "Reasoning effort",
      tooltip = "Reasoning effort for every chat on " .. u.provider .. ": drag, click a stop, or use "
        .. keylabel.format("left") .. "/" .. keylabel.format("right") .. " keys",
      canvas = { draw = function(c)
        local w, mid = c.width or track_w, (c.height or H) / 2
        local fg = tone("Normal", nil, "fg", "#ededed")
        local surface = tone("InputBackground", nil, "bg", nil) or tone("Normal", nil, "bg", "#0f0f0f")
        local rail = tone("Normal", "2e", "fg", "#ffffff2e")
        local fill = tone("Normal", "cc", "fg", "#ededed")
        local x0, span = INSET, w - 2 * INSET
        local step = span / (last - 1)
        local knob = x0 + (shown - 1) * step
        local active = ui.hover or ui.drag ~= nil or bone.gui.focused() == "reasoning-track"
        local unset = EFFORTS[shown] == "default"

        local out = {
          draw.rect{ x = x0 - 2, y = mid - 2, w = span + 4, h = 4, radius = 2, fill = rail },
        }
        if knob > x0 then
          out[#out + 1] = draw.rect{ x = x0 - 2, y = mid - 2, w = knob - x0 + 2, h = 4, radius = 2, fill = fill }
        end
        for k = 1, last do
          local x = x0 + (k - 1) * step
          if math.abs(x - knob) > KNOB + RING then
            out[#out + 1] = draw.circle{ x = x, y = mid, r = 1,
              fill = k < shown and surface or tone("Normal", "73", "fg", "#ededed73") }
          end
        end
        if active then
          out[#out + 1] = draw.circle{ x = knob, y = mid, r = KNOB + HALO, fill = tone("Normal", "1a", "fg", "#ffffff1a") }
        end
        out[#out + 1] = draw.circle{ x = knob, y = mid, r = KNOB + RING, fill = surface }
        local r = active and KNOB + 0.5 or KNOB
        if unset then
          out[#out + 1] = draw.circle{ x = knob, y = mid, r = r - 0.75, fill = surface, stroke = fg, width = 1.5 }
        else
          out[#out + 1] = draw.circle{ x = knob, y = mid, r = r, fill = fg }
        end
        return out
      end },
      on_press = function(p) drag_to(stop_at(p.x)) end,
      on_drag = function(p)
        local box = bone.gui.rect("reasoning-track")
        if box then drag_to(stop_at(p.x - box.x, box.w)) end
      end,
      on_release = function()
        local k = ui.drag
        ui.drag = nil
        if k then commit(k) end
        bone.gui.invalidate()
      end,
      on_hover = function(on)
        if ui.hover ~= on then ui.hover = on; bone.gui.invalidate() end
      end,
      on_key = function(k)
        if k == "left" then
          commit(at - 1)
          return true
        elseif k == "right" then
          commit(at + 1)
          return true
        elseif k == "home" then
          commit(1)
          return true
        elseif k == "end" then
          commit(last)
          return true
        end
        return false
      end,
    }

    local row = {
      direction = "row", align = "center", gap = 8, height = H, padding = { 0, 6, 0, 8 },
      shrink = 0, label = "Reasoning effort: " .. name(current),
    }
    if room >= 540 then
      row[#row + 1] = { text = "Effort", size = style.size.small, hl = "Dim", wrap = false }
    end
    local level = { text = name(EFFORTS[shown]), size = style.size.small, wrap = false,
      hl = ui.drag and "Normal" or (EFFORTS[shown] == "default" and "Dim" or "Muted") }
    if track_w >= TRACK_MIN then
      row[#row + 1] = track
      row[#row + 1] = { width = 44, direction = "row", level }
    else
      row.id = "reasoning-level"
      row.tooltip = "Reasoning effort for every chat on " .. u.provider .. ": click for the next level"
      row[#row + 1] = level
      return require("bone.nodes.widgets").press(style.finish(row), function() commit(at % last + 1) end)
    end
    return style.finish(row)
  end,
})
