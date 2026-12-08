local customizing = bone.builtin("bone.customizing_prompt")

local IMAGES = [[

# Showing images

To show the user an image (a screenshot, a chart you rendered, a picture you
downloaded), save it as a PNG, JPEG or WebP file and put its absolute path in
your reply on a line of its own, as `![short description](/path/to/file.png)`
or just the path. The app draws it in the chat.
]]

return function()
  return customizing({ name = "desktop app (GUI)", folder = "gui", choice = "gui-library", key = "gui" }) .. IMAGES
end
