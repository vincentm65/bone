local function text(v)
  if type(v) ~= "table" then return "" end
  local out = type(v.text) == "string" and v.text or type(v[1]) == "string" and v[1] or ""
  for _, child in ipairs(v.spans or v) do out = out .. text(child) end
  return out
end

local n = 0
local function shown(detail, arguments, output)
  n = n + 1
  bone.o.tool_detail = detail
  local view = bone.ui.views.tool({
    kind = "tool", id = "edit" .. n, key = "edit" .. n, name = "edit_file",
    done = true, is_error = false, arguments = arguments, output = output,
  }, { width = 80 })
  return text(view.node or view)
end

local function counts(arguments, output)
  return shown("rows", arguments, output):match("%((%+%d+ −%d+)")
end

local function edit(old, new)
  return { path = "a.rs", edits = { { old_string = old, new_string = new } } }
end

for _, case in ipairs({
  { "one line changed", "a\n", "b\n", "+1 −1" },
  { "the first and last of five lines changed", "a\nb\nc\nd\ne", "A\nb\nc\nd\nE", "+2 −2" },
  { "three lines deleted", "a\nb\nc\n", "", "+0 −3" },
  { "three lines deleted, no newline at the end", "a\nb\nc", "", "+0 −3" },
  { "two lines inserted", "", "a\nb\n", "+2 −0" },
  { "a line added after another", "a\n", "a\nb\n", "+1 −0" },
  { "a blank line added", "a\n", "a\n\n", "+1 −0" },
  { "two blank lines added after a line", "a", "a\n\n", "+2 −0" },
  { "two lines joined to the next", "a\n", "b", "+1 −2" },
  { "nothing changed", "a\nb", "a\nb", "+0 −0" },
}) do
  eq(counts(edit(case[2], case[3])), case[4], case[1])
end

eq(counts({ path = "a.rs", old_string = "a", new_string = "b\nc" }), "+2 −1", "one edit without a list")
eq(counts({ path = "a.rs", edits = {
  { old_string = "a\n", new_string = "" },
  { old_string = "b", new_string = "c\nd" },
} }), "+2 −2", "two edits in one call")
eq(counts({ path = "a.rs" }, "4#AB|keep\n-old\n+5#CD|new\n+6#EF|more"), "+2 −1", "an old chat's saved diff")

local _, times = shown("full", edit("a\nmiddle\nc", "A\nmiddle\nC")):gsub("middle", "")
eq(times, 1, "an unchanged line between two changes shows once")

bone.o.tool_detail = "summary"
