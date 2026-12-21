local M = {}

local windows = package.config:sub(1, 1) == "\\"
local home = require("bone.util").home_dir()

M.getenv = os.getenv

M.dirs = nil

M.extra_dirs = {
  home .. "/.npm-global/bin", home .. "/.local/bin", home .. "/.claude/local", home .. "/.bun/bin",
  home .. "/.volta/bin", home .. "/.asdf/shims", home .. "/.local/share/mise/shims",
  (os.getenv("APPDATA") or home) .. "/npm", "/usr/local/bin", "/opt/homebrew/bin", "/usr/bin",
}

M.clis = {
  { command = "claude", preset = "claude_code", status = windows
    and "Remove-Item Env:ANTHROPIC_API_KEY, Env:ANTHROPIC_AUTH_TOKEN, Env:ANTHROPIC_BASE_URL -ErrorAction Ignore; & %s auth status"
    or "env -u ANTHROPIC_API_KEY -u ANTHROPIC_AUTH_TOKEN -u ANTHROPIC_BASE_URL %s auth status" },
  { command = "codex", preset = "codex", auth = (os.getenv("CODEX_HOME") or (home .. "/.codex")) .. "/auth.json" },
  { command = "grok", preset = "grok", auth = (os.getenv("GROK_HOME") or (home .. "/.grok")) .. "/auth.json" },
}

M.servers = {
  { name = "local", title = "A server on this machine", base_url = "http://localhost:8080/v1" },
  { name = "ollama", title = "Ollama", base_url = "http://localhost:11434/v1" },
  { name = "lmstudio", title = "LM Studio", base_url = "http://localhost:1234/v1" },
  { name = "vllm", title = "vLLM", base_url = "http://localhost:8000/v1" },
}

local function quote(s)
  return "'" .. tostring(s):gsub("'", windows and "''" or "'\\''") .. "'"
end

function M.version(text)
  return tostring(text or ""):match("%d+%.%d+[%.%d]*")
end

function M.newer(a, b)
  local x, y = {}, {}
  for n in tostring(a or ""):gmatch("%d+") do x[#x + 1] = tonumber(n) end
  for n in tostring(b or ""):gmatch("%d+") do y[#y + 1] = tonumber(n) end
  for i = 1, math.max(#x, #y) do
    if (x[i] or 0) ~= (y[i] or 0) then return (x[i] or 0) > (y[i] or 0) end
  end
  return false
end

local function dirs()
  if M.dirs then return M.dirs end
  local out, seen = {}, {}
  local function add(d)
    if d ~= "" and not seen[d] then
      seen[d] = true
      out[#out + 1] = d
    end
  end
  local sep = windows and ";" or ":"
  for d in ((M.getenv("PATH") or "") .. sep):gmatch("([^" .. sep .. "]*)" .. sep) do add(d) end
  for _, d in ipairs(M.extra_dirs) do add(d) end
  local nvm = home .. "/.nvm/versions/node/"
  for _, v in ipairs(bone.fs.list(nvm) or {}) do add(nvm .. v.name .. "/bin") end
  return out
end

local function exists(path)
  local f = io.open(path, "rb")
  if f then f:close() end
  return f ~= nil
end

local function probe(command, f)
  if not windows then
    local q = quote(f)
    return ([[[ -x %s ] && [ ! -d %s ] && printf '%%s\t%%s\t%%s\n' %s %s "$(%s --version 2>/dev/null | head -n 1)"]])
      :format(q, q, quote(command), q, q)
  end
  for _, ext in ipairs({ ".exe", ".cmd", ".bat" }) do
    if exists(f .. ext) then
      local q = quote(f .. ext)
      return ([[try { %s + "`t" + %s + "`t" + (& %s --version 2>$null | Select-Object -First 1) } catch {}]])
        :format(quote(command), q, q)
    end
  end
end

local function login(cli, path, cb)
  if cli.auth then
    return cb(exists(cli.auth))
  elseif not cli.status then
    return cb(nil)
  end
  bone.system(cli.status:format(quote(path)), { timeout = 10000 }, function(r)
    local ok, doc = pcall(bone.json.decode, r and r.stdout or "")
    if r and r.code == 0 and ok and type(doc) == "table" and doc.loggedIn ~= nil then
      return cb(doc.loggedIn == true)
    end
    cb(nil)
  end)
end

local function scan_clis(found, done)
  if #M.clis == 0 then return done() end
  local script = {}
  for _, cli in ipairs(M.clis) do
    for _, d in ipairs(dirs()) do
      script[#script + 1] = probe(cli.command, d .. "/" .. cli.command)
    end
  end
  script[#script + 1] = "exit 0"
  bone.system(table.concat(script, "\n"), { timeout = 15000 }, function(r)
    local best = {}
    for line in ((r and r.stdout or "") .. "\n"):gmatch("([^\n]*)\n") do
      local command, path, said = line:match("^([^\t]+)\t([^\t]+)\t(.*)$")
      local v = M.version(said)
      if command and v and (not best[command] or M.newer(v, best[command].version)) then
        best[command] = { path = path, version = v }
      end
    end
    local pending = 1
    local function one_done()
      pending = pending - 1
      if pending == 0 then done() end
    end
    for i, cli in ipairs(M.clis) do
      local b = best[cli.command]
      if b then
        pending = pending + 1
        login(cli, b.path, function(logged_in)
          found({ kind = "cli", rank = i, preset = cli.preset, command = cli.command, path = b.path,
            version = b.version, logged_in = logged_in })
          one_done()
        end)
      end
    end
    one_done()
  end)
end

local function scan_servers(found, done)
  local pending = #M.servers
  if pending == 0 then return done() end
  for i, s in ipairs(M.servers) do
    local base = s.base_url:gsub("/+$", "")
    bone.http({ url = base .. "/models", timeout = 1500 }, function(res)
      if res and res.status then
        local names = {}
        local ok, doc = pcall(bone.json.decode, res.body or "")
        for _, m in ipairs(res.status == 200 and ok and type(doc) == "table" and type(doc.data) == "table"
          and doc.data or {}) do
          if type(m) == "table" and type(m.id) == "string" then names[#names + 1] = m.id end
        end
        table.sort(names)
        found({ kind = "server", rank = 100 + i, name = s.name, title = s.title, base_url = base, models = names })
      end
      pending = pending - 1
      if pending == 0 then done() end
    end)
  end
end

function M.keys(presets)
  local out = {}
  for i, p in ipairs(presets) do
    local v = p.key_env and M.getenv(p.key_env)
    if v and v ~= "" then
      out[#out + 1] = { kind = "key", rank = 200 + i, preset = p.name, key_env = p.key_env }
    end
  end
  return out
end

function M.run(presets, on_found, on_done)
  local list = M.keys(presets)
  local function found(item)
    list[#list + 1] = item
    table.sort(list, function(a, b) return a.rank < b.rank end)
    on_found(list)
  end
  if #list > 0 then on_found(list) end
  local pending = 2
  local function done()
    pending = pending - 1
    if pending == 0 then on_done(list) end
  end
  scan_clis(found, done)
  scan_servers(found, done)
end

return M
