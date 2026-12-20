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

if package.config:sub(1, 1) == "/" then
  local source, dir, by, removed = catalog.source, bone.config_dir, {}, nil
  bone.fs.write(dir .. "/plugins/p/x", "x")
  bone.fs.write(dir .. "/plugins/mine/manifest.json", "{}")
  bone.fs.write(dir .. "/plugins/_disabled/manifest.json", "{}")
  bone.fs.write(dir .. "/source/catalog.json", bone.json.encode({
    { name = "p", files = { { path = "../p/x", sha256 = bone.sha256("x") } } },
  }))
  catalog.source = function() return dir .. "/source" end
  catalog.index(function(entries) for _, e in ipairs(entries) do by[e.name] = e end end)
  catalog.source = source
  eq(by.p.state, "update", "a path out of the package is not read")
  eq(by.mine.state, "local", "an installed plugin the catalog does not list is local")
  eq(by._disabled, nil, "a disabled plugin is not listed as local")
  catalog.remove("mine", function(ok) removed = ok end)
  eq(removed, true, "and can be removed")
end
