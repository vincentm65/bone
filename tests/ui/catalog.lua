local catalog = require("bone.catalog")
local function files(...)
  local out = {}
  for _, p in ipairs({ ... }) do out[#out + 1] = { path = p } end
  return out
end
eq(catalog.supports({ files = files("ui.lua") }), "both", "ui.lua runs in both")
eq(catalog.supports({ files = files("tui.lua", "core.lua") }), "tui", "tui.lua: the TUI")
eq(catalog.supports({ files = files("gui.lua") }), "gui", "gui.lua: the GUI")
eq(catalog.supports({ files = files("tui.lua", "gui.lua") }), "both", "one file each")
eq(catalog.supports({ files = files("core.lua") }), "core", "core only")
eq(catalog.supports({ files = files("tui.lua"), frontends = { "tui", "gui" } }), "both",
  "the entry's frontends list wins")
eq(catalog.supports({ kind = "tui" }), "tui", "a TUI library")

-- (A local source is an absolute path, which this test only has on Unix.)
if package.config:sub(1, 1) == "/" then
  local source, dir, state = catalog.source, bone.config_dir, nil
  bone.fs.write(dir .. "/plugins/p/x", "x")
  bone.fs.write(dir .. "/source/catalog.json", bone.json.encode({
    { name = "p", files = { { path = "../p/x", sha256 = bone.sha256("x") } } },
  }))
  catalog.source = function() return dir .. "/source" end
  catalog.index(function(entries) state = entries[1].state end)
  catalog.source = source
  eq(state, "update", "a path out of the package is not read")
end
