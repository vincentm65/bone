local made = {}
local root = bone.config_dir .. "/plugins/"

local function plugin(name, chat, view)
  assert(bone.fs.write(root .. name .. "/view.lua", view))
  assert(bone.fs.write(root .. name .. "/ui.lua", ('require("bone.show")(%q)'):format(chat)))
  bone.plugin.load(name)
end

local function read(name)
  local f = assert(io.open(root .. name .. "/panel.txt"))
  local text = f:read("*a")
  f:close()
  return text
end

local function hidden(name) return bone.ui.panel.get(name):info().hidden end

bone.fs.mkdir(root .. "tmp-good")
bone.fs.mkdir(root .. "tmp-broken")
bone.fs.mkdir(root .. "tmp-unknown")
bone.request("session/create", {}, function(r) made.a = r.session_id end)
bone.request("session/create", {}, function(r) made.b = r.session_id end)

return {
  function()
    __wait = function() return made.a ~= nil and made.b ~= nil end
  end,
  function()
    bone.api.open_session(made.a)
    __wait = function() return (bone.chat.session() or {}).session_id == made.a end
  end,
  function()
    plugin("tmp-good", made.a, [[return { title = "Good", size = 24, view = function()
      return { kind = "text", text = "hello panel" }
    end }]])
    eq(read("tmp-good"), "hello panel\n", "the panel as text")
    eq(hidden("tmp-good"), false, "shown in its chat")

    plugin("tmp-broken", made.a, "return {")
    assert(read("tmp-broken"):find("^ERROR: .*view.lua:1:"), "a syntax error is reported")
    eq(bone.ui.panel.get("tmp-broken"), nil, "and nothing opens")

    plugin("tmp-unknown", made.a, [[return { view = function() return { kind = "pie" } end }]])
    assert(read("tmp-unknown"):find("^ERROR: unknown element"), "so is an unknown element")

    bone.api.open_session(made.b)
    __wait = function() return hidden("tmp-good") end
  end,
  function()
    bone.request("session/delete", { session_id = made.a }, function() end)
    __wait = function() return bone.fs.list(root .. "tmp-good") == nil end
  end,
}
