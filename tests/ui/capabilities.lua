local side = bone.api_info().side
eq(side == "tui" or side == "gui", true, "a frontend side")
for _, name in ipairs({
  "ui.options", "ui.events", "ui.commands", "ui.keymaps",
  "ui.themes", "ui.chat_data", "ui.views", "ui.request",
  "ui.layout", "ui.windows", "ui.panels", "ui.input",
  "ui.prompt", "ui.jobs", "ui.plugins", "ui.session",
  "ui.local_events", "ui.command_specs", "ui.dynamic_options", "ui.pickers",
  "ui.model", "ui.rpc", "ui.elements", "jobs.streaming", "plugins.lifecycle", "ui.restart",
}) do
  local cells = name == "ui.layout" or name == "ui.panels"
  eq(bone.has_capability(name), not (side == "gui" and cells), name)
end
eq(bone.has_capability("ui.no_such_feature"), false, "unknown names")
eq(type(bone.restart), "function", "bone.restart")

eq(bone.has_capability("gui.window"), side == "gui", "gui.window")
eq(bone.has_capability("gui.nodes"), side == "gui", "gui.nodes")
eq(bone.has_capability("tui.keymaps"), side == "tui", "the TUI's older names")
