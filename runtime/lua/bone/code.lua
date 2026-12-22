local M = {}

local function set(words)
  local t = {}
  for w in words:gmatch("%S+") do t[w] = true end
  return t
end

local WORDS = set([[
  abstract and as assert async await break case catch class const continue def default defer del do
  elif else elseif elsif end enum except export extends extern false finally fn for from func function
  global go goto if impl implements import in instanceof interface is lambda let local loop match mod
  module move mut namespace new nil none None nonlocal not null or override package pass private
  protected pub public raise readonly ref return Self self static struct super switch then this throw
  throws trait true True False try type typeof undefined union unless unsafe until use using val var
  virtual void when where while with yield
]])
local VALUES = set("true false null nil yes no on off none True False None")
local SQL = set([[
  add all alter and as asc begin between by case check column commit constraint create cross default
  delete desc distinct drop else end exists foreign from full group having if in index inner insert
  into is join key left like limit not null offset on or order outer primary references returning
  right rollback select set table then union unique update using values view when where with
]])

local LANGS = {}
local function add(names, spec)
  for name in names:gmatch("%S+") do LANGS[name] = spec end
end

local C_BLOCK = { ["/*"] = "*/" }
add("c h cpp c++ cc cxx hpp objc cs csharp c# java kotlin kt scala swift dart zig php proto",
  { comment = "//", blocks = C_BLOCK, words = WORDS })
add("rust rs", { comment = "//", blocks = C_BLOCK, words = WORDS, lifetimes = true })
add("js jsx mjs cjs javascript ts tsx mts typescript go golang",
  { comment = "//", blocks = C_BLOCK, words = WORDS, strings = { ["`"] = "`" } })
add("css scss less", { comment = "//", blocks = C_BLOCK, words = {}, data = true })
add("json jsonc json5", { comment = "//", blocks = C_BLOCK, words = VALUES, data = true })
add("python py", { comment = "#", words = WORDS, strings = { ['"""'] = '"""', ["'''"] = "'''" } })
add("ruby rb perl pl r elixir ex nix cmake", { comment = "#", words = WORDS })
add("toml yaml yml ini conf cfg env dockerfile makefile make mk", { comment = "#", words = VALUES, data = true })
add("lua", { comment = "--", blocks = { ["--[["] = "]]" }, words = WORDS, strings = { ["[["] = "]]" } })
add("haskell hs elm", { comment = "--", blocks = { ["{-"] = "-}" }, words = WORDS })
add("sql sqlite postgres postgresql mysql", { comment = "--", blocks = C_BLOCK, words = SQL, fold = true })
add("html xml svg vue", { blocks = { ["<!--"] = "-->" }, words = {}, data = true })
add("sh bash zsh shell fish console shellsession", { shell = true })
add("diff patch", { diff = true })

local BASE = "MdCodeBlock"

local function opened(line, i, pairs_of)
  for from, to in pairs(pairs_of or {}) do
    if line:sub(i, i + #from - 1) == from then return from, to end
  end
end

local function quoted(line, i, spec)
  local q = line:sub(i, i)
  if q == "'" and spec.lifetimes then
    local _, to = line:find("^'\\[^']*'", i)
    if not to then _, to = line:find("^'[^\\'][\128-\191]*'", i) end
    return to
  end
  local j = i + 1
  while j <= #line do
    local c = line:sub(j, j)
    if c == q then return j end
    j = j + (c == "\\" and 2 or 1)
  end
end

local function scan(line, spec, open)
  local out, i = {}, 1
  local function push(to, group)
    local last = out[#out]
    local text = line:sub(i, to)
    if last and last[2] == group then last[1] = last[1] .. text else out[#out + 1] = { text, group } end
    i = to + 1
  end
  local function region(from, close, group)
    local _, to = line:find(close, from, true)
    push(to or #line, group)
    open = not to and { close, group } or nil
  end
  if open then region(1, open[1], open[2]) end
  while i <= #line do
    local c = line:sub(i, i)
    local from, close = opened(line, i, spec.blocks)
    local group = "MdCodeComment"
    if not from then
      from, close = opened(line, i, spec.strings)
      group = "MdCodeString"
    end
    local key = function(to) return spec.data and line:find("^%s*[:=]", to + 1) and "MdCodeType" end
    if from then
      region(i + #from, close, group)
    elseif spec.comment and line:sub(i, i + #spec.comment - 1) == spec.comment
        and (spec.comment ~= "#" or i == 1 or line:find("^%s", i - 1)) then
      push(#line, "MdCodeComment")
    elseif c == '"' or c == "'" then
      local to = quoted(line, i, spec)
      push(to or i, to and (key(to) or "MdCodeString") or BASE)
    elseif c:find("%d") then
      push((line:find("[^%w%._]", i) or #line + 1) - 1, "MdCodeNumber")
    elseif c:find("[%a_]") then
      local to = (line:find(spec.data and "[^%w_%-]" or "[^%w_]", i) or #line + 1) - 1
      local word = line:sub(i, to)
      push(to, spec.words[spec.fold and word:lower() or word] and "MdCodeKeyword" or key(to)
        or not spec.data and (line:find("^!?%(", to + 1) and "MdCodeFunction"
          or word:find("^%u%w*%l") and "MdCodeType") or BASE)
    else
      push(i, BASE)
    end
  end
  return out, open
end

local function diff(line)
  local group = line:find("^@@") and "MdCodeKeyword" or line:find("^%+") and "DiffAdd"
    or line:find("^%-") and "DiffDelete" or BASE
  return { { line, group } }
end

local function shell(line)
  local out = bone.text.shell(line)
  for _, sp in ipairs(out) do
    if sp[2] == "Normal" then sp[2] = BASE end
  end
  return out
end

function M.highlight(lang, lines)
  local spec = type(lang) == "string" and LANGS[(lang:match("^[%w%+#]+") or ""):lower()]
  if not spec then return nil end
  local out, open = {}, nil
  for n, line in ipairs(lines) do
    if spec.shell then
      out[n] = shell(line)
    elseif spec.diff then
      out[n] = diff(line)
    else
      out[n], open = scan(line, spec, open)
    end
  end
  return out
end

return M
