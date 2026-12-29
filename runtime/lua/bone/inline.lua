local M = { panels = {} }

function M.at(line)
  local name = line:match("^%s*`?[^%s`]*[/\\]plugins[/\\](tmp%-[^/\\%s`]+)[/\\]?`?%s*$")
  return name and M.panels[name]
end

function M.takes_keys(name)
  return M.panels[name] ~= nil and M.panels[name].takes_keys()
end

return M
