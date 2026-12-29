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

local function runs(name)
  local f = io.open(root .. name .. "/panel.txt")
  local text = f and f:read("*a") or ""
  if f then f:close() end
  return tonumber(text) or 0
end

local function counter(name, chat)
  plugin(name, chat, ([[return { dock = "top", size = 3, every = 1,
    run = 'echo x >> "%s/count"; wc -l < "%s/count"',
    view = function(_, out) return { kind = "text", text = out:match("%%d+") } end }]])
    :format(root .. name, root .. name))
end

local function hidden(name) return bone.ui.panel.get(name):info().hidden end

for _, name in ipairs({ "good", "broken", "unknown", "tried", "lost", "fails", "live", "clock" }) do
  bone.fs.mkdir(root .. "tmp-" .. name)
end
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

    local clicks = [[local picked = "none"
    return { try = { %q }, view = function() return { kind = "column",
      { kind = "bars", items = { { text = "one", value = 1 }, { text = "two", value = 2 } },
        on_press = function(_, item) picked = item.text end },
      { kind = "text", text = "picked " .. picked } } end }]]
    plugin("tmp-tried", made.a, clicks:format("two"))
    local before, after = read("tmp-tried"):match("^(.*)\n\n%-%-%- after pressing two\n(.*)$")
    assert(before and before:find("picked none", 1, true), "the panel as the user sees it")
    assert(after:find("picked two", 1, true), "and as it is after a press")
    plugin("tmp-lost", made.a, clicks:format("three"))
    eq(read("tmp-lost"), "ERROR: try: nothing to press is called three\n", "a name that is not there")

    plugin("tmp-fails", made.a, [[return { run = "echo no such disk >&2; exit 3", view = function() end }]])
    __wait = function() return bone.fs.list(root .. "tmp-fails") and io.open(root .. "tmp-fails/panel.txt") ~= nil end
  end,
  function()
    eq(read("tmp-fails"), "ERROR: no such disk (run exited 3)\n", "a command that fails")
    counter("tmp-live", made.a)
    __wait = function() return runs("tmp-live") >= 2 end
  end,
  function()
    bone.api.open_session(made.b)
    __wait = function() return hidden("tmp-good") and hidden("tmp-live") end
  end,
  function()
    made.ran = runs("tmp-live")
    made.started = bone.now()
    counter("tmp-clock", made.b)
    __wait = function() return runs("tmp-clock") >= 4 end
  end,
  function()
    assert(bone.now() - made.started >= 3000, "four runs a second apart take three seconds")
    assert(runs("tmp-live") <= made.ran + 1, "a hidden panel stops running its command")
    made.ran = runs("tmp-live")
    bone.api.open_session(made.a)
    __wait = function() return runs("tmp-live") > made.ran end
  end,
  function()
    bone.request("session/delete", { session_id = made.a }, function() end)
    __wait = function() return bone.fs.list(root .. "tmp-good") == nil end
  end,
}
