local M = {}

local ZOOM = { 0.5, 0.67, 0.75, 0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3 }

function M.zoom(dir)
  local now, to = tonumber(bone.o.zoom) or 1, 1
  if dir > 0 then
    to = ZOOM[#ZOOM]
    for _, z in ipairs(ZOOM) do if z > now + 0.01 then to = z break end end
  elseif dir < 0 then
    to = ZOOM[1]
    for i = #ZOOM, 1, -1 do if ZOOM[i] < now - 0.01 then to = ZOOM[i] break end end
  end
  bone.o.zoom = to
  bone.settings.set("gui.zoom", to)
  bone.notify(("Zoom %d%%"):format(math.floor(to * 100 + 0.5)))
  bone.gui.invalidate()
end

function M.setup(opts)
  opts = opts or {}
  bone.colorscheme("graphite")
  require("bone.commands")
  require("bone.menu")
  require("bone.keys")
  require("bone.gui")
  require("bone.setup").first_run()
  bone.on("ready", function(ev) if not (ev and ev.reload) then require("bone.update").check() end end)
  require("bone.chats")
  require("bone.background")
  if not opts.plain then require("bone.desktop.views").setup() end

  bone.o.define("font", "", { desc = "monospace font file for the GUI (empty: built in)" })
  bone.o.define("font_size", 14, { desc = "GUI font size in points", type = "number" })
  bone.o.define("zoom", 1, { desc = "GUI zoom, 0.5-3 (1: the system's size)", type = "number" })
  local keylabel = require("bone.keylabel")
  local zoom_keys = {
    [keylabel.binding("zoom_in")] = 1,
    [keylabel.os() == "macos" and "super++" or "ctrl++"] = 1,
    [keylabel.binding("zoom_out")] = -1,
    [keylabel.binding("zoom_reset")] = 0,
  }
  for key, dir in pairs(zoom_keys) do
    bone.keymap.set(key, function() M.zoom(dir) end)
  end
  bone.o.define("font_sans", "", { desc = "proportional font file for the GUI (empty: the system's)" })
  bone.o.define("font_sans_bold", "", { desc = "its bold face (empty: the system's)" })
  bone.o.define("font_sans_italic", "", { desc = "its italic face (empty: the system's)" })

  bone.o.define("scroll_line", 20, { desc = "pixels of chat one scroll-key line moves", type = "number" })
  bone.o.define("wheel_speed", 1.6, { desc = "how far the wheel scrolls, times the system's", type = "number" })
  local corner = not opts.plain
  bone.o.define("widget_radius", corner and 6 or 0, { desc = "corner radius of native widgets, px", type = "number" })
  bone.o.define("window_radius", corner and 8 or 0, { desc = "corner radius of native windows, px", type = "number" })
  bone.o.define("opacity", opts.plain and 1 or 0.9, { desc = "window background opacity, 0-1 (on restart)", type = "number" })

  bone.o.define("titlebar", true, { desc = "draw the title bar in the window's colors on macOS and Windows (on restart)" })

  require("bone.nodes.window").setup({ bare = opts.plain })
end

return M
