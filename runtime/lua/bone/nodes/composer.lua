local M = {}

bone.hl.set("PromptBorderFocus", { link = "Accent", default = true })

local nodes = require("bone.nodes")
local menu = require("bone.menu")
local style = require("bone.nodes.style")
local widgets = require("bone.nodes.widgets")
local icons = require("bone.nodes.icons")
local statusbar = require("bone.nodes.statusbar")
local keylabel = require("bone.keylabel")

local SUGGESTIONS = 8

local function slot(name, ctx) return bone.gui.slots.nodes(name, ctx) end

local function attachments()
  local rows = { direction = "column", gap = 2, padding = { 0, 14, 4, 14 } }
  for i, image in ipairs(bone.prompt.images()) do
    rows[#rows + 1] = {
      direction = "row", gap = 10, align = "center",
      { text = ("Image %d: %s · %d×%d"):format(i, image.name, image.width, image.height),
        hl = "Dim", size = style.size.small },
      widgets.link("remove", function() bone.prompt.remove_image(i) end, { size = style.size.small }),
    }
  end
  return #rows > 0 and rows or nil
end

local function no_matches_open(text)
  if bone.keymap.current() == "popup" or bone.ui.panel.focused() ~= nil then return false end
  if text:sub(1, 1) ~= "/" or menu.hidden_for == text then return false end
  local rest = text:sub(2)
  if rest:sub(1, 1) == "/" or rest:find("%s") or rest:find("/", 1, true) then return false end
  return true
end

