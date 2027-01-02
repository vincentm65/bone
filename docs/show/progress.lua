local FILE = "/tmp/job.done"
local STEPS = { "Download", "Build", "Test", "Upload" }

return { title = "Progress", every = 1, run = "cat '" .. FILE .. "' 2>/dev/null || true", view = function(_, out)
  local state, done, active = {}, 0, nil
  for line in out:gmatch("[^\n]+") do state[line:match("^failed (.+)") or line] = line:find("^failed ") and "failed" or "done" end
  local items, failed = {}, nil
  for i, step in ipairs(STEPS) do
    if state[step] == "done" then done = done + 1 end
    if state[step] == "failed" then failed = step end
    items[i] = { text = step, state = state[step] == "done" and "done" or not active and "active" or "todo" }
    if state[step] ~= "done" then active = active or step end
  end
  return { kind = "column",
    { kind = "meter", value = done / #STEPS, label = ("%d of %d"):format(done, #STEPS), tone = failed and "error" or "accent" },
    { kind = "checklist", items = items },
    { kind = "text", text = failed and failed .. " failed" or active and "Working on " .. active or "All done",
      tone = failed and "error" or active and "dim" or "success" } }
end }
