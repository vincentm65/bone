local M = {}

local style = require("bone.nodes.style")
local widgets = require("bone.nodes.widgets")
local entry, button, field, hints = widgets.entry, widgets.button, widgets.field, widgets.hints

local STEPS = { provider = 1, details = 2, packages = 3 }
local NAMES = { "Provider", "Details", "Plugins" }
local SPARKLE = 1.6

local function brand()
  local B = require("bone.setup").BRAND
  local dark = style.dark()
  return {
    ink = B.ink, cream = B.cream, sand = B.sand, slate = B.slate,
    accent = dark and B.cream or B.ink, soft = dark and B.sky or B.slate,
    line = style.alpha("PromptBorder", "ff", "fg", "#3a3a3a"),
  }
end

local function mark(side, moving)
  local b = brand()
  local k = side / 824
  local function at(v) return (v - 100) * k end
  local wl, wt, wr, wb = at(401.6), at(473.6), at(622.3), at(688.2)
  return {
    width = side, height = side, shrink = 0,
    canvas = { fps = moving and 30 or nil, draw = function(ctx)
      local d = bone.gui.draw
      local out = {
        d.rect({ x = 0, y = 0, w = side, h = side, fill = b.ink, radius = 185 * k }),
        d.rect({ x = 0.5, y = 0.5, w = side - 1, h = side - 1, stroke = b.cream .. "1a", width = 1, radius = 185 * k }),
        d.rect({ x = at(298), y = at(232), w = at(401.6) - at(298), h = at(792) - at(232), fill = b.cream,
          radius = 6 * k }),
        d.rect({ x = at(298), y = at(370), w = at(726) - at(298), h = at(792) - at(370), fill = b.cream,
          radius = 103 * k }),
        d.rect({ x = wl, y = wt, w = wr - wl, h = wb - wt, fill = b.sand, radius = 6 * k }),
      }
      local m, period = 1.3, (wr - wl) * 0.62
      local band = period * 0.42
      local phase = moving and (ctx.time * period * 0.8) % period or 0
      local u = -(wb - wt) / m - period + phase
      while u < wr - wl do
        for o = 0, band, 0.7 do
          local c = wt - m * (wl + u + o)
          local x1 = math.max(wl, (wt - c) / m)
          local x2 = math.min(wr, (wb - c) / m)
          if x2 > x1 then
            out[#out + 1] = d.line({ x1 = x1, y1 = c + m * x1, x2 = x2, y2 = c + m * x2, color = b.slate, width = 1 })
          end
        end
        u = u + period
      end
      return out
    end },
  }
end

local function sparkle(st)
  if not st.done_at or st.failed or bone.now() - st.done_at > SPARKLE * 1000 then return nil end
  local b = brand()
  local colors = { b.accent, b.soft, b.sand }
  return {
    position = "absolute", left = 0, right = 0, top = -12, bottom = -12, z = 1,
    canvas = { fps = 30, draw = function(ctx)
      local age = (bone.now() - st.done_at) / 1000
      if age > SPARKLE then return {} end
      local d, out = bone.gui.draw, {}
      local fade = 1 - age / SPARKLE
      local grow = math.min(age / 0.3, 1)
      for i = 1, 18 do
        local x = (i * 0.618034 % 1) * ctx.width
        local y = ctx.height * (0.35 + (i * 0.377 % 0.5)) - age * (18 + (i % 4) * 9)
        local color = ("%s%02x"):format(colors[i % 3 + 1], math.floor(fade * 230))
        local r = (1.2 + (i % 3) * 0.9) * grow
        if i % 3 == 0 then
          out[#out + 1] = d.line({ x1 = x - r * 2, y1 = y, x2 = x + r * 2, y2 = y, color = color, width = 1.2 })
          out[#out + 1] = d.line({ x1 = x, y1 = y - r * 2, x2 = x, y2 = y + r * 2, color = color, width = 1.2 })
        else
          out[#out + 1] = d.circle({ x = x, y = y, r = r, fill = color })
        end
      end
      return out
    end },
  }
end

local function stepper(st)
  local at = STEPS[st.step]
  if not at then return nil end
  local b = brand()
  local row = { direction = "row", align = "center", gap = 8, shrink = 0 }
  for i, name in ipairs(NAMES) do
    if i > 1 then row[#row + 1] = { width = 14, height = 1, bg = b.line } end
    local done, on = i < at, i == at
    row[#row + 1] = {
      direction = "row", align = "center", gap = 6,
      { width = 7, height = 7, radius = 4, transition = style.motion.slow,
        bg = done and style.alpha("Success", "ff", "fg", b.soft) or on and b.accent or nil,
        border = (not done and not on) and 1 or nil, border_color = b.line },
      { text = name, size = style.size.small, hl = on and "Normal" or "Dim", medium = on, wrap = false },
    }
  end
  return row
end

local function header(st, opts)
  local f = st.form or {}
  local name = (f.name or "") ~= "" and f.name or "your provider"
  local title, sub, hl, size = nil, nil, "Normal", style.size.title
  if st.step == "applying" then
    title, sub = "Setting things up", "Saving " .. name .. " and checking that it answers."
  elseif st.step == "done" and st.failed then
    title, sub, hl = "Not working yet", "bone could not talk to " .. name .. " yet; here is what happened.", "ErrorMsg"
  elseif st.step == "done" then
    title, sub, size = "You're all set", "bone is connected to " .. name .. ". Ask it anything.", style.size.display
  elseif st.step == "provider" then
    title = opts.first_run and "Welcome to bone" or "Choose a provider"
    size = opts.first_run and style.size.display or size
    sub = "Pick the model bone talks to. /setup brings this back any time."
  elseif st.step == "details" then
    title, sub = "Connect " .. ((f.name or "") ~= "" and f.name or "a provider"), "Check the details, then continue."
  else
    title, sub = "Add plugins", "Optional. The recommended ones are checked; /catalog has them all later."
  end
  return {
    direction = "column", gap = 14, padding = { 0, style.inset + 4 }, margin = { 0, 0, 14, 0 }, shrink = 0,
    stepper(st),
    {
      direction = "row", align = "center", gap = 16,
      mark(48, st.step == "applying"),
      {
        direction = "column", grow = 1, width = 0, gap = 4, id = "setup-title:" .. st.step,
        transition = style.appear(6),
        { text = title, hl = hl, bold = true, size = size, letter_spacing = -0.3 },
        { text = sub, hl = "Dim", size = style.size.body },
      },
    },
    sparkle(st),
  }
end

local function section(text)
  return widgets.heading(text:sub(1, 1):upper() .. text:sub(2))
end

local function paragraph(text, hl)
  return { text = text, hl = hl or "Normal", size = style.size.body, padding = { 2, style.inset }, margin = { 0, 0, 6, 0 } }
end

local function dot(tone, size)
  local s = size or 6
  return { width = s, height = s, radius = s / 2, shrink = 0, bg = style.alpha(tone, "ff", "fg", "#888888") }
end

local function pulse(label)
  local b = brand()
  return {
    direction = "row", align = "center", gap = 12,
    {
      width = 120, height = 3, shrink = 0,
      canvas = { fps = 30, draw = function(ctx)
        local d = bone.gui.draw
        local x = ((ctx.time * 0.7) % 1.4 - 0.2) * ctx.width
        return {
          d.rect({ x = 0, y = 0, w = ctx.width, h = 3, fill = b.line, radius = 1.5 }),
          d.rect({ x = math.max(x - 18, 0), y = 0, w = math.max(math.min(36, ctx.width - x + 18, x + 18), 0), h = 3,
            fill = b.accent, radius = 1.5 }),
        }
      end },
    },
    { text = label, hl = "Dim", size = style.size.small },
  }
end

local function reply_card(r, streaming)
  local setup = require("bone.setup")
  local label = r.who .. ((r.model or "") ~= "" and (" · " .. r.model) or "")
  local text = (r.text:gsub("%s+", " "):gsub("^ ", ""))
  return widgets.card({
    id = "setup-reply", transition = style.appear(8), gap = 10, padding = { 14, 18 },
    margin = { 8, style.inset, 10, style.inset },
    {
      direction = "row", align = "center", gap = 8,
      mark(16),
      { text = label, hl = "Dim", size = style.size.small, grow = 1, width = 0, wrap = false, text_overflow = "ellipsis" },
      r.ms and { text = "replied in " .. setup.took(r.ms), hl = "Dim", size = style.size.small, wrap = false } or nil,
    },
    text == "" and pulse("waiting for " .. ((r.model or "") ~= "" and r.model or r.who))
      or { text = text .. (streaming and " ▍" or ""), hl = "Normal", size = style.size.text, line_height = 22,
        selectable = true },
  })
end

function M.view(page)
  local st = page.st
  local setup = require("bone.setup")

  local function click(i)
    return function()
      if st.sel == i then page.on_key("enter") else st.sel = i end
    end
  end
  local function press(key) return function() page.on_key(key) end end
  local function activate(i)
    return function()
      if st.edit and st.sel == i then return end
      if st.edit then page.on_key("enter") end
      st.sel = i
      page.on_key("enter")
    end
  end

  local function node()
    local b = brand()
    local items, buttons, notes = {}, {}, {}
    local selected
    local function add(n, on)
      items[#items + 1] = { direction = "column", id = ("setup:%s:%d"):format(st.step, #items + 1),
        transition = style.appear(6), n }
      if on then selected = #items end
    end
    local function note(text, hl)
      notes[#notes + 1] = { text = text, hl = hl or "Dim", size = style.size.caption, padding = { 2, 0 } }
    end

    if st.step == "applying" or st.step == "done" then
      local done = st.step == "done"
      local ok = done and not st.failed
      for _, e in ipairs(st.log) do
        if not ok or e.state == "error" then
          local active, failed = e.state == "active", e.state == "error"
          add({ direction = "row", gap = 8, align = "center", padding = { 3, style.inset },
            active and { width = 14, height = 14, shrink = 0, widgets.spinner(14) }
              or widgets.mark(failed and "failed" or "done"),
            { text = e.text, hl = active and "Normal" or failed and "ErrorMsg" or "Dim", size = style.size.body,
              grow = 1, width = 0 } })
        end
      end
      if not done then
        if st.checking and st.reply then add(reply_card(st.reply, true)) end
      elseif st.failed then
        local next_step = setup.next_step(st.failed, st.form)
        local said = setup.server_said(st.failed, st.form)
        add({ height = 6 })
        if said then add(paragraph(said, "Dim")) end
        if next_step then add(paragraph(next_step)) end
        buttons = { button("Close anyway", press("esc")), button("Go back and fix it", press("enter"), true) }
      else
        if st.reply and st.reply.text ~= "" then add(reply_card(st.reply)) end
        local rows = { direction = "column", gap = 8, padding = { 14, 18 }, margin = { 4, style.inset, 14, style.inset } }
        for _, kv in ipairs(setup.summary(st)) do
          rows[#rows + 1] = { direction = "row", gap = 12,
            { text = kv[1], hl = "Dim", size = style.size.body, width = 80, shrink = 0 },
            { text = kv[2], hl = "Normal", size = style.size.body, grow = 1, width = 0 } }
        end
        add(widgets.surface(rows))
        add(section("Try asking"))
        local chips = { direction = "row", flex_wrap = true, gap = 8, row_gap = 8, padding = { 2, style.inset } }
        for i, prompt in ipairs(st.first_prompts) do
          local on = i == st.sel
          chips[#chips + 1] = widgets.press(style.finish({
            text = prompt, hl = "Normal", size = style.size.body, wrap = false, padding = { 7, 14 },
            radius = style.radius.round, border = 1, border_color = on and b.accent .. "aa" or "PromptBorder",
            bg = on and "Selection" or nil, hover = { border_color = b.accent .. "66" },
          }), click(i), nil, false)
        end
        add(chips, true)
        buttons = { button("Close", press("esc")) }
      end
    elseif st.step == "provider" then
      if st.detecting then
        add({ direction = "row", align = "center", gap = 8, padding = { 2, style.inset }, margin = { 0, 0, 6, 0 },
          widgets.spinner(12),
          { text = "Looking for CLIs, API keys and servers on this machine…", hl = "Dim", size = style.size.small } })
      end
      local list = page.rows()
      st.sel = math.max(1, math.min(st.sel, math.max(#list, 1)))
      local function logo(r, size)
        local key = r.found and (r.found.preset or r.found.name) or r.saved and r.saved.name
          or r.preset and setup.PRESETS[r.preset].name
        local path = require("bone.desktop.logos").path(key, style.dark())
        if not path then return mark(size) end
        return { width = size, height = size, shrink = 0, image = { path = path, width = 64, height = 64, fit = "contain" } }
      end
      local function card(i)
        local r = list[i]
        if not r then return { grow = 1, width = 0 } end
        local on = i == st.sel
        local name, aside = setup.row_parts(r)
        local _, loop = setup.loop_parts(st, r)
        local status, tone
        if r.found then status, tone = setup.found_status(r.found) end
        local switch = loop and widgets.segmented({ "bone's loop", "its own loop" }, loop == "own" and 2 or 1,
          function(n)
            st.sel, st.loop[r.loop] = i, n == 2 and "own" or nil
          end, { margin = { 8, 0, 0, 0 } }) or nil
        local hero = r.found ~= nil
        return widgets.press(style.finish({
          grow = 1, width = 0, direction = "row", align = "center", gap = hero and 14 or 12,
          padding = hero and { 14, 16 } or { 10, 14 },
          radius = style.radius.xl, border = 1,
          border_color = on and b.accent .. "99" or "PromptBorder",
          bg = on and "Selection" or nil,
          gradient = (hero and not on) and { angle = 180, stops = { b.cream .. "0c", b.cream .. "00" } } or nil,
          shadow = on and { blur = 24, dy = 8, color = style.dark() and "#00000080" or "#0000001f" } or nil,
          hover = not on and { border_color = b.accent .. "44" } or nil,
          logo(r, hero and 30 or 22),
          {
            grow = 1, width = 0, direction = "column", gap = 3,
            {
              direction = "row", align = "center", gap = 8,
              { text = name, hl = "Normal", medium = true, size = hero and style.size.text or style.size.body,
                grow = 1, width = 0, wrap = false, text_overflow = "ellipsis" },
              status and { direction = "row", align = "center", gap = 6, shrink = 0, dot(tone),
                { text = status, hl = "Dim", size = style.size.small, wrap = false } } or nil,
            },
            { text = aside, hl = "Dim", size = style.size.small, wrap = false, text_overflow = "ellipsis",
              font = r.found and "mono" or nil },
            switch,
          },
        }), click(i), nil, false)
      end
      local i = 1
      while i <= #list do
        local r = list[i]
        if r.group ~= (list[i - 1] or {}).group then add(section(r.group)) end
        local pair = list[i + 1] and list[i + 1].group == r.group
        add({ direction = "row", gap = 10, padding = { 0, style.inset - 4 }, margin = { 0, 0, 10, 0 },
          card(i), pair and card(i + 1) or card(nil) }, st.sel == i or (pair and st.sel == i + 1))
        i = i + (pair and 2 or 1)
      end
      if st.note then note(st.note[1], st.note[2] and "ErrorMsg") end
      for _, p in ipairs(st.broken or {}) do
        note("Plugin " .. p.name .. " was not loaded: " .. setup.plain_error(p.error), "ErrorMsg")
      end
      buttons = { button("Connect", press("enter"), true) }
      if page.opts.first_run then table.insert(buttons, 1, button("Not now", press("esc"))) end
    else
      local list = page.rows()
      st.sel = math.max(1, math.min(st.sel, math.max(#list, 1)))
      if st.step == "packages" and (st.packages_err or not st.packages) then
        add({ text = st.packages_err and ("The catalog is not reachable (" .. st.packages_err .. "); /catalog later")
          or "Loading the catalog…", hl = "Dim", size = style.size.caption, padding = { 2, 10 }, margin = { 0, 0, 8, 0 } })
      end
      for i, r in ipairs(list) do
        local on = i == st.sel
        if r.group and r.group ~= (list[i - 1] or {}).group then add(section(r.group)) end
        if r.action then
          add({ direction = "row", margin = { 10, 0, 0, 0 }, padding = { 0, style.inset },
            button(r.label, activate(i), true, on) }, on)
        elseif r.package then
          local picked = st.picked[r.package.name]
          add(entry(on, { {
            direction = "row", align = "center", gap = 10,
            widgets.checkbox(picked),
            { grow = 1, direction = "column",
              { text = r.label, hl = "Normal", size = style.size.body },
              { text = r.package.description or "", hl = "Dim", size = style.size.small, margin = { 2, 0, 0, 0 } } },
          } }, activate(i)), on)
        else
          local typed = r.key == "key" and string.rep("•", #(st.edit or "")) or st.edit
          add(field(r.label, on and st.edit and typed or r.value, {
            on = on, editing = on and st.edit ~= nil, selected = on and st.edit_all, click = activate(i), hint = r.hint,
            empty = r.key == "key" and "none" or "empty",
          }), on)
        end
      end
      if st.note then note(st.note[1], st.note[2] and "ErrorMsg") end
    end

    local bar = { direction = "row", align = "center", gap = 8,
      { grow = 1, width = 0, hints(page.hint(), { 0, 0 }) } }
    for _, btn in ipairs(buttons) do bar[#bar + 1] = btn end
    local footer = { direction = "column", gap = 4, padding = { 2, style.inset, 0, style.inset } }
    for _, n in ipairs(notes) do footer[#footer + 1] = n end
    footer[#footer + 1] = bar
    return {
      grow = 1, direction = "row", justify = "center", padding = { 28, 0, 0, 0 },
      { grow = 1, max_width = 780, direction = "column",
        header(st, page.opts),
        widgets.list("setup", items, selected, { estimate = 40, footer = footer }) },
    }
  end

  return { node = node }
end

M.mark, M.brand = mark, brand

return M
