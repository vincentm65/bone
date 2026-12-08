local M = {}

function M.append(out, nodes)
  for _, node in ipairs(nodes or {}) do out[#out + 1] = node end
end

local function lines_node(lines)
  local spans = {}
  for i, line in ipairs(lines) do
    if i > 1 then spans[#spans + 1] = "\n" end
    if type(line) == "string" then
      spans[#spans + 1] = line
    else
      for _, s in ipairs(line) do spans[#spans + 1] = s end
    end
  end
  return { spans = spans, font = "mono", size = 13, selectable = true }
end
M.lines_node = lines_node

local function unselectable(node)
  node.selectable = nil
  for _, child in ipairs(node) do
    if type(child) == "table" then unselectable(child) end
  end
end
M.unselectable = unselectable

function M.item(item, ctx)
  local view = bone.ui.views[item.kind]
  local r = view and view(item, ctx) or (not view and { lines = { item.text or "" } }) or nil
  if r == nil then return { height = 0 } end
  local node
  if r.node then
    node = r.node
  elseif r.lines then
    node = lines_node(r.lines)
  else
    return { height = 0 }
  end
  if r.click then
    unselectable(node)
    node.on_click = r.click
    node.cursor = "pointer"
  end
  return node
end

function M.chat(opts)
  opts = opts or {}
  local other = opts.chat
  local here = bone.chat.session()
  if other ~= nil and here and here.chat == other then other = nil end
  local node = { id = other and ("chat:" .. other) or "chat", grow = 1, follow = true }
  for k, v in pairs(opts) do
    if k ~= "chat" then node[k] = v end
  end
  local s = other and bone.chat.session({ session = tostring(other) }) or here
  local n = s and s.items or 0
  local cell = opts.cell
  if not cell then
    local info = bone.gui.window_info()
    cell = info and info.cell
  end
  local width = math.floor((opts.width_px or 800) / (cell and cell.w or 8))
  local key = s and s.session_id or ("new" .. tostring(s and s.chat or ""))
  node.list = {
    count = n,
    estimate = 60,
    key = key,
    chat = other or true,
    item = function(i)
      local item = bone.chat.item(i, { full = true, session = other and tostring(other) or nil })
      if not item then return { height = 0 } end
      return M.item(item, { width = width, width_px = opts.width_px, region = "chat", list = key })
    end,
  }
  return node
end

return M
