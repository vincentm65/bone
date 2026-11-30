-- A failed model call as a person reads it, for both apps: what went wrong
-- in a line, the provider's own words, and what to try next.
local M = {}

--- What `message` means, in a line: the provider bone could not reach, or
--- the HTTP status it answered with; nil when the message says it plainly
--- enough itself.
function M.explain(message, provider)
  message = tostring(message or "")
  local named = type(provider) == "string" and provider ~= ""
  local url = message:match("error sending request for url %((.-)%)")
  if url then
    local host = url:match("^%a[%w+.-]*://([^/]+)") or url
    return "Couldn't reach " .. (named and provider or "the provider") .. " at " .. host
  end
  local status = M.status(message)
  if status then
    local why = (status == 401 or status == 403) and "refused the API key"
      or status == 404 and "has no such model or address"
      or status == 429 and "hit its rate limit"
      or status == 400 and "rejected the request"
      or status >= 500 and "had an error of its own"
      or "answered with an error"
    return (named and provider or "The provider") .. " " .. why .. " (HTTP " .. status .. ")"
  end
  if message:lower():find("timed out", 1, true) then
    return (named and provider or "The provider") .. " took too long to answer"
  end
  return nil
end

--- The HTTP status in `message`, if it names one.
function M.status(message)
  return tonumber(tostring(message or ""):match("HTTP (%d%d%d)"))
end

--- Whether `message` says nothing answered at all.
function M.unreachable(message)
  return tostring(message or ""):find("error sending request for url", 1, true) ~= nil
end

--- The provider's own words when its answer carries them
--- ({"error":{"message":"…"}}), else the message, cut to `max` bytes.
function M.detail(message, max)
  message = tostring(message or "")
  local said = message:match('"message"%s*:%s*"([^"]+)"') or message
  max = max or 300
  if #said > max then
    said = said:sub(1, max):gsub("[\192-\255][\128-\191]*$", "") .. "…"
  end
  return said
end

--- What to try next, in a line, or nil.
function M.next_step(message)
  if M.unreachable(message) then
    return "Is the server running, and is the URL right? It usually ends in /v1."
  end
  local status = M.status(message)
  if status == 401 or status == 403 then
    return "Check the API key."
  elseif status == 404 then
    return "Check the model name and the URL."
  elseif status == 429 then
    return "Wait a moment, or check your plan's limits."
  end
  return nil
end

return M
