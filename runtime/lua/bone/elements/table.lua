local numbers = require("bone.elements.numbers")

local function cell(c)
  if type(c) ~= "table" then c = { value = c } end
  local value = c.value
  if value == nil then value = c.text end
  return { text = c.text, value = value, tone = c.tone }
end

local function before(a, b)
  local x, y = type(a) == "number", type(b) == "number"
  if x ~= y then return x end
  if x then return a < b end
  return tostring(a or ""):lower() < tostring(b or ""):lower()
end

return function(el, st, same)
  local columns, rows = {}, {}
  for c, name in ipairs(el.columns or {}) do
    local text = tostring(name)
    columns[c] = { text = text, number = true, most = 0, width = bone.text.width(text) + 1 }
  end
  for i, row in ipairs(el.rows or {}) do
    rows[i] = { i = i }
    for c, col in ipairs(columns) do
      rows[i][c] = cell(row[c])
      local value = rows[i][c].value
      if type(value) == "number" then
        col.most = math.max(col.most, math.abs(value))
      elseif value ~= nil then
        col.number = false
      end
    end
  end
  for _, row in ipairs(rows) do
    for c, col in ipairs(columns) do
      local value = row[c].value
      row[c].text = tostring(row[c].text or type(value) == "number" and numbers.number(value, col.most) or value == nil and "" or value)
      col.width = math.max(col.width, bone.text.width(row[c].text))
    end
  end
  local widest = 1
  for c, col in ipairs(columns) do
    if not col.number and (columns[widest].number or col.width > columns[widest].width) then widest = c end
  end
  local names = table.concat(el.columns or {}, "\0")
  same[names] = (same[names] or 0) + 1
  local key = names .. "\0" .. same[names]
  st.sorts = st.sorts or {}
  local sort = st.sorts[key]
  if sort == nil and columns[el.sort] then sort = { column = el.sort, down = columns[el.sort].number } end
  if sort then
    columns[sort.column].arrow = sort.down and "▾" or "▴"
    table.sort(rows, function(a, b)
      local x, y = a[sort.column].value, b[sort.column].value
      if before(x, y) then return not sort.down end
      if before(y, x) then return sort.down end
      return a.i < b.i
    end)
  end
  return { columns = columns, rows = rows, widest = widest, order = function(c)
    local first = columns[c].number
    local again = sort and sort.column == c
    st.sorts[key] = not (again and sort.down ~= first) and { column = c, down = first ~= (again or false) }
    st.cache = nil
  end }
end
