local M = {}

local md = require("bone.desktop.markdown")
local nodes = require("bone.nodes")
local timing = require("bone.timing")
local style = require("bone.nodes.style")
local widgets = require("bone.nodes.widgets")
local tools = require("bone.desktop.tools")

local function trim(s)
  return ((s or ""):gsub("^%s+", ""):gsub("%s+$", ""))
end

local function plain(text, group)
  local out = {}
  for line in ((text or "") .. "\n"):gmatch("(.-)\n") do
    out[#out + 1] = { { line, group or "Normal" } }
  end
  return out
end

local function box(children, o)
  local margin = o.margin and { o.margin[1], 0, o.margin[2], 0 } or nil
  local node = {
    direction = "column", size = o.size, padding = o.pad, bg = o.bg, radius = o.radius,
    border = o.border and 1 or nil, border_color = o.border, max_width = o.max_width,
  }
  for _, c in ipairs(children) do node[#node + 1] = c end
  if not (o.bg or o.border) then
    node.margin = margin
    return style.finish(node)
  end
  return style.finish({
    direction = "row", justify = o.right and "end" or "start", align = "start", margin = margin,
    style.finish(node),
  })
end

local function redraw_of(item)
  return function() bone.chat.redraw(item.index) end
end

local ENDED = { failed = "Failed after ", stopped = "Stopped after " }

local function footer(item, ctx, out, o)
  o = o or {}
  local t = timing.finished(item, ctx)
  local actions = o.actions or {}
  if not t and #actions == 0 then return out end
  local line
  if t then
    local text = o.ended and (ENDED[o.ended] .. bone.util.duration(t.secs) .. " · " .. t.at)
      or ("Worked for " .. bone.util.duration(t.secs) .. " · Finished at " .. t.at)
    line = md.text({ { text, "Dim" } }, { size = style.size.small })
    line.margin = nil
  end
  if not o.copy and #actions == 0 then
    line.margin = { 10, 0, 0, 0 }
    out[#out + 1] = line
    return out
  end
  local row = { direction = "row", align = "center", gap = 8, margin = { 8, 0, 0, #actions > 0 and 0 or -4 } }
  for _, a in ipairs(actions) do row[#row + 1] = a end
  if o.copy then
    row[#row + 1] = widgets.copy_button(o.copy,
      "copy:" .. tostring(ctx and ctx.list or "") .. ":" .. tostring(item.key or item.id or item.index),
      redraw_of(item), { label = o.copy_label or "Copy the reply", box = 26, size = 14, hl = "Dim", radius = style.radius.md })
  end
  row[#row + 1] = line
  out[#out + 1] = row
  return out
end

local THUMB_W, THUMB_H = 320, 220
local function images(item, out)
  for _, image in ipairs(item.images or {}) do
    local w, h = tonumber(image.width) or 0, tonumber(image.height) or 0
    local name = image.name or "image"
    local open = function() bone.gui.preview(image) end
    if w > 0 and h > 0 and (image.id or image.path) then
      local k = math.min(1, THUMB_W / w, THUMB_H / h)
      out[#out + 1] = style.finish({
        width = math.max(1, math.floor(w * k)), max_width = "100%", aspect_ratio = w / h, shrink = 1,
        radius = style.radius.md, margin = { #out > 0 and 6 or 0, 0, 0, 0 },
        cursor = "pointer", on_click = open,
        image = { id = image.id, path = image.path, width = w, height = h, fit = "contain" },
      })
    else
      local row = md.text({ { ("[Image: %s · %d×%d]"):format(name, w, h), "Dim" } },
        { size = md.small_size, gap = #out > 0 and 4 or 0 })
      row.selectable, row.cursor = nil, "pointer"
      row.on_click = open
      out[#out + 1] = row
    end
  end
end

local function message(item, group)
  if not (item.text or ""):match("%S") then return {} end
  return { md.text({ { item.text, group } }, { line_height = md.line_height }) }
end

local PREVIEW = 3
local HIDDEN = { result = true, job = true }
local function report(item, ctx)
  if HIDDEN[item.source] then return nil end
  local head, rest = trim(item.text):match("^([^\n]*)\n?(.*)$")
  local first = (trim(head):gsub(":$", ""))
  local spans = md.spans((bone.markdown.parse(first)[1] or {}).spans or { { text = first } }, "Dim")
  local all, kept, n = tools.expanded(item), {}, 0
  if bone.o.tool_detail ~= "rows" and bone.o.tool_detail ~= "full" and not all then
    local line = { { "◆ ", "Accent" }, unpack(spans) }
    local gist = trim(rest):match("^[^\n]*") or ""
    if gist ~= "" then
      line[#line + 1] = { " · ", "Dim" }
      for _, s in ipairs(md.spans((bone.markdown.parse(gist)[1] or {}).spans or { { text = gist } })) do
        line[#line + 1] = s
      end
    end
    local text = md.text(line, { size = md.small_size })
    text.wrap, text.text_overflow = false, "ellipsis"
    local out = { text }
    images(item, out)
    footer(item, ctx, out)
    return {
      node = box(out, { pad = { 0, 4 }, margin = { 10, 4 } }),
      lines = plain(item.text, "Dim"),
      click = function() tools.toggle(item) end,
    }
  end
  local out = { md.text({ { "◆ ", "Accent" }, unpack(spans) }, { size = md.small_size }) }
  for line in (trim(rest) .. "\n"):gmatch("(.-)\n") do
    if not line:match("^%s*([`~])%1%1") then n = n + 1 end
    if all or n <= PREVIEW then kept[#kept + 1] = line end
  end
  nodes.append(out, md.nodes(table.concat(kept, "\n"), "ToolOutput",
    { size = md.small_size, indent = 12, redraw = redraw_of(item) }))
  if not all and n > PREVIEW then
    out[#out + 1] = md.text({ { "⋮ +" .. (n - PREVIEW) .. " more", "Dim" } }, { size = md.small_size, indent = 12 })
  end
  images(item, out)
  footer(item, ctx, out)
  return {
    node = box(out, { pad = { 0, 4 }, margin = { 10, 4 } }),
    lines = plain(item.text, "Dim"),
    click = function() tools.toggle(item) end,
  }
end

function M.user(item, ctx)
  if item.source then return report(item, ctx) end
  local out = message(item, "UserBubble")
  images(item, out)
  footer(item, ctx, out)
  local node = box(out, {
    size = md.text_size, right = true, max_width = "78%",
    bg = "UserBubble", radius = style.radius.round, pad = { 10, 14 }, margin = { 16, 6 },
  })
  return { node = node, lines = plain(item.text, "UserMessage") }
end

function M.assistant(item, ctx)
  local text = trim(item.text)
  local out
  if text == "" then
    if not item.streaming then return nil end
    out = { md.text({ { "…", "Dim" } }) }
  else
    out = md.nodes(text, nil, {
      id = "md:" .. tostring(ctx and ctx.list or "") .. ":" .. tostring(item.key or item.id or item.index),
      width = ctx and ctx.width_px and ctx.width_px - 8,
      redraw = redraw_of(item),
      images = true,
    })
  end
  if item.streaming and #out > 0 then
    local last = md.spans_of(out[#out])
    if last then
      last[#last + 1] = { text = " …", hl = "Dim" }
    else
      out[#out + 1] = md.text({ { "…", "Dim" } })
    end
  end
  footer(item, ctx, out, { copy = not item.streaming and text ~= "" and text or nil })
  return {
    node = box(out, { size = md.text_size, pad = { 0, 4 }, margin = { 10, 4 } }),
    lines = plain(text),
  }
end

function M.reasoning(item, ctx)
  local text = trim(item.text)
  if not bone.o.show_reasoning or text == "" then return nil end
  local out = { md.text({ { item.streaming and "Thinking…" or "Reasoning", "Dim" } }, { size = md.small_size }) }
  nodes.append(out, md.nodes(text, "Reasoning", { size = md.small_size, redraw = redraw_of(item) }))
  footer(item, ctx, out)
  return {
    node = box(out, { pad = { 0, 4 }, margin = { 8, 2 } }),
    lines = plain(text, "Reasoning"),
  }
end

local explain = require("bone.errors").explain

local DETAIL_MAX = 400

local offered = nil

local function retry(item)
  local s = bone.chat.session()
  local data = bone.chat.item(item.index)
  local user = data and bone.chat.items({ turn = data.turn, kind = "user", first = 1 })[1]
  if not (s and user) then return end
  local params = { session_id = s.session_id, text = user.text or "" }
  if user.images and #user.images > 0 then params.images = user.images end
  bone.request("queue/add", params, function(_, err)
    if err then bone.notify(tostring(err), "error") end
    bone.chat.redraw(item.index)
  end)
end

local function can_retry(item)
  local s = bone.chat.session()
  if not s or s.running then return false end
  local last = bone.chat.items({ last = 1 })[1]
  if not last or last.index ~= item.index then return false end
  local data = bone.chat.item(item.index)
  local user = data and bone.chat.items({ turn = data.turn, kind = "user", first = 1 })[1]
  return user ~= nil and not user.source
end

local function failed(item, ctx)
  local message = trim((item.text or ""):gsub("^error:%s*", ""))
  local s = bone.chat.session()
  local provider = s and require("bone.usage").of(s.session_id).provider
  local head = explain(message, provider)
  local first, rest = message:match("^([^\n]*)\n?(.*)$")
  local out = { md.text({ { head or first, "ErrorMsg" } }) }
  local said = message:match('"message"%s*:%s*"([^"]+)"')
  local detail = head and (said or message) or trim(rest)
  if detail ~= "" then
    if #detail > DETAIL_MAX then
      detail = detail:sub(1, DETAIL_MAX):gsub("[\192-\255][\128-\191]*$", "") .. "…"
    end
    out[#out + 1] = md.text({ { detail, "Dim" } }, { size = style.size.small, gap = 2 })
  end
  local actions = {}
  if can_retry(item) then
    offered = { session = s.session_id, index = item.index }
    actions[1] = widgets.button("Retry", function() retry(item) end, false, false,
      { size = style.size.small, padding = { 3, 10 }, radius = style.radius.sm,
        tooltip = "Send the message again" })
  end
  footer(item, ctx, out, { actions = actions, copy = message, copy_label = "Copy the error", ended = "failed" })
  return {
    node = box(out, { size = md.small_size, pad = { 0, 4 }, margin = { 6, 4 } }),
    lines = plain(item.text, "ErrorMsg"),
  }
end

bone.on("turn/started", function(ev)
  local s = bone.chat.session()
  if offered and offered.session == ev.session_id and s and s.session_id == ev.session_id then
    bone.chat.redraw(offered.index)
  end
  if offered and offered.session == ev.session_id then offered = nil end
end)

function M.notice(item, ctx)
  if item.error then return failed(item, ctx) end
  local hl = "Notice"
  local out = {}
  if item.text == "cancelled" then
    footer(item, ctx, out, { ended = "stopped" })
    if #out == 0 then out[1] = md.text({ { "Stopped", "Dim" } }) end
    out[1].margin = nil
  else
    out[1] = md.text({ { item.text or "", hl } })
    footer(item, ctx, out)
  end
  return {
    node = box(out, { size = md.small_size, pad = { 0, 4 }, margin = { 6, 4 } }),
    lines = plain(item.text, hl),
  }
end

function M.compacted(item)
  return {
    node = box({ md.text({ { "— ", "Dim" }, { item.text or "", "Dim" } }) },
      { size = md.small_size, pad = { 0, 4 }, margin = { 10, 10 } }),
    lines = plain(item.text, "Dim"),
  }
end

function M.queued(item)
  local s = bone.chat.session()
  local note = s and s.queue_paused and "paused · /queue resume"
    or item.mode == "steer" and "joins this turn" or "next turn"
  local out = message(item, "Dim")
  images(item, out)
  out[#out + 1] = md.text({ { note, "Dim" } }, { size = md.small_size - 1, gap = 4 })
  return {
    node = box(out, {
      size = md.text_size, right = true, max_width = "78%",
      border = "PromptBorder", radius = style.radius.round, pad = { 8, 14 }, margin = { 8, 4 },
    }),
    lines = plain(item.text, "Dim"),
  }
end

function M.setup()
  local views = bone.ui.views
  for _, kind in ipairs({ "user", "assistant", "reasoning", "notice", "compacted", "queued" }) do
    views[kind] = M[kind]
  end
  views.tool = tools.view
end

return M
