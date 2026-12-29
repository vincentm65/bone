local M = { panels = {} }

function M.at(line)
  local name = line:match("^%s*`?[^%s`]*[/\\]plugins[/\\](tmp%-[^/\\%s`]+)[/\\]?`?%s*$")
  return name and M.panels[name]
end

return M
