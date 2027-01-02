local QUESTIONS = {
  { ask = "Which planet is the largest?", choices = { "Saturn", "Jupiter", "Neptune" }, answer = 2, why = "Jupiter weighs more than all the others together." },
  { ask = "What is 7 × 8?", choices = { "54", "56", "64" }, answer = 2, why = "7 × 8 = 56." },
}

local at, picked, right = 1, nil, 0

local function choose(i)
  if picked then return end
  picked = i
  if i == QUESTIONS[at].answer then right = right + 1 end
end

return { title = "Quiz", try = { "Jupiter", "Next", "54", "Next" }, view = function()
  local q = QUESTIONS[at]
  if not q then
    return { kind = "column",
      { kind = "text", text = ("%d of %d right"):format(right, #QUESTIONS), strong = true },
      { kind = "button", label = "Again", primary = true, on_press = function() at, picked, right = 1, nil, 0 end } }
  end
  local items = {}
  for i, choice in ipairs(q.choices) do
    local good, wrong = picked and i == q.answer, picked == i and i ~= q.answer
    items[i] = { text = (good and "✓ " or wrong and "✗ " or "") .. choice, tone = good and "success" or wrong and "error" or "normal" }
  end
  return { kind = "column",
    { kind = "meter", value = (at - 1) / #QUESTIONS, label = ("question %d of %d, %d right"):format(at, #QUESTIONS, right) },
    { kind = "section", title = q.ask, { kind = "list", items = items, on_press = choose } },
    picked and { kind = "text", text = q.why, tone = "dim" } or nil,
    picked and { kind = "button", label = "Next", primary = true, on_press = function() at, picked = at + 1, nil end } or nil }
end }
