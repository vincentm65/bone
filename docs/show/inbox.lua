local MAILS = {
  { from = "Ana Ruiz", subject = "Lunch on Friday?", date = "Dec 29", unread = true, body = "The new place opens at noon.\nShall I book for four?" },
  { from = "City Power", subject = "Your December bill", date = "Dec 28", unread = true, body = "$84.10 is due on January 15." },
  { from = "Sam Lee", subject = "Photos from the trip", date = "Dec 27", body = "The best ones are in the shared folder." },
}

local find, tab = "", 1

local function shown(m)
  local text = (m.from .. " " .. m.subject .. " " .. m.body):lower()
  return (tab == 1 or m.unread) and text:find(find:lower(), 1, true)
end

return { title = "Inbox", try = { "Ana", "Unread", "Find = bill" }, view = function()
  local items, unread = {}, 0
  for _, m in ipairs(MAILS) do
    if m.unread then unread = unread + 1 end
    if shown(m) then
      items[#items + 1] = { text = m.from .. ": " .. m.subject, detail = m.date, on = m.unread or false, more = function()
        return { kind = "text", text = m.body }
      end }
    end
  end
  return { kind = "column",
    { kind = "tabs", names = { "All " .. #MAILS, "Unread " .. unread }, current = tab, on_select = function(i) tab = i end },
    { kind = "field", label = "Find", value = find, on_change = function(text) find = text end },
    { kind = "divider" },
    { kind = "list", items = items, truncate = true, empty = "no messages here" } }
end }
