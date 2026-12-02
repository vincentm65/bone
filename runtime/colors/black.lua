-- "black": a soft, near-black palette. Load with bone.colorscheme("black") (the default).
local p = {
  fg = "#eeeeee",
  -- Step apart: text, secondary text (Muted) and hints/notes (Dim), each at
  -- 4.5:1 or better on the #222 surface.
  muted = "#b0b0b0",
  subtle = "#8a8a8a",
  border = "#333333",
  -- Code block bars and tool output gutters: visible, quieter than text.
  gutter = "#555555",
  accent = "#c8dcf5",
  good = "#9ece6a",
  warn = "#e0af68",
  error = "#f7768e",
  path = "#abc4e3",
  -- The user's message and the input sit on a raised grey, one step above
  -- the terminal's own background; the panels and the chat stay black.
  user_bg = "#222222",
  diff_add = "#7ee787",
  diff_add_bg = "#101010",
  diff_del = "#ff7b72",
  diff_del_bg = "#161616",
}

local hl = bone.hl.set
hl("Normal", { fg = p.fg })
hl("Dim", { fg = p.subtle })
-- A step above Dim: what is there but needs nothing (a sidebar title).
hl("Muted", { fg = p.muted })
hl("Accent", { fg = p.accent, bold = true })
hl("PromptBorderFocus", { fg = p.accent })
hl("UserPrompt", { fg = p.accent, bg = p.user_bg, bold = true })
hl("UserMessage", { fg = p.fg, bg = p.user_bg })
hl("InputBackground", { fg = p.fg, bg = p.user_bg })
hl("InputText", { fg = p.fg, bg = p.user_bg })
-- The prompt's mark ("›"), on the input's own surface.
hl("InputPrompt", { fg = p.accent, bg = p.user_bg, bold = true })
hl("Reasoning", { fg = p.subtle, italic = true })
hl("ToolName", { fg = p.fg })
hl("ToolArgs", { fg = p.muted })
hl("ToolPath", { fg = p.path })
hl("ToolSummary", { fg = p.subtle })
hl("ToolOutput", { fg = p.muted })
hl("ToolGutter", { fg = p.gutter })
hl("ToolRunning", { fg = p.subtle })
hl("ToolError", { fg = p.error })
hl("Success", { fg = p.good })
hl("DiffAdd", { fg = p.diff_add, bg = p.diff_add_bg })
hl("DiffDelete", { fg = p.diff_del, bg = p.diff_del_bg })
-- The input's Git change count (+added −removed).
hl("InputAdded", { fg = p.diff_add, bg = p.user_bg })
hl("InputRemoved", { fg = p.diff_del, bg = p.user_bg })
hl("ShellProgram", { fg = p.good })
hl("ShellPath", { fg = p.path })
hl("ShellFlag", { fg = p.accent })
hl("ShellString", { fg = p.good })
hl("ShellVariable", { fg = p.path })
hl("ShellComment", { fg = p.subtle })
hl("ShellOperator", { fg = p.muted })
hl("MdHeading", { fg = p.fg, bold = true })
hl("MdBold", { fg = p.fg, bold = true })
hl("MdItalic", { fg = p.fg, italic = true })
hl("MdCode", { fg = p.path })
hl("MdCodeBlock", { fg = p.muted })
hl("MdQuote", { fg = p.muted, italic = true })
hl("MdBullet", { fg = p.fg })
hl("MdLink", { fg = p.path, underline = true })
hl("MdTable", { fg = p.fg })
hl("MdTableHeader", { fg = p.fg, bold = true })
hl("Notice", { fg = p.warn })
hl("ErrorMsg", { fg = p.error })
hl("WarningMsg", { fg = p.warn })
hl("WinSeparator", { fg = p.border })
hl("StatusLine", { fg = p.fg, bold = true })
hl("StatusLineDim", { fg = p.subtle })
-- The selected row of a menu or list: a step lighter and bold, so it shows.
hl("Selection", { fg = p.fg, bg = "#3a3a3a", bold = true })
-- The prompt's ghost suggestion (the Placeholder group): italic, so it never
-- reads as typed text.
hl("Placeholder", { fg = p.subtle, italic = true })
hl("PopupBorder", { fg = p.border })
hl("PopupTitle", { fg = p.path, bold = true })
