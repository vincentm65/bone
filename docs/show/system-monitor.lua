local COMMAND = [[export LC_ALL=C; cat /proc/uptime; grep -E '^(MemTotal|MemAvailable)' /proc/meminfo; df -Pk / | tail -1
awk 'NR > 2 && $1 != "lo:" { down += $2; up += $10 } END { printf "net %.0f %.0f\n", down, up }' /proc/net/dev
top -b -n 2 -d 0.5 -e k -w 200 | awk '/^top/ { n++ } n == 2']]
local ROWS = 12

local find = ""

local function network(past)
  local now, before = past[#past], past[#past - 1]
  if not before then return "measuring" end
  local function read(out) return tonumber(out:match("^[%d.]+")), out:match("\nnet (%d+) (%d+)") end
  local t1, down1, up1 = read(before)
  local t2, down2, up2 = read(now)
  local seconds = math.max(0.1, t2 - t1) * 1024
  return ("%.0f KB/s down, %.0f KB/s up"):format((down2 - down1) / seconds, (up2 - up1) / seconds)
end

local function programs(out)
  local all, by_name = {}, {}
  for line in out:gmatch("[^\n]+") do
    local kb, cpu, name = line:match("^%s*%d+%s+%S+%s+%S+%s+%S+%s+%S+%s+(%d+)%s+%S+%s+%S+%s+([%d.]+)%s+%S+%s+%S+%s+(.-)%s*$")
    if name and name:lower():find(find:lower(), 1, true) then
      local p = by_name[name]
      if not p then
        p = { name, 0, 0 }
        by_name[name], all[#all + 1] = p, p
      end
      p[2], p[3] = p[2] + cpu, p[3] + kb / 1024
    end
  end
  table.sort(all, function(a, b) return a[2] + a[3] / 100 > b[2] + b[3] / 100 end)
  local rows = {}
  for i = 1, math.min(ROWS, #all) do rows[i] = { all[i][1], math.floor(all[i][2] + 0.5), math.floor(all[i][3]) } end
  return rows
end

local function meter(name, used, all)
  local part = used / all
  return { kind = "row",
    { kind = "text", text = ("%-7s"):format(name) },
    { kind = "meter", value = part, tone = part > 0.9 and "error" or part > 0.75 and "warning" or "accent",
      label = ("%.0f of %.0f GB"):format(used / 1048576, all / 1048576) } }
end

return { title = "System", every = 2, run = COMMAND, try = { "Find = a", "MB" },
  view = function(ctx, out)
    local total, free = tonumber(out:match("MemTotal:%s+(%d+)")), tonumber(out:match("MemAvailable:%s+(%d+)"))
    local size, used = out:match("\n%S+%s+(%d+)%s+(%d+)%s+%d+%s+%d+%%")
    local cpu = {}
    for i, past in ipairs(ctx.past) do cpu[i] = 100 - past:match("([%d.]+) id") end
    return { kind = "column",
      { kind = "text", text = ("CPU %.0f%%"):format(cpu[#cpu] or 0), strong = true },
      { kind = "chart", values = cpu, min = 0, max = 100, height = 6 },
      meter("Memory", total - free, total),
      meter("Disk", tonumber(used), tonumber(size)),
      { kind = "text", text = "Network " .. network(ctx.past) },
      { kind = "section", title = "Programs",
        { kind = "field", label = "Find", value = find, on_change = function(text) find = text end },
        { kind = "table", columns = { "Program", "CPU %", "MB" }, rows = programs(out), sort = 2, empty = "nothing found" } } }
  end }
