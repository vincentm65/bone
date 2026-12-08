local function customizing(app)
  local home = bone.config_dir
  if not home then
    return ""
  end
  local libs = bone.ui_libraries()
  local active = libs[app.key]
  local out = {
    "",
    "# Changing bone itself",
    "",
    "Follow this only when the user asks to change bone itself: how its app looks or behaves (layout,",
    "colors, keys, slash commands, panels, the chat). For any other task, ignore this section.",
    "",
    "Rules:",
    "- Bone's look comes from a UI library. The built-in ones, standard and bare, can never be changed:",
    "  never edit bone's source code or its built-in files, and never copy a built-in file whole.",
    "- Every change to the app goes in a UI library of the user's own, a folder in " .. libs.dir .. "/.",
    "- Before your first edit, read " .. home .. "/docs/customizing.md. It says which file to change",
    "  for each kind of change and how; then read only the guide it points to.",
    "- Core changes (tools, hooks, providers, this prompt) are not UI: they go in " .. home .. "/core.lua.",
    "",
  }
  local function add(line)
    out[#out + 1] = line
  end
  local mine = {}
  for _, l in ipairs(libs.mine) do
    mine[#mine + 1] = l.name
  end
  local builtin = active == "standard" or active == "bare"
  local entry = app.folder .. "/defaults.lua"
  local line = ('bone.builtin("%s/%s.lua")'):format(app.folder, active == "bare" and "bare" or "defaults")
  add(("The user is in bone's %s. It uses %s."):format(
    app.name, builtin and ("the built-in " .. active .. " UI library") or ('their own UI library "' .. active .. '"')))
  add("The user's own UI libraries: " .. (#mine > 0 and table.concat(mine, ", ") or "none") .. ".")
  add("")
  add("What to do:")
  local make = "create " .. libs.dir .. "/NAME/" .. entry .. " containing exactly this line,\n"
    .. "   which runs the built-in UI (your changes go after it):\n"
    .. "     " .. line
  local switch = "Switch the " .. app.name .. " to it: write just NAME to " .. home .. "/" .. app.choice
    .. ". The app reloads by itself."
  if not builtin then
    add(('Do not ask which library to change: make the change in "%s" (%s/%s/) directly.'):format(
      active, libs.dir, active))
    add(("If %s/%s/%s does not exist yet, first create it containing exactly this line:"):format(libs.dir, active, entry))
    add("  " .. line)
  elseif #mine == 0 then
    add("1. Ask the user only this (skip it if they already answered in this conversation):")
    add(('   "Bone\'s %s look can\'t be changed directly, so I\'ll make you your own UI library based on it.'):format(active))
    add('   What should I call it?"')
    add("   A name is letters, digits, - or _.")
    add("2. Make the library: " .. make)
    add("3. " .. switch)
    add("4. Make the change in " .. libs.dir .. "/NAME/.")
  else
    add("1. Ask the user only this (skip it if they already answered in this conversation):")
    add(('   "Bone\'s %s look can\'t be changed directly. Which of your UI libraries should I change: %s,'):format(
      active, table.concat(mine, ", ")))
    add('   or a new one?" For a new one, also ask its name (letters, digits, - or _).')
    add("2. For a new one, make the library: " .. make)
    add("   For an existing one: if its " .. entry .. " does not exist yet, create it with that same line.")
    add("3. " .. switch)
    add("4. Make the change in " .. libs.dir .. "/NAME/.")
  end
  return table.concat(out, "\n")
end

return customizing
