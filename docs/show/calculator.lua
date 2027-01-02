local price, down, rate, years = 400000, 20, 6.5, 30

local function money(n)
  local text = ("%.0f"):format(n):reverse():gsub("(%d%d%d)", "%1,"):reverse():gsub("^,", "")
  return "$" .. text
end

local function loan()
  local owed, months, month = price * (1 - down / 100), math.max(1, math.floor(years * 12)), rate / 1200
  local pay = month == 0 and owed / months or owed * month / (1 - (1 + month) ^ -months)
  local left, balance, names = owed, { owed }, { "now" }
  for m = 1, months do
    left = left * (1 + month) - pay
    if m % 12 == 0 then balance[#balance + 1], names[#names + 1] = math.max(0, left), "year " .. m / 12 end
  end
  return owed, pay, pay * months - owed, balance, names
end

return { title = "Loan", try = { "Rate % = 5", "Years = 15" }, view = function()
  local owed, pay, interest, balance, names = loan()
  return { kind = "column",
    { kind = "field", label = "Price", value = price, on_change = function(n) price = n end },
    { kind = "field", label = "Down %", value = down, on_change = function(n) down = n end },
    { kind = "field", label = "Rate %", value = rate, on_change = function(n) rate = n end },
    { kind = "field", label = "Years", value = years, on_change = function(n) years = n end },
    { kind = "divider" },
    { kind = "text", text = money(pay) .. " a month", strong = true },
    { kind = "text", text = ("borrowed %s, interest %s"):format(money(owed), money(interest)), tone = "dim" },
    { kind = "chart", labels = names, series = { { name = "Still owed", values = balance } } } }
end }
