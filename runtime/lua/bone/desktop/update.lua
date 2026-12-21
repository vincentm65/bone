local M = {}

local style = require("bone.nodes.style")
local widgets = require("bone.nodes.widgets")

local function header(st)
  local update, look = require("bone.update"), require("bone.desktop.setup")
  local title, sub = update.title(st)
  return {
    direction = "row", align = "center", gap = 16, padding = { 0, style.inset + 4 }, margin = { 0, 0, 18, 0 },
    shrink = 0,
    look.mark(48, st.step == "applying" or st.step == "checking"),
    {
      direction = "column", grow = 1, width = 0, gap = 4, id = "update-title:" .. st.step,
      transition = style.appear(6),
      { text = title, hl = st.failed and "ErrorMsg" or "Normal", bold = true, size = style.size.title,
        letter_spacing = -0.3 },
      { text = sub, hl = "Dim", size = style.size.body },
    },
  }
end

function M.view(page)
  local st = page.st
  local update = require("bone.update")

  local function click(i)
    return function()
      st.sel = i
      page.on_key("enter")
    end
  end

  local function node()
    local b = require("bone.desktop.setup").brand()
    local items, buttons, selected = {}, {}, nil
    local function add(n, on)
      items[#items + 1] = { direction = "column", id = ("update:%s:%d"):format(st.step, #items + 1),
        transition = style.appear(6), n }
      if on then selected = #items end
    end
    local function line(text, hl, o)
      local n = { text = text, hl = hl or "Normal", size = style.size.body, padding = { 2, style.inset } }
      for k, v in pairs(o or {}) do n[k] = v end
      return n
    end

    if st.step == "checking" then
      add({ direction = "row", align = "center", gap = 8, padding = { 2, style.inset }, widgets.spinner(12),
        { text = "Checking…", hl = "Dim", size = style.size.small } })
    elseif st.step == "applying" or st.step == "done" then
      for _, e in ipairs(st.log) do
        local active = e.state == "active"
        add({ direction = "row", gap = 8, align = "center", padding = { 3, style.inset },
          active and { width = 14, height = 14, shrink = 0, widgets.spinner(14) }
            or widgets.mark(e.state == "error" and "failed" or "done"),
          { text = e.text, hl = active and "Normal" or e.state == "error" and "ErrorMsg" or "Dim",
            size = style.size.body, grow = 1, width = 0 } })
      end
      if st.step == "applying" and st.detail then
        add(line(st.detail, "Dim", { size = style.size.small, font = "mono", wrap = false, text_overflow = "ellipsis",
          padding = { 2, style.inset + 22 } }))
      end
      if st.failed then
        add({ height = 6 })
        add(line(st.failed, "ErrorMsg", { selectable = true }))
      end
    else
      local from, to = update.version_line(st)
      if from then
        add(widgets.surface({ direction = "row", align = "center", gap = 12, padding = { 12, 18 },
          margin = { 0, style.inset, 12, style.inset },
          { text = from, hl = "Dim", size = style.size.text, font = "mono" },
          { text = "→", hl = "Dim", size = style.size.text },
          { text = to, hl = "Normal", medium = true, size = style.size.text, font = "mono" } }))
      end
      local changes = st.found.changes or {}
      if st.core and #changes > 0 then
        add(widgets.heading("What changed"))
        for i = 1, math.min(#changes, 30) do
          add({ direction = "row", gap = 8, padding = { 2, style.inset },
            { width = 5, height = 5, radius = 3, shrink = 0, margin = { 7, 0, 0, 0 }, bg = b.soft },
            { text = changes[i], hl = "Normal", size = style.size.body, grow = 1, width = 0 } })
        end
        if #changes > 30 then add(line(("… and %d more"):format(#changes - 30), "Dim")) end
      end
    end

    local list = page.rows()
    st.sel = math.max(1, math.min(st.sel, math.max(#list, 1)))
    local headed = false
    for i, r in ipairs(list) do
      local on = i == st.sel
      if r.plugin then
        if not headed then
          headed = true
          add(widgets.heading("Plugins"))
        end
        add(widgets.entry(on, { {
          direction = "row", align = "center", gap = 10,
          widgets.checkbox(st.picked[r.plugin.name]),
          { grow = 1, direction = "column",
            { text = r.label, hl = "Normal", size = style.size.body },
            { text = r.plugin.description or "", hl = "Dim", size = style.size.small, margin = { 2, 0, 0, 0 } } },
        } }, function()
          st.sel = i
          page.on_key("space")
        end), on)
      else
        buttons[#buttons + 1] = widgets.button(r.label, click(i), #buttons == 0, on)
      end
    end

    local footer = { direction = "column", gap = 4, padding = { 2, style.inset, 0, style.inset } }
    if st.note then
      footer[#footer + 1] = { text = st.note[1], hl = st.note[2] and "ErrorMsg" or "Dim", size = style.size.caption,
        padding = { 2, 0 } }
    end
    local bar = { direction = "row", align = "center", gap = 8,
      { grow = 1, width = 0, widgets.hints(page.hint(), { 0, 0 }) } }
    for k = #buttons, 1, -1 do bar[#bar + 1] = buttons[k] end
    footer[#footer + 1] = bar
    return {
      grow = 1, direction = "row", justify = "center", padding = { 28, 0, 0, 0 },
      { grow = 1, max_width = 780, direction = "column",
        header(st),
        widgets.list("update", items, selected, { estimate = 32, footer = footer }) },
    }
  end

  return { node = node }
end

return M
