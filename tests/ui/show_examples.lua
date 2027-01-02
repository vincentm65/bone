local root = bone.config_dir .. "/plugins/"
local examples, chat = {}, nil

for file in bone.docs.read("show.md"):gmatch("\n%- `([%w-]+%.lua)`") do
  examples[#examples + 1] = file
end

local function plugin(file) return "tmp-" .. file:gsub("%.lua$", "") end

local function read(file)
  local f = io.open(root .. plugin(file) .. "/panel.txt")
  local text = f and f:read("*a") or ""
  if f then f:close() end
  return text
end

bone.request("session/create", {}, function(r) chat = r.session_id end)

return {
  function()
    __wait = function() return chat ~= nil end
  end,
  function()
    bone.api.open_session(chat)
    __wait = function() return (bone.chat.session() or {}).session_id == chat end
  end,
  function()
    assert(#examples > 0, "show.md lists the examples")
    for _, file in ipairs(examples) do
      assert(bone.docs.read("show/" .. file), file .. " ships with bone")
    end
    if bone.api_info().os ~= "linux" then examples = {} end
    for _, file in ipairs(examples) do
      local name = plugin(file)
      bone.fs.mkdir(root .. name)
      assert(bone.fs.write(root .. name .. "/view.lua", bone.docs.read("show/" .. file)))
      assert(bone.fs.write(root .. name .. "/ui.lua", ('require("bone.show")(%q)'):format(chat)))
      bone.plugin.load(name)
    end
    __wait = function()
      for _, file in ipairs(examples) do
        if read(file) == "" then return false end
      end
      return true
    end
  end,
  function()
    for _, file in ipairs(examples) do
      local text = read(file)
      assert(not text:find("^ERROR"), file .. ": " .. text)
      assert(not text:find("…", 1, true), file .. " is cut off: " .. text)
      assert(not text:find("not checked", 1, true), file .. " has a press nobody tried: " .. text)
      assert(bone.ui.panel.get(plugin(file)), file .. " is on screen")
    end
  end,
}
