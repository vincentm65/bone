local M = { panels = {} }

function M.at(line)
  local folder, name = line:match("^%s*`?([^`]*)[/\\]plugins[/\\](tmp%-[^/\\%s`]+)[/\\]?`?%s*$")
  local whole = name and (not folder:find("%s") or folder:find("^[~/\\]") or folder:find("^%a:[/\\]"))
  return whole and M.panels[name] or nil
end

function M.takes_keys(name)
  return M.panels[name] ~= nil and M.panels[name].takes_keys()
end

return M