local function suggestions()
  local text = bone.prompt.get()
  local items, argument = menu.all(text)
  if #items == 0 then
    if not no_matches_open(text) then return nil end
    local list = widgets.surface({ id = "slash-menu", transition = style.appear(6), padding = { 6, 6, 6, 6 },
      shadow = style.shadow.menu })
    list[#list + 1] = style.finish({
      direction = "row", align = "center", height = 34, padding = { 0, 10 },
      { text = "No matching commands", hl = "Dim", size = style.size.body, wrap = false },
    })
    return { position = "absolute", left = 0, right = 0, bottom = "100%", z = 5, padding = { 0, 0, 6, 0 }, list }
  end
  if menu.last_text ~= text then
    menu.last_text, menu.offset, menu.selected, menu.last_selected = text, 0, 1, 1
  end
  local n = #items
  menu.selected = math.max(1, math.min(menu.selected, n))
  local rows = SUGGESTIONS
  local first = math.max(1, math.min(menu.selected - rows + 1, n - rows + 1))
  if menu.selected < first then first = menu.selected end
  local list = widgets.surface({ id = "slash-menu", transition = style.appear(6), padding = { 6, 6, 0, 6 },
    shadow = style.shadow.menu })
  for i = first, math.min(n, first + rows - 1) do
    local it, on = items[i], i == menu.selected
    local tip = it.tooltip or it.detail or (not argument and bone.cmd.details and bone.cmd.details[it.name]) or nil
    list[#list + 1] = style.finish(widgets.press({
      direction = "row", gap = 10, align = "center", height = 34, padding = { 0, 10 }, radius = style.radius.md,
      bg = on and "Selection" or nil, tooltip = tip,
      hover = not on and { bg = "Selection" } or nil,
      on_hover = function(hovered)
        if hovered and menu.selected ~= i then
          menu.selected = i
          bone.gui.invalidate()
        end
      end,
      { text = argument and it.name or "/" .. it.name, size = style.size.body, width = not argument and 130 or nil,
        wrap = false, text_overflow = "ellipsis", shrink = argument and 1 or 0 },
      { text = it.desc or "", hl = on and "Muted" or "Dim", size = style.size.body, grow = 1, width = 0,
        wrap = false, text_overflow = "ellipsis" },
    }, function() menu.selected = i; menu.complete() end, nil, false))
  end
  local keys = widgets.hints("↑↓ move · enter run · tab complete · esc close")
  keys.height, keys.padding, keys.margin = 36, { 0, 14 }, { 6, -6, 0, -6 }
  keys.border, keys.border_color = { 1, 0, 0, 0 }, "WinSeparator"
  list[#list + 1] = style.finish(keys)
  return { position = "absolute", left = 0, right = 0, bottom = "100%", z = 5, padding = { 0, 0, 6, 0 }, list }
end

local function stop(session)
  if session.session_id then bone.request("turn/cancel", { session_id = session.session_id }) end
end

local usage = require("bone.usage")

local function ring(fraction)
  local draw = bone.gui.draw
  local f = math.max(0, math.min(1, fraction))
  return {
    width = 14, height = 14, shrink = 0,
    canvas = { draw = function()
      local out = { draw.circle({ x = 7, y = 7, r = 5.5, stroke = "PromptBorder", width = 2 }) }
      if f > 0 then
        local pts, steps = {}, math.max(2, math.ceil(f * 40))
        for i = 0, steps do
          local a = -math.pi / 2 + (i / steps) * f * 2 * math.pi
          pts[#pts + 1] = { 7 + 5.5 * math.cos(a), 7 + 5.5 * math.sin(a) }
        end
        out[#out + 1] = draw.polyline({ points = pts, color = f > 0.85 and "WarningMsg" or "Muted", width = 2 })
      end
      return out
    end },
  }
end

local wheel = 0
local function model_wheel(dy)
  local notch = 50 * ((bone.o and bone.o.wheel_speed) or 1)
  wheel = wheel + (dy or 0)
  if math.abs(wheel) < notch then return end
  local step = wheel > 0 and -1 or 1
  wheel = 0
  require("bone.models").cycle(step)
end

local function toolbar(opts, running, empty, has_ghost)
  local session = opts.session
  local id = session and session.session_id
  local u = usage.of(id)
  local muted = (bone.hl.get("Muted") or {}).fg and "Muted" or "Dim"
  local narrow, compact = opts.width and opts.width < 420, opts.width and opts.width < 240
  local bar = { direction = "row", align = "center", gap = 6, height = 30 }
  bar[#bar + 1] = widgets.icon_button("plus", "Attach files", function()
    if opts.on_focus then opts.on_focus() end
    require("bone.desktop.attach").pick()
  end, { box = 28, size = 16, hl = muted, radius = style.radius.md, id = not opts.chat and "composer-attach" or nil })
  if u.model and u.model ~= "" and not compact then
    local full_name = require("bone.models").label(u.provider, u.model)
    local provider_prefix = (u.provider and u.provider ~= "") and (full_name .. " · ") or ""
    local button = style.finish({
      direction = "row", align = "center", gap = 6, height = 28, padding = { 0, 8 }, radius = style.radius.md,
      shrink = 1, min_width = 56, id = not opts.chat and "composer-model" or nil,
      tooltip = provider_prefix .. "Switch the model (/model); scroll or " .. keylabel.for_action("next_model") .. " for the next",
      on_scroll = function(dy) if opts.on_focus then opts.on_focus() end model_wheel(dy) end,
      icons.node("model", { size = 13, hl = "Dim" }),
      { text = u.model, size = style.size.small, hl = muted, wrap = false, text_overflow = "ellipsis", shrink = 1 },
      icons.node("chevron_down", { size = 12, hl = "Dim" }),
    })
    bar[#bar + 1] = widgets.press(button, function() if opts.on_focus then opts.on_focus() end require("bone.models").pick() end)
  end
  local elapsed = statusbar.elapsed(session)
  local waiting = id and require("bone.chats").waiting(id)
  if waiting then
    bar[#bar + 1] = {
      direction = "row", gap = 6, align = "center", margin = { 0, 0, 0, 4 }, shrink = 1,
      { width = 18, height = 18, justify = "center", align = "center", shrink = 0,
        widgets.status_dot("waiting", { size = 7, tooltip = false }) },
      { text = "Waiting for you", hl = "SessionWaiting", size = style.size.small, wrap = false,
        text_overflow = "ellipsis", shrink = 1 },
    }
  elseif running then
    bar[#bar + 1] = {
      direction = "row", gap = 6, align = "center", margin = { 0, 0, 0, 4 }, shrink = 1,
      widgets.spinner(18),
      { text = "Working" .. (elapsed and (" · " .. bone.util.duration(elapsed)) or ""),
        hl = muted, size = style.size.small, wrap = false, text_overflow = "ellipsis", shrink = 1 },
    }
  end
  bar[#bar + 1] = { grow = 1 }
  nodes.append(bar, slot("composer.tools", opts))
  if has_ghost and not narrow then
    bar[#bar + 1] = {
      text = keylabel.format("tab") .. " to accept", size = style.size.micro, hl = "Dim", wrap = false,
      margin = { 0, 6, 0, 0 },
    }
  end
  if (u.curr or 0) > 0 and not compact then
    local function k(n) return (bone.util.tokens(n):gsub("%.0([km])$", "%1")) end
    local label = k(u.curr) .. (u.limit and u.limit > 0 and (" / " .. k(u.limit)) or "")
    local used = (u.input or 0) + (u.output or 0)
    local tip = bone.util.tokens(u.curr) .. " in context"
      .. (used > 0 and (" · " .. bone.util.tokens(used) .. " used") or "")
      .. ((u.input or 0) > 0 and string.format(" · %.0f%% cached", (u.cached or 0) / u.input * 100) or "")
    bar[#bar + 1] = {
      direction = "row", align = "center", gap = 6, margin = { 0, 6, 0, 0 }, tooltip = tip,
      (u.limit and u.limit > 0) and ring(u.curr / u.limit) or nil,
      not (narrow and u.limit and u.limit > 0) and
        { text = label, size = style.size.micro, font = "mono", hl = "Dim", wrap = false } or nil,
    }
  end
  local fg = (bone.hl.get("Normal") or {}).fg and "Normal" or "InputText"
  local fill = style.alpha(fg, "ff", "fg", "#ededed")
  local ink = style.alpha("Normal", "ff", "bg", "#000000")
  if running then
    bar[#bar + 1] = widgets.press(style.finish({
      width = 30, height = 30, radius = 15, bg = fill, justify = "center", align = "center",
      tooltip = "Stop (ctrl+c)", hover = { opacity = 0.85 },
      icons.node("stop", { size = 14, hl = ink, width = 2 }),
    }), function() stop(session) end, nil, false)
  else
    bar[#bar + 1] = widgets.press(style.finish({
      width = 30, height = 30, radius = 15, bg = fill, justify = "center", align = "center",
      opacity = empty and 0.3 or 1, tooltip = "Send (enter)",
      hover = not empty and { opacity = 0.85 } or nil,
      icons.node("arrow_up", { size = 15, hl = ink, width = 2 }),
    }), function()
      if opts.chat then if opts.on_focus then opts.on_focus() end return end
      if not empty then bone.action("submit") end
    end, nil, false)
  end
  return bar
end

local function prompt_line(name, ctx)
  local v = type(bone.ui.prompt) == "table" and bone.ui.prompt[name] or nil
  if type(v) == "function" then
    local ok, r = pcall(v, ctx)
    v = ok and r or nil
  end
  if type(v) == "string" then return { v } end
  if type(v) ~= "table" then return nil end
  local spans = {}
  for _, s in ipairs(v) do
    if type(s) == "string" or (type(s) == "table" and s.fill == nil) then spans[#spans + 1] = s end
  end
  return #spans > 0 and spans or nil
end

local function spans_text(spans)
  local out = {}
  for _, s in ipairs(spans) do out[#out + 1] = type(s) == "string" and s or (s.text or s[1] or "") end
  return table.concat(out)
end

local function max_rows()
  local p = type(bone.ui.prompt) == "table" and bone.ui.prompt or {}
  if tonumber(p.max) then return tonumber(p.max) end
  local ok, info = pcall(bone.o.info, "prompt_max_height")
  if ok and info and info.value ~= info.default then return info.value end
  return 8
end

local function active_ghost(opts, text, running)
  if opts.chat then return false end
  return menu.ghost(text, opts.session, running) ~= nil
end

function M.node(opts)
  local running = opts.session and opts.session.running
  local text = bone.prompt.get()
  local ctx = { text = text, empty = text == "", focused = not opts.chat, running = running or false,
    session = opts.session }
  local custom_placeholder = prompt_line("placeholder", ctx)
  local has_ghost = active_ghost(opts, text, running)
  local ok, mode = pcall(function() return bone.o.queue_mode end)
  local steer = not ok or mode ~= "next"
  local placeholder = custom_placeholder and spans_text(custom_placeholder)
    or (running and (steer and "Add to this turn…" or "Queue for next turn…")
      or "Ask bone, or type / for commands")
  local prefix = not opts.chat and prompt_line("prefix", ctx) or nil
  local p = type(bone.ui.prompt) == "table" and bone.ui.prompt or {}
  local rows = max_rows()
  local compact = opts.width and opts.width < 240
  local field_placeholder = placeholder
  if compact then
    field_placeholder = opts.width < 96 and "…" or (running and (steer and "Steer…" or "Queue…") or "Ask bone…")
  end
  local field = { direction = "row", gap = 8, align = "start", padding = compact and { 0, 4, 0, 4 } or { 4, 8, 4, 8 },
    { input = not opts.chat, placeholder = field_placeholder,
      text_input = opts.chat and { value = bone.gui.draft(opts.chat), placeholder = field_placeholder, multiline = true, max_rows = rows, read_only = true } or nil,
      size = style.size.text, min_rows = tonumber(p.min), max_rows = rows, hl = "InputText", grow = 1, width = 0,
      id = "composer-input" .. (opts.chat or "") },
  }
  if prefix and #prefix > 0 then
    table.insert(field, 1, { spans = prefix, size = style.size.text, hl = "UserPrompt", wrap = false })
  end
  local over = slot("composer.field", opts)
  local card = {
    id = opts.chat and ("prompt:" .. opts.chat) or "prompt", bg = "InputBackground", border = 1,
    border_color = (#over == 0 and not opts.chat and not bone.ui.panel.focused() and bone.keymap.current() == "main"
      and (bone.gui.focused() or "composer-input") == "composer-input") and "PromptBorderFocus" or "PromptBorder",
    radius = style.radius.round, padding = compact and { 8, 8, 8, 8 } or { 14, 16, 14, 16 },
    direction = "column", gap = compact and 6 or 8, shadow = style.shadow.card,
    on_press = opts.chat and opts.on_focus or nil,
  }
  nodes.append(card, #over > 0 and over or { field })
  card[#card + 1] = toolbar(opts, running, text == "", has_ghost)
  style.finish(card)
  local col = { direction = "column" }
  nodes.append(col, slot("composer.above", opts))
  col[#col + 1] = not opts.chat and attachments() or nil
  col[#col + 1] = card
  col[#col + 1] = not opts.chat and suggestions() or nil
  nodes.append(col, slot("composer.below", opts))
  return col
end

return M
