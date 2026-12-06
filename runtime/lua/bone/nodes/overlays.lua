-- What floats over the window: the message toast, the questions the core
-- asks (a modal card with its options, or a line to type) and an image
-- shown large. `M.nodes(ctx)` is their nodes, `M.setup()` listens for what
-- opens them.
local M = {}

local style = require("bone.nodes.style")
local widgets = require("bone.nodes.widgets")

-- ---- the core's questions -----------------------------------------------------

local asks = {}   -- ask_id -> { question, sel, text }
local order = {}  -- ask ids, oldest first: the one on screen is the first
local reported   -- the bone.ui.ask error already notified

local function add_ask(id, question)
  if asks[id] then return end
  asks[id] = { question = question, sel = 1, text = "" }
  order[#order + 1] = id
end

local function drop_ask(id)
  if not asks[id] then return end
  asks[id] = nil
  for i, v in ipairs(order) do
    if v == id then table.remove(order, i) break end
  end
end

local function question_text(q)
  if type(q) ~= "table" then return tostring(q) end
  for _, k in ipairs({ "title", "text", "message", "prompt" }) do
    if type(q[k]) == "string" then return q[k] end
  end
  return bone.inspect and bone.inspect(q) or tostring(q)
end

local function question_options(q)
  local out = {}
  for _, o in ipairs(type(q) == "table" and (q.options or q.choices) or {}) do
    if type(o) == "string" then out[#out + 1] = o end
  end
  return out
end

local function respond(ask_id, answer)
  drop_ask(ask_id)
  bone.request("ask/respond", { ask_id = ask_id, answer = answer })
  bone.gui.invalidate()
end

-- Its keys, while the card has the focus (it takes it as it comes, and a
-- modal keeps it): arrows, tab and 1-9 pick, enter answers, esc denies.
local function ask_key(k)
  local cur = order[1]
  local a = cur and asks[cur]
  if not a then return false end
  local options = question_options(a.question)
  if #options > 0 then
    if k == "left" or k == "shift+tab" then a.sel = (a.sel - 2) % #options + 1
    elseif k == "right" or k == "tab" then a.sel = a.sel % #options + 1
    elseif k == "enter" then respond(cur, options[a.sel])
    elseif k == "esc" then
      for _, o in ipairs(options) do
        if o == "deny" or o == "no" then respond(cur, o) return true end
      end
    elseif k:match("^[1-9]$") and options[tonumber(k)] then respond(cur, options[tonumber(k)])
    else return false end
  elseif k == "enter" then respond(cur, a.text)
  else
    local edited = bone.text.edit(a.text, k)
    if not edited then return false end
    a.text = edited
  end
  return true
end

-- Plain: the built-in card and the large image, and what is in them, lose
-- their radius and shadow (style.finish). Fills stay (the scrim, a panel).
local function finish(node)
  if type(node) ~= "table" then return node end
  style.finish(node)
  if style.plain then
    for i, child in ipairs(node) do node[i] = finish(child) end
  end
  return node
end

local function ask_dialog()
  local id = order[1]
  local a = id and asks[id]
  if not a then return nil end
  local options = question_options(a.question)
  -- A library may draw the question itself. Nil, or anything but a node,
  -- keeps the card below. One notice per distinct failure, then the card.
  if type(bone.ui.ask) == "function" then
    local ok, node = pcall(bone.ui.ask, a.question, {
      id = id,
      options = options,
      text = a.text,
      selected = a.sel,
      respond = function(answer) respond(id, answer) end,
    })
    if ok and type(node) == "table" then return node end
    if not ok then
      local err = tostring(node)
      if reported ~= err then bone.notify(err, "error") end
      reported = err
    end
  end
  local card = widgets.surface({
    id = "ask:" .. tostring(id), autofocus = true, key_guard = 300, on_key = ask_key,
    focus = {}, -- the selected option shows where the keys go, not a ring
    role = "dialog", label = question_text(a.question),
    width = 460, max_width = "90%", radius = 14,
    padding = { 18, 20, 18, 20 }, gap = 14,
    { text = question_text(a.question), size = style.size.text, selectable = true },
  })
  if #options > 0 then
    local row = { direction = "row", gap = 8, justify = "end" }
    for i, o in ipairs(options) do
      local on = i == a.sel
      row[#row + 1] = widgets.button(o, function() respond(id, o) end, false, false, {
        bold = on, padding = { 7, 16 }, bg = on and "Selection" or "InputBackground",
        focusable = false, role = "option", selected = on,
      })
    end
    card[#card + 1] = row
  else
    card[#card + 1] = { bg = "InputBackground", radius = style.radius.lg, padding = { 8, 12 },
      { text = a.text .. "▏", size = style.size.text } }
    card[#card + 1] = { direction = "row", justify = "end",
      widgets.button("Answer", function() respond(id, a.text) end, false, false,
        { padding = { 7, 16 }, focusable = false }) }
  end
  return {
    id = "ask", transition = not style.plain and style.appear(8) or nil,
    position = "absolute", left = 0, right = 0, top = 0, bottom = 0, z = 10, block_input = true,
    bg = style.scrim.dialog, direction = "column", justify = "center", align = "center", finish(card),
  }
end

-- ---- an image, large (bone.gui.preview) -----------------------------------------

-- It opens fitted to the window. Double-click (a double tap) goes between
-- that and 100% at that spot; ctrl+wheel, + and - zoom, 0 fits it again;
-- a drag or the wheel (a finger's swipe) moves it. Copy and Save take the
-- original file, not the picture on screen. A click beside it closes it.

local preview -- the image open: an item's images[i]
local view    -- { k, x, y }: its zoom and top left once zoomed; nil: fitted
local grab    -- the pointer at the last step of a drag
local area    -- { w, h }: the room it had when last drawn
local pointer -- { x, y }: the pointer in the window, for the wheel's zoom
local BAR, MAX_ZOOM = 56, 8

local function close_preview()
  preview, view, grab = nil, nil, nil
  bone.gui.invalidate()
end

-- Its zoom and top left, kept on screen (a side smaller than the room is
-- centered), and the zoom that fits it.
local function placed()
  local w, h = preview.width, preview.height
  local fit = math.min(1, area.w * 0.92 / w, area.h * 0.92 / h)
  local k = math.max(fit, view and view.k or fit)
  local function axis(at, size, room)
    if size <= room then return (room - size) / 2 end
    return math.min(0, math.max(room - size, at))
  end
  return k, axis(view and view.x or 0, w * k, area.w), axis(view and view.y or 0, h * k, area.h), fit
end

-- Zoom to `to`, the point (px, py) of the room (default its middle) staying put.
local function zoom(to, px, py)
  local k, x, y, fit = placed()
  px, py = px or area.w / 2, py or area.h / 2
  to = math.max(fit, math.min(MAX_ZOOM, to))
  view = to > fit * 1.001 and { k = to, x = px - (px - x) * to / k, y = py - (py - y) * to / k } or nil
  bone.gui.invalidate()
end

local function pan(dx, dy)
  if not view then return end
  local k, x, y = placed()
  view = { k = k, x = x + dx, y = y + dy }
  bone.gui.invalidate()
end

-- ---- copy and save --------------------------------------------------------------
-- Both run a shell command in the app, which has the clipboard and the files
-- (the core may be another machine): the original's bytes come from the
-- core as base64 (attachment/read) and `base64 -d` writes them out.

local function quote(s) return "'" .. s:gsub("'", "'\\''") .. "'" end

-- done(command, stdin, ext): a command that prints the image's bytes.
local function original(image, done)
  if not image.id then
    return done("cat " .. quote(image.path), nil, (image.path:match("%.(%w+)$") or "png"):lower())
  end
  bone.request("attachment/read", { id = image.id }, function(r, err)
    if type(r) ~= "table" or type(r.data) ~= "string" then
      return bone.notify("cannot read the image: " .. tostring(type(err) == "table" and err.message or err), "error")
    end
    local head = r.data:sub(1, 4)
    done("base64 -d", r.data, head == "/9j/" and "jpg" or head == "UklG" and "webp" or "png")
  end)
end

local function run(cmd, stdin, ok, fail)
  bone.system(cmd, { stdin = stdin }, function(r, err)
    if r and r.code == 0 then return bone.notify(ok) end
    bone.notify(fail .. ": " .. tostring(r and (r.stderr ~= "" and r.stderr or "exit " .. tostring(r.code)) or err), "error")
  end)
end

-- The command that puts an image of type `mime` on the clipboard, if there is one.
local function clipboard(mime)
  if os.getenv("WAYLAND_DISPLAY") then return "wl-copy --type " .. mime end
  if os.getenv("DISPLAY") then return "xclip -selection clipboard -t " .. mime .. " -i" end
end

local function copy_image(image)
  if not clipboard("") then return bone.notify("no clipboard to copy an image to here", "error") end
  original(image, function(cmd, stdin, ext)
    -- The clipboard tool stays behind to serve it: away from bone's pipes.
    local to = clipboard("image/" .. (ext == "jpg" and "jpeg" or ext))
    run(cmd .. " | " .. to .. " >/dev/null 2>&1", stdin, "image copied", "cannot copy the image")
  end)
end

local function save_image(image)
  original(image, function(cmd, stdin, ext)
    local name = (image.name or "image"):match("([^/\\]+)$") or "image"
    if not name:match("%.%w+$") then name = name .. "." .. ext end
    bone.gui.save_file({ title = "Save image", name = name }, function(path)
      if path then run(cmd .. " > " .. quote(path), stdin, "saved " .. path, "cannot save the image") end
    end)
  end)
end

local function preview_key(key)
  if key == "esc" or key == "q" then close_preview()
  elseif key == "+" or key == "=" then zoom(placed() * 1.25)
  elseif key == "-" then zoom(placed() / 1.25)
  elseif key == "0" then zoom(0)
  elseif key == "ctrl+c" then copy_image(preview)
  elseif key == "ctrl+s" then save_image(preview)
  end
  return true
end

local function preview_overlay(ctx)
  if not preview then return nil end
  preview.width, preview.height = preview.width or 640, preview.height or 480
  area = { w = ctx.width, h = math.max(1, ctx.height - BAR) }
  local w, h = preview.width, preview.height
  local k, x, y = placed()
  local name = preview.name or "image"
  local phone = bone.api_info().os == "android"
  -- What Copy or Save said: the toast is under this, so the bar says it.
  local said = bone.gui.status()
  if said and said.text ~= "" and said.age_ms < 4000 then
    bone.gui.invalidate(4000 - said.age_ms + 20)
  else
    said = nil
  end
  local function button(label, fn)
    return widgets.button(label, fn, false, false, { padding = { 5, 12 }, size = style.size.caption, focusable = false })
  end
  return {
    position = "absolute", left = 0, right = 0, top = 0, bottom = 0, z = 15, block_input = true,
    bg = style.scrim.image, autofocus = true, focus = {}, on_key = preview_key,
    role = "dialog", label = name .. ", esc to close",
    {
      id = "image-viewer", position = "absolute", left = 0, top = 0, right = 0, bottom = BAR, overflow = "hidden",
      cursor = view and (grab and "grabbing" or "grab") or nil, focus = {}, on_key = preview_key,
      on_click = function(p)
        if p.x < x or p.y < y or p.x > x + w * k or p.y > y + h * k then close_preview() end
      end,
      on_double_click = function(p)
        local now, _, _, fit = placed()
        zoom(now > fit * 1.001 and fit or (fit < 1 and 1 or 2), p.x, p.y)
      end,
      -- A press is where it is in the room; a drag's step, where it is in the window.
      on_press = function(p)
        local r = bone.gui.rect("image-viewer") or { x = 0, y = 0 }
        grab = { x = r.x + p.x, y = r.y + p.y }
      end,
      on_release = function() grab = nil bone.gui.invalidate() end,
      on_drag = function(p)
        if grab then pan(p.x - grab.x, p.y - grab.y) end
        grab = p
      end,
      -- A notch of the wheel is about 240: ctrl and a notch zoom by about 1.2,
      -- the spot under the pointer staying put.
      on_scroll = function(dy, m)
        if not m.ctrl then return pan(m.dx or 0, dy) end
        local r, p = bone.gui.rect("image-viewer"), pointer
        zoom(k * math.exp(math.max(-0.7, math.min(0.7, dy / 1200))), r and p and p.x - r.x, r and p and p.y - r.y)
      end,
      finish({ position = "absolute", left = x, top = y, width = w * k, height = h * k,
        radius = not view and style.radius.lg or nil, shadow = style.shadow.big, role = "image", label = name,
        image = { id = preview.id, path = preview.path, width = w, height = h, fit = "fill" } }),
    },
    {
      position = "absolute", left = 0, right = 0, bottom = 0, height = BAR, padding = { 0, 16 },
      direction = "row", align = "center", gap = 8,
      -- The text takes the room left, so the buttons stay put as it changes.
      { text = said and said.text or ("%s · %d×%d · %d%%"):format(name, w, h, math.floor(k * 100 + 0.5)),
        hl = said and said.error and "ErrorMsg" or "Dim",
        size = style.size.caption, text_overflow = "ellipsis", grow = 1, shrink = 1, margin = { 0, 8, 0, 0 } },
      not phone and clipboard("") and button("Copy", function() copy_image(preview) end) or nil,
      not phone and button("Save", function() save_image(preview) end) or nil,
      button("Close", close_preview),
    },
  }
end

-- ---- the message toast ------------------------------------------------------------

local function toast()
  local s = bone.gui.status()
  if not s or s.text == "" then return nil end
  -- A message stays a few seconds; it fades in, and fades out over its
  -- last moments rather than vanishing.
  local life = s.error and 8000 or 4000
  if s.age_ms >= life then return nil end
  local fade = style.motion.slow
  local leaving = s.age_ms >= life - fade
  bone.gui.invalidate((leaving and life or life - fade) - s.age_ms + 20)
  return {
    id = "toast", transition = style.appear(8), opacity = leaving and 0 or 1,
    position = "absolute", left = 0, right = 0, bottom = 96, z = 4, direction = "row", justify = "center",
    widgets.press(widgets.surface({
      text = s.text, size = style.size.caption, hl = s.error and "ErrorMsg" or "StatusLine",
      padding = { 8, 14, 8, 14 }, max_width = "80%", selectable = false,
    }), bone.gui.status_clear, "button", false),
  }
end

--- The nodes over the window, bottom first.
function M.nodes(ctx)
  local out = {}
  for _, make in ipairs({ toast, ask_dialog, preview_overlay }) do
    out[#out + 1] = make(ctx)
  end
  return out
end

function M.setup()
  --- Open an image attachment (an item's images[i]) large over the window.
  function bone.gui.preview(image)
    preview, view, grab = image, nil, nil
    bone.gui.invalidate()
  end
  bone.on("mouse", function(ev)
    if preview and ev.px then pointer = { x = ev.px, y = ev.py } end
  end)
  bone.on("ask/requested", function(ev)
    add_ask(ev.ask_id, ev.question)
    bone.gui.invalidate()
  end)
  bone.on("ask/resolved", function(ev)
    drop_ask(ev.ask_id)
    bone.gui.invalidate()
  end)
  bone.request("ask/list", {}, function(list)
    for _, ev in ipairs(list or {}) do
      if type(ev) == "table" and ev.ask_id then add_ask(ev.ask_id, ev.question) end
    end
    bone.gui.invalidate()
  end)
end

return M
