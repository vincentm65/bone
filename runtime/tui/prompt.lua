local customizing = bone.builtin("bone.customizing_prompt")

return function()
  return customizing({ name = "terminal app (TUI)", folder = "tui", choice = "library", key = "tui" })
end
