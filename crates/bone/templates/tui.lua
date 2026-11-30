bone.cmd.create("where", function()
  local s = bone.api.session()
  bone.notify(s and (s.title or "untitled") .. " — " .. s.cwd or "new session (not started yet)")
end, { desc = "show the current session and directory" })
