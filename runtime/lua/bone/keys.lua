-- The standard key bindings, for every frontend: the prompt (the "main"
-- context), a focused window ("popup") and a focused panel ("panel"). They
-- name built-in actions, slash commands and Lua functions, so they mean
-- the same in the TUI and the GUI (where the text field does the editing
-- actions itself). Change them from ui.lua with bone.keymap.set.

-- Enter during a turn queues the message in the core: "steer" joins the
-- running turn at its next step, "next" waits for a turn of its own. The
-- actions queue_steer and queue_next do one or the other whatever this says.
-- (A library copy made before this moved still defines it itself.)
if not pcall(bone.o.info, "queue_mode") then
  bone.o.define("queue_mode", "steer", {
    desc = "what enter does during a turn: steer or next",
    choices = { "steer", "next" },
  })
end

local keylabel = require("bone.keylabel")
local gui = keylabel.is_gui()
local os_name = keylabel.os()

local function map(keys, context)
  for key, action in pairs(keys) do
    bone.keymap.set(key, action, { context = context })
  end
end

local function toggle_reasoning()
  -- Toggle the model reasoning (live, in the chat, and in the transcript).
  -- The same switch as bone.o.apply("show_reasoning!"); it redraws on its own.
  bone.o.apply("show_reasoning!")
  bone.settings.set(bone.api_info().side .. ".show_reasoning", bone.o.show_reasoning)
end

-- The prompt (the "main" context).
local main = {
  ["f1"] = "/help",
  ["enter"] = "submit",
  ["alt+enter"] = "newline",
  ["shift+enter"] = "newline",
  ["ctrl+j"] = "newline",
  ["tab"] = "complete",
  ["esc"] = "dismiss",
  ["ctrl+c"] = "interrupt",
  [gui and keylabel.binding("sessions") or "ctrl+o"] = "sessions",
  [gui and keylabel.binding("new_chat") or "ctrl+n"] = "new_session",
  -- The next model of the chat's provider (its list: /model).
  [gui and keylabel.binding("next_model") or "alt+m"] = function() require("bone.models").cycle(1) end,
  [gui and keylabel.binding("reasoning") or "ctrl+r"] = toggle_reasoning,

  ["left"] = "left",
  ["right"] = "right",
  ["up"] = "up",
  ["down"] = "down",
  ["ctrl+left"] = "word_left",
  ["ctrl+right"] = "word_right",
  ["alt+left"] = "word_left",
  ["alt+right"] = "word_right",
  ["home"] = "line_start",
  ["end"] = "line_end",
  ["ctrl+a"] = "line_start",
  ["ctrl+e"] = "line_end",
  ["backspace"] = "backspace",
  ["ctrl+h"] = "backspace",
  ["delete"] = "delete",
  ["alt+backspace"] = "delete_word",
  ["ctrl+u"] = "delete_to_start",
  ["ctrl+k"] = "delete_to_end",

  ["pageup"] = "page_up",
  ["pagedown"] = "page_down",
  wheelup = "scroll_up",
  wheeldown = "scroll_down",
  ["shift+up"] = "scroll_up",
  ["shift+down"] = "scroll_down",
  ["ctrl+home"] = "scroll_top",
  ["ctrl+end"] = "scroll_bottom",
}

if gui then
  main[keylabel.binding("paste")] = "paste_clipboard"
  main[keylabel.binding("quit")] = "quit"
else
  main["ctrl+v"] = "paste_clipboard"
  main["super+v"] = "paste_clipboard"
  -- Windows terminals keep ctrl+v for their own paste and send nothing
  -- when the clipboard holds only an image.
  main["alt+v"] = "paste_clipboard"
  main["ctrl+p"] = "focus_next"
  main["ctrl+w"] = "delete_word"
end

map(main)

if gui then
  -- Undo / Redo: native text field actions in the Rust keymap.
  bone.keymap.set(keylabel.binding("undo"), "undo")
  bone.keymap.set(keylabel.binding("redo"), "redo")
  if os_name ~= "macos" then
    bone.keymap.set("ctrl+y", "redo")
  end
end

-- Moving between areas: the prompt, then each panel that takes the keyboard,
-- in placement order (the sessions sidebar, the files panel, …), and round.
local function cycle_area(step)
  return function()
    local ring = { false }
    -- `visible` (did it fit the last frame) is the terminal's layout; the
    -- desktop places its panels itself.
    local gui = bone.has_capability and bone.has_capability("gui.window_nodes")
    for _, p in ipairs(bone.ui.panel.list() or {}) do
      if p.focusable and not p.hidden and (gui or p.visible ~= false) then ring[#ring + 1] = p.id end
    end
    local now = bone.ui.panel.focused() or false
    local at = 1
    for i, id in ipairs(ring) do if id == now then at = i end end
    local next = ring[(at - 1 + step) % #ring + 1]
    bone.ui.panel.focus(next or nil)
  end
end

-- The keys no panel takes (a terminal panel turns `global_keys` off and
-- gets every key): they run before a focused panel's own.
pcall(bone.keymap.context, "global", { fallback = {} })
local global = {
  ["f6"] = cycle_area(1),
  ["shift+f6"] = cycle_area(-1),
  ["f1"] = "/help",
}
if gui then
  global[keylabel.binding("quit")] = "quit"
end
map(global, "global")
map({
  ["f6"] = cycle_area(1),
  ["shift+f6"] = cycle_area(-1),
})

-- While a Lua popup is open (after the popup's own keys).
local popup = {
  ["ctrl+c"] = "interrupt",
}
if gui then
  popup[keylabel.binding("quit")] = "quit"
end
map(popup, "popup")

-- While a panel has the keyboard (after the panel's own keys). Scrolling and
-- dismiss act on the panel; text that is not mapped is ignored.
map({
  ["esc"] = "dismiss",
  ["ctrl+c"] = "interrupt",
  ["tab"] = "focus_next",
  ["shift+tab"] = "focus_prev",
  ["up"] = "up",
  ["down"] = "down",
  ["pageup"] = "page_up",
  ["pagedown"] = "page_down",
  ["home"] = "scroll_top",
  ["end"] = "scroll_bottom",
  wheelup = "scroll_up",
  wheeldown = "scroll_down",
}, "panel")

-- The terminal's own esc, ctrl+c, undo, ctrl+d, end and enter
-- (lua/bone/prompt_keys.lua), over the maps above.
if not gui then
  require("bone.prompt_keys")
end
