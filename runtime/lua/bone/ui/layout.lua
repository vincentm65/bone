-- Standard prompt and empty-session layout.
local M = {}

function M.setup(opts)
  opts = opts or {}
  local change_count = require("bone.ui.change_count")
  change_count.setup()
  -- The bar of the panel with the keys is lit (WinSeparatorFocus); the
  -- prompt's sign dims while a panel has them.
  bone.hl.set("WinSeparatorFocus", { link = "Accent", default = true })
  bone.ui.prompt = opts.prompt or {
    prefix = function()
      return { { "› ", bone.ui.panel.focused() and "Dim" or "UserPrompt" } }
    end,
    continuation = { { "  ", "InputText" } },
    -- Shorter in a narrow window, so it is never cut to "…".
    placeholder = function(ctx)
      local w = ctx and ctx.width or 200
      local text = w >= 80 and "Message bone… (enter sends, alt+enter for a new line, / for commands)"
        or w >= 40 and "Message bone… (/ for commands)"
        or "Message bone…"
      return { { text, "Placeholder" } }
    end,
    -- Three-row composer: the Git change count above, the text row, and a
    -- blank row below. The edge rows stand in for vertical padding, so the
    -- cursor stays put. Rust fills all three with this highlight group.
    background = "InputBackground",
    top = change_count.top,
    bottom = {},
    padding = { 0, 1 },
    min = 1,
  }

  -- Drawn inside the chat viewport, after side panels have taken their space:
  -- the dot field and hint while a chat is empty.
  bone.ui.regions.chat_empty = {
    render = require("bone.ui.dot_matrix").setup(),
  }

  bone.ui.regions.input_gap = {
    size = 1,
    render = function()
      return bone.chat.view().follow and {} or { { { "  [↓ End]", "Dim" } } }
    end,
  }
  bone.ui.regions.attachments = {
    render = function(ctx)
      local out = {}
      for i, image in ipairs(bone.prompt.images()) do
        local label = ("  [%d: %s · %d×%d] · /detach %d"):format(i, image.name, image.width, image.height, i)
        local rows = bone.text.wrap({ { label, "Dim" } }, ctx.width)
        for _, row in ipairs(rows) do out[#out + 1] = row end
      end
      return out
    end,
  }
  -- "message" has its own place so a notice takes its rows from the chat and
  -- never moves the prompt (left out, they go under the status line).
  bone.ui.layout = { "top", "chat", "message", "input_gap", "above_prompt", "prompt", "attachments", "tray", "statusline" }
  bone.on("mouse", function(ev)
    if ev.region == "input_gap" and ev.button == "left" and ev.action == "down"
        and not bone.chat.view().follow and ev.col >= 3 and ev.col <= 9 then
      bone.action("scroll_bottom")
      return true
    end
  end)
end

return M
