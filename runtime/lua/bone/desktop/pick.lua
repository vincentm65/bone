local M = {}

local md = require("bone.desktop.markdown")
local nodes = require("bone.nodes")
local style = require("bone.nodes.style")
local widgets = require("bone.nodes.widgets")
local note, entry, hints = widgets.note, widgets.entry, widgets.hints

function M.select(page)
  local st, opts = page.st, page.opts

  local function node()
    local list = page.matches()
    st.sel = math.max(1, math.min(st.sel, math.max(#list, 1)))
    local top = { direction = "column", shrink = 0,
      widgets.dialog_head(opts.prompt or "Choose", { close = function() page.finish(nil) end }),
      widgets.search_box(st.query, { typing = st.query ~= "" }),
    }
    local items = {}
    if st.loading then
      items[#items + 1] = note("Loading…", { 4, 4 })
    elseif #list == 0 then
      items[#items + 1] = note(#st.items == 0 and (opts.empty or "Nothing to pick") or "No matches", { 4, 4 })
    end
    local selected
    for i, m in ipairs(list) do
      if m.section and m.section ~= (list[i - 1] or {}).section then
        items[#items + 1] = widgets.heading(m.section)
      end
      local remove = opts.on_delete and not m.create and function() st.armed = nil opts.on_delete(m.item, m.index) end
      items[#items + 1] = entry(i == st.sel, { { direction = "row", align = "center", gap = 8,
        { text = m.text, hl = "Normal", bold = i == st.sel, size = style.size.body, grow = 1, width = 0 },
        remove and st.armed == m.item and widgets.delete_button(opts.footer, remove) or nil } }, function() page.finish(m) end)
      items[#items].on_secondary = remove and function() st.armed = m.item bone.ui.update(page.id, {}) end or nil
      if i == st.sel then selected = #items end
    end
    local footer = opts.footer == nil and "↑↓ move · enter open · esc close" or opts.footer
    return style.as_dialog({ direction = "column", grow = 1, top, widgets.list("select:" .. page.id, items, selected,
      { estimate = 28, footer = footer and hints(footer) or nil }) })
  end

  return { node = node }
end

function M.pager(page)
  local opts = page.opts
  local list

  local function node()
    list = "pager:" .. page.id
    local content = page.content()
    local body
    if type(content) == "string" then
      body = { direction = "column", size = md.text_size, padding = { 0, 10 } }
      nodes.append(body, md.nodes(content, nil, { id = list }))
    elseif type(content) == "table" and content.kind then
      body = { direction = "column", padding = { 0, 10 }, require("bone.elements").node(content, {}, {}, false) }
    else
      body = require("bone.nodes").lines_node(content)
      body.padding = { 0, 10 }
    end
    local view = widgets.list(list, { body }, nil, { fit = true, footer = hints("↑↓ scroll · esc close") })
    if not opts.title then return view end
    return { direction = "column", grow = 1, fit = true,
      widgets.dialog_head(opts.title, { close = page.close }), view }
  end

  local function on_key(k)
    local at = bone.gui.scroll_info(list or "") or { offset = 0, viewport = 0 }
    local by = ({ up = -40, k = -40, wheelup = -40, down = 40, j = 40, wheeldown = 40 })[k]
    if k == "esc" or k == "q" or k == "ctrl+c" then
      page.close()
    elseif by then
      bone.gui.scroll(list, math.max(0, at.offset + by))
    elseif k == "pageup" or k == "pagedown" or k == "space" then
      bone.gui.scroll(list, math.max(0, at.offset + (k == "pageup" and -1 or 1) * at.viewport * 0.9))
    elseif k == "home" or k == "g" then
      bone.gui.scroll(list, "top")
    elseif k == "end" or k == "G" then
      bone.gui.scroll(list, "end")
    else
      return false
    end
    return true
  end

  return { node = node, on_key = on_key }
end

return M
