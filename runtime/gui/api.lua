local api = bone._api

bone.gui = {
  window = function(spec)
    api("gui_window", spec or {})
  end,
  window_info = function()
    return api("gui_window_info")
  end,
  view = function(fn)
    api("gui_view", fn)
  end,
  scroll = function(id, to)
    api("gui_scroll", id, to)
  end,
  scroll_info = function(id)
    return api("gui_scroll_info", id)
  end,
  rect = function(id)
    return api("gui_rect", id)
  end,
  draft = function(chat)
    return api("gui_draft", chat)
  end,
  invalidate = function(ms)
    api("gui_invalidate", ms)
  end,
  status = function()
    return api("gui_status")
  end,
  status_clear = function()
    api("gui_status_clear")
  end,
  fallback = function(fn)
    api("gui_fallback", fn)
  end,
  scroll_item = function(id, index, at)
    return api("gui_scroll_item", id, index, at)
  end,
  popups = function()
    return api("gui_popups")
  end,
  font = function(name, path)
    api("gui_font", name, path)
  end,
  input_text = function(id)
    return api("gui_input_text", id)
  end,
  set_input_text = function(id, text)
    api("gui_input_set", id, text)
  end,
  focus = function(id)
    api("gui_focus", id)
  end,
  focused = function()
    return api("gui_focused")
  end,
  notify = function(title, body)
    api("gui_notify", title, body)
  end,
  open_file = function(opts, then_)
    api("gui_open_file", opts or {}, then_)
  end,
  save_file = function(opts, then_)
    api("gui_save_file", opts or {}, then_)
  end,
  library = {
    info = function()
      return api("gui_library_info")
    end,
    use = function(name)
      api("gui_library_use", name)
    end,
  },
}

bone.gui.panel_node = function(id)
  return api("gui_panel_node", id)
end

bone.gui.fallback(function(ctx)
  return {
    bg = "#161616", padding = 28, direction = "column", gap = 10,
    { text = "bone has no working view", size = 20, bold = true, color = "#ffffff" },
    { text = ctx.error or "", color = "#ffb0b7", size = 14, selectable = true, font = "mono" },
    { text = "Fix the file named above and save it: the window reloads when you come back to it. /gui use standard goes back to the built-in one.",
      color = "#9a9a9a", size = 13 },
  }
end)

local slots, seq = {}, 0
bone.gui.slots = {
  add = function(name, spec)
    assert(type(spec) == "table" and spec.node ~= nil, "a slot needs a node")
    local list = slots[name] or {}
    slots[name] = list
    seq = seq + 1
    spec.id = spec.id or ("slot" .. seq)
    for i, s in ipairs(list) do
      if s.id == spec.id then table.remove(list, i) break end
    end
    spec.seq = seq
    list[#list + 1] = spec
    table.sort(list, function(a, b)
      if (a.order or 0) ~= (b.order or 0) then return (a.order or 0) < (b.order or 0) end
      return a.seq < b.seq
    end)
    bone.gui.invalidate()
    return spec.id
  end,
  remove = function(name, id)
    for i, s in ipairs(slots[name] or {}) do
      if s.id == id then table.remove(slots[name], i) bone.gui.invalidate() return true end
    end
    return false
  end,
  nodes = function(name, ctx)
    local out = {}
    for _, s in ipairs(slots[name] or {}) do
      local node = s.node
      if type(node) == "function" then
        local ok, r = pcall(node, ctx or {})
        if not ok then
          if not s.failed then bone.notify("slot " .. name .. "/" .. s.id .. ": " .. tostring(r), "error") end
          s.failed = true
          r = nil
        else
          s.failed = nil
        end
        node = r
      end
      if type(node) == "table" then out[#out + 1] = node end
    end
    return out
  end,
  list = function(name)
    local out = {}
    for _, s in ipairs(slots[name] or {}) do out[#out + 1] = s.id end
    return out
  end,
}

bone.gui.draw = setmetatable({}, {
  __index = function(_, op)
    return function(shape)
      shape.op = op
      return shape
    end
  end,
})
