-- Small pure-Lua helpers shared by the core and the TUI.
-- Available as `bone.util` on both sides; `bone.inspect` is `util.inspect`.

local M = {}

local function is_identifier(k)
  return type(k) == "string" and k:match("^[%a_][%w_]*$") ~= nil
end

local function sorted_keys(t)
  local keys = {}
  for k in pairs(t) do
    keys[#keys + 1] = k
  end
  table.sort(keys, function(a, b)
    local ta, tb = type(a), type(b)
    if ta ~= tb then
      return ta < tb
    end
    if ta == "number" or ta == "string" then
      return a < b
    end
    return tostring(a) < tostring(b)
  end)
  return keys
end

--- Human-readable representation of any value, for debugging.
function M.inspect(value, indent, seen)
  indent = indent or ""
  seen = seen or {}
  local t = type(value)
  if t == "string" then
    return string.format("%q", value)
  elseif t ~= "table" then
    return tostring(value)
  elseif seen[value] then
    return "<cycle>"
  end
  seen[value] = true
  local n = #value
  local keys = sorted_keys(value)
  if #keys == 0 then
    seen[value] = nil
    return "{}"
  end
  local inner = indent .. "  "
  local parts = {}
  for _, k in ipairs(keys) do
    local v = M.inspect(value[k], inner, seen)
    if type(k) == "number" and k >= 1 and k <= n and k % 1 == 0 then
      parts[#parts + 1] = inner .. v
    elseif is_identifier(k) then
      parts[#parts + 1] = inner .. k .. " = " .. v
    else
      parts[#parts + 1] = inner .. "[" .. M.inspect(k, inner, seen) .. "] = " .. v
    end
  end
  seen[value] = nil
  return "{\n" .. table.concat(parts, ",\n") .. "\n" .. indent .. "}"
end

--- Split `s` on a plain (non-pattern) separator.
function M.split(s, sep)
  local out, start = {}, 1
  while true do
    local i, j = s:find(sep, start, true)
    if not i then
      out[#out + 1] = s:sub(start)
      return out
    end
    out[#out + 1] = s:sub(start, i - 1)
    start = j + 1
  end
end

function M.trim(s)
  return (s:gsub("^%s+", ""):gsub("%s+$", ""))
end

function M.startswith(s, prefix)
  return s:sub(1, #prefix) == prefix
end

--- Shallow-merge tables left to right into a new table.
function M.extend(...)
  local out = {}
  for i = 1, select("#", ...) do
    local t = select(i, ...)
    if t then
      for k, v in pairs(t) do
        out[k] = v
      end
    end
  end
  return out
end

--- Human-readable duration: `0.65s`, `45s`, `1m 05s`, `1h 04m`.
function M.duration(secs)
  if not secs then
    return ""
  end
  local ms = math.floor(secs * 1000 + 0.5)
  if ms < 1000 then return string.format("%.2fs", ms / 1000) end
  secs = math.floor(ms / 1000)
  local h, m, s = math.floor(secs / 3600), math.floor(secs % 3600 / 60), secs % 60
  if h > 0 then
    return string.format("%dh %02dm", h, m)
  elseif m > 0 then
    return string.format("%dm %02ds", m, s)
  end
  return s .. "s"
end

--- Compact token count: `850`, `12.3k`, `1.2m`.
function M.tokens(n)
  n = math.floor((n or 0) + 0.5)
  if n >= 1000000 then
    return string.format("%.1fm", n / 1000000)
  elseif n >= 1000 then
    return string.format("%.1fk", n / 1000)
  end
  return tostring(n)
end

--- Split a Markdown file's front matter from its body:
--- "---\nname: x\ndescription: y\n---\nbody" -> { name = "x", ... }, "body".
--- Only simple `key: value` lines; quotes around a value are dropped.
function M.front_matter(text)
  local meta = {}
  text = text:gsub("\r\n", "\n")
  if text:sub(1, 4) ~= "---\n" then
    return meta, text
  end
  local close_start, close_end = text:find("\n%-%-%-[ \t]*\n", 4)
  if not close_start then
    close_start, close_end = text:find("\n%-%-%-[ \t]*$", 4)
  end
  if not close_start then
    return meta, text
  end
  for line in text:sub(5, close_start):gmatch("[^\n]+") do
    local k, v = line:match("^([%w_%-]+):%s*(.-)%s*$")
    if k then
      meta[k] = v:match('^"(.*)"$') or v:match("^'(.*)'$") or v
    end
  end
  return meta, text:sub(close_end + 1)
end

local function is_windows()
  if type(bone) == "table" and type(bone.api_info) == "function" then
    local info = bone.api_info()
    if type(info) == "table" and type(info.os) == "string" then
      return info.os == "windows"
    end
  end
  return package.config:sub(1, 1) == "\\"
end

local function normalize_path(path)
  if type(path) ~= "string" then return "" end
  -- Only Windows paths use backslashes: elsewhere a backslash is part of a name.
  if not is_windows() then return path end
  return (path:gsub("\\", "/"):gsub("^//%?/", ""))
end

local function strip_prefix(path, prefix, win)
  if #path < #prefix then return nil end
  local head = path:sub(1, #prefix)
  if win and (head:lower() ~= prefix:lower()) or (not win and head ~= prefix) then
    return nil
  end
  local rest = path:sub(#prefix + 1)
  if rest == "" or rest:sub(1, 1) == "/" then
    return rest
  end
  return nil
end

--- The user's home directory, normalized with forward slashes (`/` if unset).
function M.home_dir()
  local h = os.getenv("HOME")
  if not h or h == "" then h = os.getenv("USERPROFILE") end
  if not h or h == "" then return "/" end
  h = normalize_path(h)
  if #h > 1 and not h:match("^%a:/$") then
    h = h:gsub("/+$", "")
  end
  return h ~= "" and h or "/"
end

--- `path` normalized with `/` and abbreviated with `~` when inside the home
--- directory (handles `HOME`/`USERPROFILE`, `\\?\`, and Windows case).
function M.short_dir(path)
  if type(path) ~= "string" or path == "" then return path end
  local norm = normalize_path(path)
  local home = M.home_dir()
  if home ~= "/" and not home:match("^%a:/$") then
    local rest = strip_prefix(norm, home, is_windows())
    if rest then return "~" .. rest end
  end
  return norm
end

--- `path` as the chat shows it: relative to the session's folder and, given
--- `max`, cut to that many characters in the middle ("/tmp/…/dir/file.txt"),
--- the file name kept.
function M.short_path(path, max)
  local win = is_windows()
  if win or (type(path) == "string" and path:sub(1, 4) == "\\\\?\\") then
    path = normalize_path(path)
  end
  local s = bone.chat.session()
  local cwd = (s and s.cwd) or ""
  if win or cwd:sub(1, 4) == "\\\\?\\" then cwd = normalize_path(cwd) end
  cwd = cwd:gsub("/+$", "")
  if cwd ~= "" then
    local rest = strip_prefix(path, cwd, win)
    if rest and rest ~= "" then path = rest:sub(2) end
  end
  if not max or #path <= max then return path end
  local segs = {}
  for seg in path:gmatch("[^/]+") do segs[#segs + 1] = seg end
  local lead = path:sub(1, 1) == "/" and "/" or ""
  if #segs < 3 or #segs[#segs] + #lead + #segs[1] + 4 > max then
    return "…" .. (path:sub(-(max - 1)):gsub("^[\128-\191]+", "")) -- not mid-character
  end
  local tail, i = { segs[#segs] }, #segs - 1
  while i > 1 and #lead + #segs[1] + 3 + #table.concat(tail, "/") + #segs[i] + 1 <= max do
    table.insert(tail, 1, segs[i])
    i = i - 1
  end
  return lead .. segs[1] .. "/…/" .. table.concat(tail, "/")
end

local DESTRUCTIVE = { archive = true, delete = true, reset = true }

--- The order of command lists (the help's and the / menu's): alphabetical,
--- the destructive commands (archive, delete, reset) last. `a` and
--- `b` are commands, or matches: `name` is what is listed, `base` the
--- command it belongs to (an alias's own command).
function M.command_less(a, b)
  local da, db = DESTRUCTIVE[a.base or a.name] == true, DESTRUCTIVE[b.base or b.name] == true
  if da ~= db then return not da end
  if a.name ~= b.name then return a.name < b.name end
  return (a.desc or "") < (b.desc or "")
end

return M
